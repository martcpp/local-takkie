//! The API every UI uses. One [`Engine`] owns the audio, network and
//! discovery threads, and dropping it stops them all.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use arc_swap::{ArcSwap, ArcSwapOption};
use crossbeam_channel::{Receiver, Sender, never, select, unbounded};
use takkie_core::dsp::Level;
use takkie_core::key::{ChannelKey, KeyError};
use takkie_core::peers::{Peer, PeerEvent};
use takkie_core::{ChannelId, Passphrase, PeerId};
use thiserror::Error;

use crate::audio::devices::{DeviceList, Direction, list_devices};
use crate::audio::mix::{MixShared, Transmission};
use crate::audio::session::{
    AudioEvent, AudioSession, CpalOpener, DeviceOpener, SessionError, Wiring,
};
use crate::audio::stream::Counters;
use crate::audio::tx::LevelMeter;
use crate::audio::voice::{NoiseSuppression, VoiceControls};
use crate::net::discovery::{Announcement, Browser, Discovery, DiscoveryError};
use crate::net::hello::{HELLO_EVERY, HelloThread};
use crate::net::peers::{PEER_TIMEOUT, PeerOutputs, PeerThread, Peers};
use crate::net::rx::{MAX_NAME, RxCounters, RxOutputs, RxThread};
use crate::net::send::{PacketSender, SendCounters, SendThread};
use crate::net::{Transport, UdpTransport};
use crate::threads::{STOP_WITHIN, join_within};
use takkie_core::voice::{Clarity, MicAdvice};

const POLL_EVERY: Duration = Duration::from_millis(500);
// Often enough that a newcomer finds a sleeping phone within a few seconds.
const ANNOUNCE_EVERY: Duration = Duration::from_secs(5);
// The control thread owns mDNS, whose goodbye can take up to two seconds.
const MDNS_GOODBYE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tuning {
    pub(crate) hello_every: Duration,
    pub(crate) peer_timeout: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            hello_every: HELLO_EVERY,
            peer_timeout: PEER_TIMEOUT,
        }
    }
}
const TALK_CHECK_EVERY: Duration = Duration::from_millis(50);

/// How to start an [`Engine`].
#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// The name peers see, cut to 64 characters.
    pub display_name: String,
    /// UDP port; 0 lets the OS pick one.
    pub port: u16,
    /// The channel to join.
    pub channel: ChannelId,
    /// Makes the channel private: only peers with the same passphrase hear
    /// us or are heard. `None` is an open channel.
    pub passphrase: Option<Passphrase>,
    /// Microphone name, or `None` for the system default.
    pub input_device: Option<String>,
    /// Speaker name, or `None` for the system default.
    pub output_device: Option<String>,
    /// Peers to greet directly, for networks that block mDNS.
    pub static_peers: Vec<SocketAddr>,
    /// Mute playback while transmitting.
    pub half_duplex: bool,
    /// Beep when someone finishes talking and when we start.
    pub beeps: bool,
    /// How hard background noise is removed from the microphone.
    pub noise_suppression: NoiseSuppression,
    /// Bring quiet and loud talkers to the same level.
    pub auto_level: bool,
    /// How much the part of the voice that carries words is lifted.
    pub clarity: Clarity,
    /// Bring everyone we hear to the same level. It leaves senders that
    /// already level their own voice alone.
    pub even_voices: bool,
    /// Don't play a talker who is in the same room: the people here hear
    /// them already, and playing them too makes an echo.
    pub mute_nearby: bool,
    /// Where each press someone else finishes goes, as 48 kHz audio, for
    /// captions. Give it a bounded channel: a press that doesn't fit is
    /// dropped and counted in [`EngineStats::dropped_presses`]. `None` keeps
    /// nothing.
    pub transmissions: Option<Sender<Transmission>>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            display_name: "takkie".into(),
            port: 0,
            channel: ChannelId::MIN,
            passphrase: None,
            input_device: None,
            output_device: None,
            static_peers: Vec::new(),
            half_duplex: true,
            beeps: false,
            noise_suppression: NoiseSuppression::default(),
            auto_level: true,
            clarity: Clarity::default(),
            even_voices: false,
            mute_nearby: true,
            transmissions: None,
        }
    }
}

/// Why the engine couldn't start.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum EngineError {
    /// The UDP port is taken or not allowed.
    #[error("couldn't open UDP port {port}: {source}")]
    Bind {
        /// The port asked for.
        port: u16,
        /// What the OS said.
        #[source]
        source: io::Error,
    },
    /// A microphone or speaker couldn't be found or opened.
    #[error("audio: {0}")]
    Audio(#[from] SessionError),
    /// mDNS couldn't start.
    #[error(transparent)]
    Discovery(#[from] DiscoveryError),
    /// An engine thread couldn't start.
    #[error("couldn't start an engine thread: {0}")]
    Thread(#[source] io::Error),
    /// The channel key couldn't be derived from the passphrase.
    #[error(transparent)]
    Key(#[from] KeyError),
    /// The OS gave no random bytes for our id.
    #[error("couldn't get random bytes from the OS: {0}")]
    Random(getrandom::Error),
}

/// Another takkie, as the UI shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerInfo {
    /// Their id.
    pub id: PeerId,
    /// Display name; empty until their first Hello or mDNS record.
    pub name: String,
    /// Their channel.
    pub channel: ChannelId,
    /// Where we send to them.
    pub addr: SocketAddr,
    /// Whether their voice is playing right now.
    pub talking: bool,
    /// When we last heard from them: a Hello, audio or mDNS.
    pub last_seen: Instant,
    /// On our channel, but their packets don't match our passphrase.
    pub mismatch: bool,
    /// We chose not to hear them.
    pub muted: bool,
    /// Their voice reaches our microphone through the air: they are in the
    /// same room.
    pub nearby: bool,
}

/// Something the UI should react to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineEvent {
    /// A peer appeared.
    PeerJoined(PeerInfo),
    /// A peer's name, channel or address changed.
    PeerUpdated(PeerInfo),
    /// A peer left or went quiet.
    PeerLeft(PeerId),
    /// A peer's voice started playing.
    TalkStarted(PeerId),
    /// A peer's voice stopped.
    TalkStopped(PeerId),
    /// A peer on our channel uses another passphrase, or none while we use
    /// one, or one while we use none. We can't hear each other.
    WrongPassphrase(PeerId),
    /// A microphone or speaker is running.
    DeviceStarted {
        /// Which side.
        direction: Direction,
        /// Name and settings.
        description: String,
    },
    /// A device went away; the default is retried every couple of seconds.
    DeviceLost(Direction),
    /// Worth showing, like a device name that fell back to the default.
    Warning(String),
}

/// Running totals, for a stats line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineStats {
    /// Datagrams sent.
    pub packets_sent: u64,
    /// Sends that failed.
    pub send_errors: u64,
    /// Datagrams received.
    pub packets_received: u64,
    /// Received datagrams that weren't takkie packets.
    pub packets_invalid: u64,
    /// Packets on our channel that didn't match our passphrase.
    pub packets_mismatched: u64,
    /// Sealed packets refused because they were seen before.
    pub packets_replayed: u64,
    /// Lost frames rebuilt from FEC.
    pub frames_recovered: u64,
    /// Lost frames guessed by concealment.
    pub frames_concealed: u64,
    /// Lost frames played as silence.
    pub frames_silenced: u64,
    /// Mic samples dropped because the tx thread fell behind.
    pub mic_dropped: u64,
    /// Times the speaker ran dry.
    pub speaker_underruns: u64,
    /// The most audio the speaker has asked for in one go, in ms.
    pub speaker_block_ms: u64,
    /// Finished presses that didn't fit the transmissions queue.
    pub dropped_presses: u64,
}

/// Everything a UI draws, read without locks.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineSnapshot {
    /// Our id.
    pub id: PeerId,
    /// The name peers see.
    pub name: String,
    /// Our channel.
    pub channel: ChannelId,
    /// The channel has a passphrase.
    pub private: bool,
    /// Push-to-talk is held.
    pub transmitting: bool,
    /// Playback is muted.
    pub muted: bool,
    /// The speaker goes quiet while we transmit.
    pub half_duplex: bool,
    /// The start and end beeps are on.
    pub beeps: bool,
    /// How hard background noise is removed from the microphone.
    pub noise_suppression: NoiseSuppression,
    /// Quiet and loud talkers are brought to the same level.
    pub auto_level: bool,
    /// How much the part of the voice that carries words is lifted.
    pub clarity: Clarity,
    /// Something about the microphone the person should know.
    pub mic_advice: MicAdvice,
    /// Talkers in the same room aren't played.
    pub mute_nearby: bool,
    /// Playback volume.
    pub volume: f32,
    /// The latest mic level.
    pub mic: Level,
    /// The latest level we played, after volume and mute.
    pub speaker: Level,
    /// Audio waiting to be heard, in ms.
    pub buffer_ms: u32,
    /// Every known peer, in id order.
    pub peers: Vec<PeerInfo>,
    /// Running totals.
    pub stats: EngineStats,
}

enum Command {
    SetChannel(ChannelId, Option<Passphrase>),
    SetName(String),
    SetDevice(Direction, Option<String>),
    ReopenAudio,
}

// Peers keep 64 characters, and a name too big for a datagram would stop Hello.
fn station_name(name: &str) -> String {
    name.trim().chars().take(MAX_NAME).collect()
}

fn derive(
    passphrase: Option<&Passphrase>,
    channel: ChannelId,
) -> Result<Option<Arc<ChannelKey>>, KeyError> {
    passphrase
        .map(|passphrase| ChannelKey::derive(passphrase, channel).map(Arc::new))
        .transpose()
}

#[derive(Clone)]
struct Shared {
    channel: Arc<AtomicU8>,
    key: Arc<ArcSwapOption<ChannelKey>>,
    transmitting: Arc<AtomicBool>,
    level: Arc<LevelMeter>,
    voice: Arc<VoiceControls>,
    mix: MixShared,
    peers: Arc<ArcSwap<Vec<Peer>>>,
    sent: Arc<SendCounters>,
    received: Arc<RxCounters>,
    mismatched: Arc<ArcSwap<Vec<PeerId>>>,
    static_peers: Arc<ArcSwap<Vec<SocketAddr>>>,
    mic: Arc<ArcSwapOption<Counters>>,
    speaker: Arc<ArcSwapOption<Counters>>,
}

impl Shared {
    fn info(&self, peer: &Peer) -> PeerInfo {
        PeerInfo {
            id: peer.id,
            name: peer.name.clone(),
            channel: peer.channel,
            addr: peer.addr,
            talking: self.mix.talking.load().contains(&peer.id),
            last_seen: peer.last_seen,
            mismatch: self.mismatched.load().contains(&peer.id),
            muted: self.mix.controls.is_peer_muted(peer.id),
            nearby: self.mix.nearby.load().contains(&peer.id),
        }
    }

    fn device_counters<O: DeviceOpener>(&self, session: &AudioSession<O>) {
        self.mic.store(session.input_counters());
        self.speaker.store(session.output_counters());
    }
}

/// A running walkie-talkie. Dropping it stops every thread.
///
/// ```no_run
/// use takkie_engine::{Engine, EngineConfig, EngineEvent};
///
/// let (engine, events) = Engine::start(EngineConfig {
///     display_name: "Kitchen".into(),
///     ..EngineConfig::default()
/// })?;
/// engine.set_transmitting(true);
/// engine.set_transmitting(false);
/// for event in events.try_iter() {
///     if let EngineEvent::PeerJoined(peer) = event {
///         println!("{} joined", peer.name);
///     }
/// }
/// println!("{} peers", engine.snapshot().peers.len());
/// # Ok::<(), takkie_engine::EngineError>(())
/// ```
pub struct Engine {
    id: PeerId,
    port: u16,
    name: ArcSwap<String>,
    shared: Shared,
    hello: Option<HelloThread>,
    commands: Option<Sender<Command>>,
    control: Option<JoinHandle<()>>,
    send: Option<SendThread>,
    _rx: RxThread,
    _peers: PeerThread,
}

impl Engine {
    /// Opens the UDP port and the audio devices, announces us over mDNS
    /// and starts every thread. Events arrive on the returned receiver.
    ///
    /// # Errors
    /// [`EngineError`] if the port, a device, mDNS or a thread can't start.
    pub fn start(config: EngineConfig) -> Result<(Self, Receiver<EngineEvent>), EngineError> {
        let transport = UdpTransport::bind(config.port).map_err(|source| EngineError::Bind {
            port: config.port,
            source,
        })?;
        Self::start_with(
            config,
            CpalOpener,
            Arc::new(transport),
            true,
            Tuning::default(),
        )
    }

    pub(crate) fn start_with<O: DeviceOpener + 'static>(
        config: EngineConfig,
        opener: O,
        transport: Arc<dyn Transport>,
        mdns: bool,
        tuning: Tuning,
    ) -> Result<(Self, Receiver<EngineEvent>), EngineError> {
        let id = new_id()?;
        let name = station_name(&config.display_name);
        let key = Arc::new(ArcSwapOption::new(derive(
            config.passphrase.as_ref(),
            config.channel,
        )?));
        let port = transport.local_addr().port();
        let channel = Arc::new(AtomicU8::new(config.channel.get()));
        let targets = Arc::new(ArcSwap::from_pointee(Vec::new()));
        let transmitting = Arc::new(AtomicBool::new(false));
        let level = Arc::new(LevelMeter::default());
        let mix = MixShared {
            transmitting: Arc::clone(&transmitting),
            transmissions: config.transmissions.clone(),
            ..MixShared::default()
        };
        mix.controls.set_half_duplex(config.half_duplex);
        mix.controls.set_beeps(config.beeps);
        mix.controls.set_even_voices(config.even_voices);
        mix.controls.set_mute_nearby(config.mute_nearby);
        let voice = VoiceControls::default();
        voice.set_noise_suppression(config.noise_suppression);
        voice.set_auto_level(config.auto_level);
        voice.set_clarity(config.clarity);

        let (packets_in, packets) = unbounded();
        let (news_in, news) = unbounded();
        let (peer_events_in, peer_events) = unbounded();
        let table = Peers::new(
            Arc::clone(&channel),
            Arc::clone(&targets),
            tuning.peer_timeout,
        );
        let peer_view = table.view();
        let peers = PeerThread::spawn(
            news,
            table,
            PeerOutputs {
                events: peer_events_in,
                mixer: packets_in.clone(),
            },
        )
        .map_err(EngineError::Thread)?;
        let rx = RxThread::spawn_keyed(
            Arc::clone(&transport),
            id,
            Arc::clone(&channel),
            Arc::clone(&key),
            RxOutputs {
                audio: packets_in,
                peers: news_in.clone(),
            },
        )
        .map_err(EngineError::Thread)?;
        let (tx_events, tx_out) = unbounded();
        let sender = Arc::new(
            PacketSender::new(transport, id, Arc::clone(&channel), targets)
                .with_key(Arc::clone(&key)),
        );
        let send = SendThread::spawn(tx_out, Arc::clone(&sender)).map_err(EngineError::Thread)?;

        let shared = Shared {
            channel,
            key,
            transmitting,
            level,
            voice: Arc::new(voice),
            mix,
            peers: peer_view,
            sent: sender.counters(),
            received: rx.counters(),
            mismatched: rx.mismatched(),
            static_peers: Arc::new(ArcSwap::from_pointee(config.static_peers)),
            mic: Arc::default(),
            speaker: Arc::default(),
        };
        let (session, started) = AudioSession::start(
            opener,
            config.input_device.as_deref(),
            config.output_device.as_deref(),
            Wiring {
                transmitting: Arc::clone(&shared.transmitting),
                level: Arc::clone(&shared.level),
                voice: Arc::clone(&shared.voice),
                tx_events,
                packets,
                mix: shared.mix.clone(),
            },
        )?;
        shared.device_counters(&session);
        let (events, events_out) = unbounded();
        for event in started {
            let _ = events.send(audio_event(event));
        }

        let mdns = if mdns {
            let discovery = Discovery::start(&Announcement {
                id,
                name: name.clone(),
                channel: config.channel,
                port,
            })?;
            Some((Browser::spawn(&discovery, news_in)?, discovery))
        } else {
            None
        };

        let (commands, commands_out) = unbounded();
        let control = Control {
            session,
            mdns,
            shared: shared.clone(),
            events,
            heard: Vec::new(),
            mismatched: Vec::new(),
        };
        let control = thread::Builder::new()
            .name("takkie-control".into())
            .spawn(move || control.run(&commands_out, peer_events))
            .map_err(EngineError::Thread)?;
        let hello = HelloThread::spawn(
            sender,
            &name,
            tuning.hello_every,
            Arc::clone(&shared.peers),
            Arc::clone(&shared.static_peers),
        )
        .map_err(EngineError::Thread)?;

        tracing::info!(%id, port, channel = %config.channel, "engine started");
        let engine = Self {
            id,
            port,
            name: ArcSwap::from_pointee(name),
            shared,
            hello: Some(hello),
            commands: Some(commands),
            control: Some(control),
            send: Some(send),
            _rx: rx,
            _peers: peers,
        };
        Ok((engine, events_out))
    }

    /// Our id on the network.
    #[must_use]
    pub fn id(&self) -> PeerId {
        self.id
    }

    /// The UDP port we listen on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Push-to-talk. Takes effect on the next 20 ms frame.
    pub fn set_transmitting(&self, on: bool) {
        self.shared.transmitting.store(on, Relaxed);
    }

    /// Says Hello to `addr` from now on, for a peer discovery can't find.
    /// Returns `false` if it was on the list already.
    pub fn add_peer(&self, addr: SocketAddr) -> bool {
        let mut added = false;
        self.shared.static_peers.rcu(|peers| {
            added = !peers.contains(&addr);
            let mut peers = Vec::clone(peers);
            if added {
                peers.push(addr);
            }
            peers
        });
        if added {
            tracing::info!(%addr, "calling a peer by address");
        }
        added
    }

    /// Stops calling `addr`; a peer already found stays until it leaves.
    /// Returns `false` if it wasn't added.
    pub fn remove_peer(&self, addr: SocketAddr) -> bool {
        let mut removed = false;
        self.shared.static_peers.rcu(|peers| {
            removed = peers.contains(&addr);
            peers
                .iter()
                .copied()
                .filter(|peer| *peer != addr)
                .collect::<Vec<_>>()
        });
        if removed {
            tracing::info!(%addr, "no longer calling a peer by address");
        }
        removed
    }

    /// Moves to `channel`, private if `passphrase` is given and open if
    /// not. The same channel with another passphrase is fine too.
    pub fn set_channel(&self, channel: ChannelId, passphrase: Option<Passphrase>) {
        self.command(Command::SetChannel(channel, passphrase));
    }

    /// Closes and reopens the microphone and speaker on the system's
    /// current defaults. Call it when sound should move, for example after
    /// a headset is plugged in on a phone.
    pub fn reopen_audio(&self) {
        self.command(Command::ReopenAudio);
    }

    /// Changes the name peers see: the next Hello carries it and mDNS
    /// announces it again. Returns `false`, changing nothing, if it is blank.
    /// Past 64 characters it is cut short, as peers would cut it anyway.
    pub fn set_display_name(&self, name: &str) -> bool {
        let name = station_name(name);
        if name.is_empty() {
            return false;
        }
        if let Some(hello) = &self.hello {
            hello.set_name(&name);
        }
        self.name.store(Arc::new(name.clone()));
        self.command(Command::SetName(name));
        true
    }

    /// Moves the microphone or the speaker to the device called `name`, or
    /// back to following the system default with `None`. A name that isn't
    /// there falls back to the default, with a [`EngineEvent::Warning`].
    pub fn set_device(&self, direction: Direction, name: Option<&str>) {
        self.command(Command::SetDevice(direction, name.map(str::to_owned)));
    }

    fn command(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }

    /// Silences what we hear.
    pub fn set_muted(&self, muted: bool) {
        self.shared.mix.controls.set_muted(muted);
    }

    /// Silences one peer for us only, until they or we restart.
    pub fn set_peer_muted(&self, peer: PeerId, muted: bool) {
        self.shared.mix.controls.set_peer_muted(peer, muted);
    }

    /// Sets how hard background noise is removed from the microphone.
    pub fn set_noise_suppression(&self, level: NoiseSuppression) {
        self.shared.voice.set_noise_suppression(level);
    }

    /// Turns the automatic microphone level on or off.
    pub fn set_auto_level(&self, on: bool) {
        self.shared.voice.set_auto_level(on);
    }

    /// Sets how much the part of the voice that carries words is lifted.
    pub fn set_clarity(&self, clarity: Clarity) {
        self.shared.voice.set_clarity(clarity);
    }

    /// Stops playing talkers who are in the same room, or plays everyone.
    pub fn set_mute_nearby(&self, on: bool) {
        self.shared.mix.controls.set_mute_nearby(on);
    }

    /// Turns the start and end beeps on or off.
    pub fn set_beeps(&self, on: bool) {
        self.shared.mix.controls.set_beeps(on);
    }

    /// Makes the speaker go quiet while we transmit, or not.
    pub fn set_half_duplex(&self, on: bool) {
        self.shared.mix.controls.set_half_duplex(on);
    }

    /// Plays a short tone on our speaker only, to check it. It follows the
    /// volume, and plays even when muted.
    pub fn play_test_sound(&self) {
        self.shared.mix.controls.play_test_sound();
    }

    /// Playback volume: 1.0 is unchanged, clamped to 0.0..=2.0.
    pub fn set_volume(&self, volume: f32) {
        self.shared.mix.controls.set_volume(volume);
    }

    /// The microphones and speakers on this machine.
    ///
    /// # Errors
    /// [`EngineError::Audio`] if the audio system can't be asked.
    pub fn list_devices() -> Result<DeviceList, EngineError> {
        list_devices().map_err(|error| EngineError::Audio(error.into()))
    }

    /// What the UI draws: peers, talking, levels, buffer and stats.
    #[must_use]
    pub fn snapshot(&self) -> EngineSnapshot {
        let shared = &self.shared;
        let total = |counters: &ArcSwapOption<Counters>, pick: fn(&Counters) -> u64| {
            counters.load().as_deref().map_or(0, pick)
        };
        let mix = &shared.mix.counters;
        EngineSnapshot {
            id: self.id,
            name: String::clone(&self.name.load()),
            channel: ChannelId::try_from(shared.channel.load(Relaxed)).unwrap_or(ChannelId::MIN),
            private: shared.key.load().is_some(),
            transmitting: shared.transmitting.load(Relaxed),
            muted: shared.mix.controls.is_muted(),
            half_duplex: shared.mix.controls.is_half_duplex(),
            beeps: shared.mix.controls.beeps(),
            noise_suppression: shared.voice.noise_suppression(),
            auto_level: shared.voice.auto_level(),
            clarity: shared.voice.clarity(),
            mic_advice: shared.voice.mic_advice(),
            mute_nearby: shared.mix.controls.mute_nearby(),
            volume: shared.mix.controls.volume(),
            mic: shared.level.get(),
            speaker: shared.mix.level.get(),
            buffer_ms: mix.buffer_ms.load(Relaxed),
            peers: shared
                .peers
                .load()
                .iter()
                .map(|peer| shared.info(peer))
                .collect(),
            stats: EngineStats {
                packets_sent: shared.sent.sent.load(Relaxed),
                send_errors: shared.sent.errors.load(Relaxed),
                packets_received: shared.received.received.load(Relaxed),
                packets_invalid: shared.received.invalid.load(Relaxed),
                packets_mismatched: shared.received.mismatched.load(Relaxed),
                packets_replayed: shared.received.replayed.load(Relaxed),
                frames_recovered: mix.recovered.load(Relaxed),
                frames_concealed: mix.concealed.load(Relaxed),
                frames_silenced: mix.silenced.load(Relaxed),
                mic_dropped: total(&shared.mic, |c| c.dropped.load(Relaxed)),
                speaker_underruns: total(&shared.speaker, |c| c.underruns.load(Relaxed)),
                speaker_block_ms: u64::from(mix.block_ms.load(Relaxed)),
                dropped_presses: mix.dropped_presses.load(Relaxed),
            },
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // No audio may follow our Bye, and Bye goes before the mDNS goodbye in the control thread.
        self.shared.transmitting.store(false, Relaxed);
        drop(self.send.take());
        drop(self.hello.take());
        drop(self.commands.take());
        if let Some(control) = self.control.take() {
            join_within(control, STOP_WITHIN + MDNS_GOODBYE);
        }
    }
}

struct Control<O: DeviceOpener> {
    session: AudioSession<O>,
    mdns: Option<(Browser, Discovery)>,
    shared: Shared,
    events: Sender<EngineEvent>,
    heard: Vec<PeerId>,
    mismatched: Vec<PeerId>,
}

impl<O: DeviceOpener> Control<O> {
    fn run(mut self, commands: &Receiver<Command>, mut peer_events: Receiver<PeerEvent>) {
        let mut next_poll = Instant::now() + POLL_EVERY;
        let mut next_announce = Instant::now() + ANNOUNCE_EVERY;
        loop {
            select! {
                recv(commands) -> command => match command {
                    Ok(Command::SetChannel(channel, passphrase)) => {
                        let key = match derive(passphrase.as_ref(), channel) {
                            Ok(key) => key,
                            Err(error) => {
                                tracing::error!("staying where we are: {error}");
                                continue;
                            }
                        };
                        tracing::info!(%channel, private = key.is_some(), "channel changed");
                        self.shared.key.store(key);
                        self.shared.channel.store(channel.get(), Relaxed);
                        if let Some((_, discovery)) = &mut self.mdns
                            && let Err(error) = discovery.set_channel(channel)
                        {
                            tracing::warn!("couldn't announce channel {channel}: {error}");
                        }
                    }
                    Ok(Command::SetName(name)) => {
                        tracing::info!(%name, "renamed");
                        if let Some((_, discovery)) = &mut self.mdns
                            && let Err(error) = discovery.set_name(&name)
                        {
                            tracing::warn!("couldn't announce the new name: {error}");
                        }
                    }
                    Ok(Command::SetDevice(direction, name)) => {
                        tracing::info!(?name, "switching the {direction}");
                        let changes = self.session.switch(direction, name.as_deref());
                        self.shared.device_counters(&self.session);
                        for change in changes {
                            self.send(audio_event(change));
                        }
                    }
                    Ok(Command::ReopenAudio) => {
                        tracing::info!("reopening the microphone and speaker");
                        self.session.reopen();
                    }
                    Err(_) => break,
                },
                recv(peer_events) -> event => match event {
                    Ok(event) => self.peer(event),
                    Err(_) => peer_events = never(),
                },
                default(TALK_CHECK_EVERY) => {}
            }
            self.talk();
            self.mismatches();
            let now = Instant::now();
            if now >= next_poll {
                let changes = self.session.poll(now);
                if !changes.is_empty() {
                    self.shared.device_counters(&self.session);
                }
                for change in changes {
                    self.send(audio_event(change));
                }
                next_poll = now + POLL_EVERY;
            }
            if now >= next_announce {
                if let Some((_, discovery)) = &self.mdns
                    && let Err(error) = discovery.announce_again()
                {
                    tracing::debug!("couldn't announce again: {error}");
                }
                next_announce = now + ANNOUNCE_EVERY;
            }
        }
        drop(self.mdns.take());
    }

    fn send(&self, event: EngineEvent) {
        let _ = self.events.send(event);
    }

    fn peer(&self, event: PeerEvent) {
        let find = |id: PeerId| {
            let peers = self.shared.peers.load();
            peers
                .iter()
                .find(|peer| peer.id == id)
                .map(|peer| self.shared.info(peer))
        };
        let event = match event {
            PeerEvent::Joined(id) => find(id).map(EngineEvent::PeerJoined),
            PeerEvent::Updated(id) => find(id).map(EngineEvent::PeerUpdated),
            PeerEvent::Left(id) => {
                self.shared.mix.controls.set_peer_muted(id, false);
                Some(EngineEvent::PeerLeft(id))
            }
        };
        if let Some(event) = event {
            match &event {
                EngineEvent::PeerJoined(peer) => {
                    tracing::info!(id = %peer.id, name = %peer.name, channel = %peer.channel, addr = %peer.addr, "peer joined");
                }
                EngineEvent::PeerLeft(id) => tracing::info!(%id, "peer left"),
                _ => {}
            }
            self.send(event);
        }
    }

    fn talk(&mut self) {
        let talking = self.shared.mix.talking.load();
        if **talking == self.heard {
            return;
        }
        for &id in talking.iter().filter(|id| !self.heard.contains(id)) {
            self.send(EngineEvent::TalkStarted(id));
        }
        for &id in self.heard.iter().filter(|id| !talking.contains(id)) {
            self.send(EngineEvent::TalkStopped(id));
        }
        self.heard = talking.to_vec();
    }
}

impl<O: DeviceOpener> Control<O> {
    fn mismatches(&mut self) {
        let now = self.shared.mismatched.load();
        if **now == self.mismatched {
            return;
        }
        for &id in now.iter().filter(|id| !self.mismatched.contains(id)) {
            tracing::warn!(%id, "a peer on our channel doesn't match our passphrase");
            self.send(EngineEvent::WrongPassphrase(id));
        }
        self.mismatched = now.to_vec();
    }
}

fn audio_event(event: AudioEvent) -> EngineEvent {
    match event {
        AudioEvent::Started {
            direction,
            description,
        } => {
            tracing::info!("{direction} started: {description}");
            EngineEvent::DeviceStarted {
                direction,
                description,
            }
        }
        AudioEvent::Warning(warning) => {
            tracing::warn!("{warning}");
            EngineEvent::Warning(warning)
        }
        AudioEvent::DeviceLost(direction) => {
            tracing::warn!("{direction} lost, retrying the default");
            EngineEvent::DeviceLost(direction)
        }
    }
}

// Half of every nonce, so it has to come from the OS random generator.
fn new_id() -> Result<PeerId, EngineError> {
    getrandom::u64()
        .map(PeerId::new)
        .map_err(EngineError::Random)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::fake::{FakeSink, FakeSource, LiveSink, LiveSource, Signal};
    use crate::audio::session::Opened;
    use crate::audio::{AudioSink, AudioSource};
    use crate::net::MemoryNetwork;

    const RATE: u32 = 48_000;
    const AMPLITUDE: f32 = 0.4;

    struct Fakes {
        mic: Signal,
        speaker: LiveSink,
    }

    impl DeviceOpener for Fakes {
        fn open_input(
            &mut self,
            _: Option<&str>,
        ) -> Result<Opened<Box<dyn AudioSource>>, SessionError> {
            Ok(Opened {
                stream: Box::new(LiveSource::new(FakeSource::new(RATE, self.mic.clone()))),
                description: "fake mic".into(),
                counters: Arc::default(),
                warning: None,
            })
        }

        fn open_output(
            &mut self,
            _: Option<&str>,
        ) -> Result<Opened<Box<dyn AudioSink>>, SessionError> {
            Ok(Opened {
                stream: Box::new(self.speaker.clone()),
                description: "fake speaker".into(),
                counters: Arc::default(),
                warning: None,
            })
        }
    }

    struct Node {
        engine: Engine,
        events: Receiver<EngineEvent>,
        speaker: LiveSink,
        addr: SocketAddr,
    }

    fn node(network: &MemoryNetwork, name: &str, static_peers: Vec<SocketAddr>) -> Node {
        node_on(network, name, 3, 440.0, static_peers)
    }

    fn node_on(
        network: &MemoryNetwork,
        name: &str,
        channel: u8,
        frequency: f32,
        static_peers: Vec<SocketAddr>,
    ) -> Node {
        node_with(network, name, channel, frequency, None, static_peers)
    }

    fn secret(passphrase: &str) -> Option<Passphrase> {
        Some(Passphrase::new(passphrase.to_owned()).unwrap())
    }

    fn node_with(
        network: &MemoryNetwork,
        name: &str,
        channel: u8,
        frequency: f32,
        passphrase: Option<&str>,
        static_peers: Vec<SocketAddr>,
    ) -> Node {
        let config = EngineConfig {
            display_name: name.into(),
            channel: ChannelId::try_from(channel).unwrap(),
            passphrase: passphrase.and_then(secret),
            static_peers,
            ..EngineConfig::default()
        };
        started(network, frequency, config)
    }

    // The fake microphones play tones: noise suppression removes them, and
    // the tests compare levels, which the automatic level changes.
    fn started(network: &MemoryNetwork, frequency: f32, config: EngineConfig) -> Node {
        let config = EngineConfig {
            noise_suppression: NoiseSuppression::Off,
            auto_level: false,
            clarity: Clarity::Off,
            even_voices: false,
            ..config
        };
        let speaker = LiveSink::new(FakeSink::new(RATE, RATE as usize / 5));
        let transport = Arc::new(network.bind(0));
        let addr = transport.local_addr();
        let fakes = Fakes {
            mic: Signal::Sine {
                frequency,
                amplitude: AMPLITUDE,
            },
            speaker: speaker.clone(),
        };
        let fast = Tuning {
            hello_every: Duration::from_millis(100),
            peer_timeout: Duration::from_secs(1),
        };
        let (engine, events) = Engine::start_with(config, fakes, transport, false, fast).unwrap();
        Node {
            engine,
            events,
            speaker,
            addr,
        }
    }

    fn level(speaker: &LiveSink) -> f32 {
        let heard = speaker.last(RATE as usize / 5);
        (heard.iter().map(|s| s * s).sum::<f32>() / heard.len() as f32).sqrt()
    }

    fn settle(speaker: &LiveSink, done: impl Fn(f32) -> bool) -> f32 {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let heard = level(speaker);
            if done(heard) || Instant::now() >= deadline {
                return heard;
            }
            after(50);
        }
    }

    fn pitch(speaker: &LiveSink) -> f32 {
        let heard = speaker.last(RATE as usize / 5);
        let crossings = heard
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count();
        crossings as f32 / 2.0 / (heard.len() as f32 / RATE as f32)
    }

    fn hears_only(speaker: &LiveSink, frequency: f32) -> (f32, f32) {
        let tone = AMPLITUDE / 2.0_f32.sqrt();
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let (level, pitch) = (level(speaker), pitch(speaker));
            let right =
                (level - tone).abs() / tone < 0.3 && (pitch - frequency).abs() / frequency < 0.05;
            if right || Instant::now() >= deadline {
                return (level, pitch);
            }
            after(50);
        }
    }

    fn eventually(done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !done() {
            if Instant::now() >= deadline {
                return false;
            }
            after(20);
        }
        true
    }

    fn after(ms: u64) {
        thread::sleep(Duration::from_millis(ms));
    }

    fn wait_for(
        events: &Receiver<EngineEvent>,
        want: impl Fn(&EngineEvent) -> bool,
    ) -> EngineEvent {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = events.recv_timeout(left).unwrap();
            if want(&event) {
                return event;
            }
        }
    }

    #[test]
    fn commands_change_what_the_other_side_hears() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        let a = node(&network, "A", vec![b.addr]);
        let tone = AMPLITUDE / 2.0_f32.sqrt();

        after(3_000);
        let heard = level(&b.speaker);
        assert!(heard < 0.01, "B heard {heard} before A talked");

        a.engine.set_transmitting(true);
        let full = settle(&b.speaker, |heard| (heard - tone).abs() / tone < 0.3);
        assert!(
            (full - tone).abs() / tone < 0.3,
            "B heard {full}, A sent {tone}"
        );

        b.engine.set_volume(0.5);
        let half = settle(&b.speaker, |heard| (heard / full - 0.5).abs() < 0.1);
        assert!(
            (half / full - 0.5).abs() < 0.1,
            "half volume gave {half} of {full}"
        );

        b.engine.set_muted(true);
        let heard = settle(&b.speaker, |heard| heard < 0.01);
        assert!(heard < 0.01, "muted B heard {heard}");
        assert!(b.engine.snapshot().speaker.rms < 0.01);

        b.engine.set_muted(false);
        b.engine.set_channel(ChannelId::try_from(4).unwrap(), None);
        let heard = settle(&b.speaker, |heard| heard < 0.01);
        assert!(heard < 0.01, "B on channel 4 heard {heard}");

        b.engine.set_channel(ChannelId::try_from(3).unwrap(), None);
        let heard = settle(&b.speaker, |heard| heard > 0.1);
        assert!(heard > 0.1, "B back on channel 3 heard {heard}");

        a.engine.set_transmitting(false);
        let heard = settle(&b.speaker, |heard| heard < 0.01);
        assert!(heard < 0.01, "B heard {heard} after A let go");
    }

    #[test]
    fn peers_see_a_new_name_without_a_restart() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        let a = node(&network, "A", vec![b.addr]);
        let named = |name: &str| {
            b.engine
                .snapshot()
                .peers
                .iter()
                .any(|peer| peer.name == name)
        };
        assert!(eventually(|| named("A")));

        assert!(!a.engine.set_display_name("   "));
        assert_eq!(a.engine.snapshot().name, "A");
        assert!(a.engine.set_display_name(" Kitchen "));
        assert_eq!(a.engine.snapshot().name, "Kitchen");
        assert!(eventually(|| named("Kitchen")));
        assert_eq!(b.engine.snapshot().peers.len(), 1);

        assert!(a.engine.set_display_name(&"n".repeat(300)));
        assert_eq!(a.engine.snapshot().name, "n".repeat(64));
        assert!(eventually(|| named(&"n".repeat(64))));
    }

    #[test]
    fn the_speaker_moves_and_plays_a_test_sound_while_running() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        assert!(b.engine.snapshot().half_duplex);
        b.engine.set_half_duplex(false);
        assert!(!b.engine.snapshot().half_duplex);

        while b.events.try_recv().is_ok() {}
        b.engine.set_device(Direction::Output, Some("usb"));
        wait_for(&b.events, |event| {
            matches!(
                event,
                EngineEvent::DeviceStarted {
                    direction: Direction::Output,
                    ..
                }
            )
        });

        after(300);
        assert!(level(&b.speaker) < 0.01);
        b.engine.play_test_sound();
        let heard = settle(&b.speaker, |heard| heard > 0.05);
        assert!(heard > 0.05, "the test sound gave {heard}");
        let heard = settle(&b.speaker, |heard| heard < 0.01);
        assert!(heard < 0.01, "the test sound didn't stop: {heard}");
    }

    #[test]
    fn audio_comes_back_after_a_channel_switch_longer_than_the_peer_timeout() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        let a = node(&network, "A", vec![b.addr]);
        a.engine.set_transmitting(true);
        let heard = settle(&b.speaker, |heard| heard > 0.1);
        assert!(heard > 0.1, "B heard {heard} before switching");

        b.engine.set_channel(ChannelId::try_from(4).unwrap(), None);
        after(3_000);
        let heard = level(&b.speaker);
        assert!(heard < 0.01, "B on channel 4 heard {heard}");
        let away = b.engine.snapshot();
        assert_eq!(away.peers.len(), 1);
        assert_eq!(away.peers[0].channel.get(), 3);

        b.engine.set_channel(ChannelId::try_from(3).unwrap(), None);
        let heard = settle(&b.speaker, |heard| heard > 0.1);
        assert!(heard > 0.1, "B back on channel 3 heard {heard}");
    }

    #[test]
    fn two_groups_on_different_channels_never_hear_each_other() {
        let network = MemoryNetwork::new();
        let tone = AMPLITUDE / 2.0_f32.sqrt();
        let a = node_on(&network, "A", 3, 440.0, Vec::new());
        let b = node_on(&network, "B", 3, 440.0, vec![a.addr]);
        let c = node_on(&network, "C", 5, 1_000.0, vec![a.addr, b.addr]);
        let d = node_on(&network, "D", 5, 1_000.0, vec![a.addr, b.addr, c.addr]);
        let close = |(level, pitch): (f32, f32), frequency: f32| {
            (level - tone).abs() / tone < 0.3 && (pitch - frequency).abs() / frequency < 0.05
        };

        a.engine.set_transmitting(true);
        c.engine.set_transmitting(true);
        let b_heard = hears_only(&b.speaker, 440.0);
        let d_heard = hears_only(&d.speaker, 1_000.0);
        assert!(
            close(b_heard, 440.0),
            "B heard {b_heard:?}, wanted A's 440 Hz alone"
        );
        assert!(
            close(d_heard, 1_000.0),
            "D heard {d_heard:?}, wanted C's 1000 Hz alone"
        );
        assert_eq!(b.engine.snapshot().peers.len(), 3);

        d.engine.set_channel(ChannelId::try_from(3).unwrap(), None);
        let d_heard = hears_only(&d.speaker, 440.0);
        assert!(
            close(d_heard, 440.0),
            "D on channel 3 heard {d_heard:?}, wanted A's 440 Hz"
        );
        let b_heard = hears_only(&b.speaker, 440.0);
        assert!(close(b_heard, 440.0), "B heard {b_heard:?} after D joined");
    }

    fn beeped(speaker: &LiveSink) -> bool {
        const WINDOW: usize = RATE as usize * 60 / 1_000;
        speaker
            .last(usize::MAX)
            .windows(WINDOW)
            .step_by(WINDOW / 6)
            .any(|window| {
                let level = (window.iter().map(|s| s * s).sum::<f32>() / WINDOW as f32).sqrt();
                let crossings = window
                    .windows(2)
                    .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
                    .count();
                level > 0.1 && (114..=126).contains(&crossings)
            })
    }

    #[test]
    fn the_snapshot_says_whether_the_speaker_goes_quiet_while_talking() {
        let network = MemoryNetwork::new();
        let node = |half_duplex| {
            let config = EngineConfig {
                display_name: "A".into(),
                half_duplex,
                ..EngineConfig::default()
            };
            started(&network, 440.0, config)
        };
        assert!(node(true).engine.snapshot().half_duplex);
        assert!(!node(false).engine.snapshot().half_duplex);
    }

    #[test]
    fn a_beep_ends_a_transmission_only_for_those_who_asked() {
        let network = MemoryNetwork::new();
        let channel = ChannelId::try_from(3).unwrap();
        let listener = |name: &str, beeps, static_peers| {
            let config = EngineConfig {
                display_name: name.into(),
                channel,
                beeps,
                static_peers,
                ..EngineConfig::default()
            };
            started(&network, 440.0, config)
        };
        let b = listener("B", true, Vec::new());
        let c = listener("C", false, Vec::new());
        let a = node_on(&network, "A", 3, 440.0, vec![b.addr, c.addr]);
        let a_id = a.engine.id();

        a.engine.set_transmitting(true);
        let started = EngineEvent::TalkStarted(a_id);
        wait_for(&b.events, |e| *e == started);
        wait_for(&c.events, |e| *e == started);
        after(300);
        assert!(!beeped(&b.speaker), "a beep before the end");
        a.engine.set_transmitting(false);
        let stopped = EngineEvent::TalkStopped(a_id);
        wait_for(&b.events, |e| *e == stopped);
        wait_for(&c.events, |e| *e == stopped);

        assert!(eventually(|| beeped(&b.speaker)), "B heard no beep");
        assert!(!beeped(&c.speaker), "C beeped without asking");
        assert!(b.engine.snapshot().beeps && !c.engine.snapshot().beeps);

        c.engine.set_beeps(true);
        assert!(c.engine.snapshot().beeps);

        let before = c.engine.snapshot();
        assert_eq!(before.noise_suppression, NoiseSuppression::Off);
        assert!(!before.auto_level);
        assert_eq!(before.clarity, Clarity::Off);
        assert_eq!(before.mic_advice, MicAdvice::Fine);
        c.engine.set_noise_suppression(NoiseSuppression::Strong);
        c.engine.set_auto_level(true);
        c.engine.set_clarity(Clarity::Normal);
        let after = c.engine.snapshot();
        assert_eq!(after.noise_suppression, NoiseSuppression::Strong);
        assert!(after.auto_level);
        assert_eq!(after.clarity, Clarity::Normal);
        a.engine.set_transmitting(true);
        wait_for(&c.events, |e| *e == started);
        a.engine.set_transmitting(false);
        wait_for(&c.events, |e| *e == stopped);
        assert!(eventually(|| beeped(&c.speaker)), "C heard no beep");
    }

    #[test]
    fn muting_one_peer_leaves_the_other_audible() {
        let network = MemoryNetwork::new();
        let tone = AMPLITUDE / 2.0_f32.sqrt();
        let b = node(&network, "B", Vec::new());
        let a = node_on(&network, "A", 3, 440.0, vec![b.addr]);
        let c = node_on(&network, "C", 3, 1_000.0, vec![b.addr]);
        let c_id = c.engine.id();
        let close = |(level, pitch): (f32, f32)| {
            (level - tone).abs() / tone < 0.3 && (pitch - 440.0).abs() / 440.0 < 0.05
        };

        a.engine.set_transmitting(true);
        c.engine.set_transmitting(true);
        let both = settle(&b.speaker, |level| level > tone * 1.2);
        assert!(both > tone * 1.2, "B heard {both}, wanted two voices");

        b.engine.set_peer_muted(c_id, true);
        let heard = hears_only(&b.speaker, 440.0);
        assert!(close(heard), "B heard {heard:?}, wanted A's 440 Hz alone");
        let muted = b.engine.snapshot();
        let muted: Vec<bool> = muted
            .peers
            .iter()
            .map(|peer| peer.muted && peer.talking)
            .collect();
        assert_eq!(muted.iter().filter(|m| **m).count(), 1);
        assert_eq!(muted.len(), 2);

        b.engine.set_peer_muted(c_id, false);
        let both = settle(&b.speaker, |level| level > tone * 1.2);
        assert!(both > tone * 1.2, "B heard {both} after unmuting");

        b.engine.set_peer_muted(c_id, true);
        drop(c);
        wait_for(&b.events, |e| *e == EngineEvent::PeerLeft(c_id));
        assert!(!b.engine.shared.mix.controls.is_peer_muted(c_id));
    }

    #[test]
    fn only_the_same_passphrase_hears_or_is_heard() {
        let network = MemoryNetwork::new();
        let tone = AMPLITUDE / 2.0_f32.sqrt();
        let alpha = Some("alpha");
        let a = node_with(&network, "A", 3, 440.0, alpha, Vec::new());
        let b = node_with(&network, "B", 3, 440.0, alpha, vec![a.addr]);
        let open = node_with(&network, "Open", 3, 1_000.0, None, vec![a.addr, b.addr]);
        let other = node_with(
            &network,
            "Other",
            3,
            1_000.0,
            Some("beta"),
            vec![a.addr, b.addr, open.addr],
        );
        let alone = |(level, pitch): (f32, f32)| {
            (level - tone).abs() / tone < 0.3 && (pitch - 440.0).abs() / 440.0 < 0.05
        };

        a.engine.set_transmitting(true);
        let heard = hears_only(&b.speaker, 440.0);
        assert!(alone(heard), "B heard {heard:?}, wanted A alone");
        for outsider in [&open, &other] {
            let heard = settle(&outsider.speaker, |heard| heard < 0.01);
            assert!(heard < 0.01, "an outsider heard {heard}");
        }

        open.engine.set_transmitting(true);
        other.engine.set_transmitting(true);
        after(600);
        let heard = hears_only(&b.speaker, 440.0);
        assert!(alone(heard), "B heard {heard:?} while outsiders talked");

        let inside = b.engine.snapshot();
        assert!(inside.private);
        assert_eq!(inside.peers.len(), 3);
        assert!(inside.stats.packets_mismatched > 0);
        assert!(!open.engine.snapshot().private);

        let flagged = |snapshot: &EngineSnapshot| -> Vec<PeerId> {
            let mut ids: Vec<PeerId> = snapshot
                .peers
                .iter()
                .filter(|peer| peer.mismatch)
                .map(|peer| peer.id)
                .collect();
            ids.sort();
            ids
        };
        let mut outsiders = vec![open.engine.id(), other.engine.id()];
        outsiders.sort();
        assert_eq!(flagged(&inside), outsiders);
        let mut reported = Vec::new();
        while reported.len() < 2 {
            let EngineEvent::WrongPassphrase(id) =
                wait_for(&b.events, |e| matches!(e, EngineEvent::WrongPassphrase(_)))
            else {
                unreachable!("waited for a wrong passphrase");
            };
            reported.push(id);
        }
        reported.sort();
        assert_eq!(reported, outsiders);
        let from_outside = flagged(&other.engine.snapshot());
        assert!(from_outside.contains(&a.engine.id()));
        assert!(from_outside.contains(&open.engine.id()));
    }

    #[test]
    fn a_channel_can_go_private_and_open_again_while_running() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        let a = node(&network, "A", vec![b.addr]);
        let three = ChannelId::try_from(3).unwrap();
        a.engine.set_transmitting(true);
        let heard = settle(&b.speaker, |heard| heard > 0.1);
        assert!(heard > 0.1, "open: B heard {heard}");

        a.engine.set_channel(three, secret("alpha"));
        let heard = settle(&b.speaker, |heard| heard < 0.01);
        assert!(heard < 0.01, "A private, B open: B heard {heard}");

        b.engine.set_channel(three, secret("alpha"));
        let heard = settle(&b.speaker, |heard| heard > 0.1);
        assert!(heard > 0.1, "both private: B heard {heard}");
        assert!(b.engine.snapshot().private);

        a.engine.set_channel(three, None);
        b.engine.set_channel(three, None);
        let open = |node: &Node| !node.engine.snapshot().private;
        assert!(eventually(|| open(&a) && open(&b)), "still private");
        let heard = settle(&b.speaker, |heard| heard > 0.1);
        assert!(heard > 0.1, "open again: B heard {heard}");
    }

    #[test]
    fn a_peer_added_while_running_finds_us_both_ways() {
        let network = MemoryNetwork::new();
        let a = node(&network, "A", Vec::new());
        let b = node(&network, "B", Vec::new());
        let joined = |id: PeerId| move |e: &EngineEvent| matches!(e, EngineEvent::PeerJoined(peer) if peer.id == id);

        assert!(a.engine.add_peer(b.addr));
        assert!(!a.engine.add_peer(b.addr), "added twice");
        wait_for(&b.events, joined(a.engine.id()));
        wait_for(&a.events, joined(b.engine.id()));
    }

    #[test]
    fn a_peer_added_by_address_can_be_removed_once() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        let a = node(&network, "A", vec![b.addr]);

        assert!(!a.engine.remove_peer(a.addr), "never added");
        assert!(a.engine.remove_peer(b.addr));
        assert!(!a.engine.remove_peer(b.addr), "removed twice");
        assert!(a.engine.add_peer(b.addr), "can be added again");
    }

    #[test]
    fn events_and_the_snapshot_follow_a_conversation() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        let a = node(&network, "A", vec![b.addr]);
        let a_id = a.engine.id();

        let started = |e: &EngineEvent| matches!(e, EngineEvent::DeviceStarted { .. });
        wait_for(&b.events, started);
        wait_for(&b.events, started);
        let EngineEvent::PeerJoined(joined) =
            wait_for(&b.events, |e| matches!(e, EngineEvent::PeerJoined(_)))
        else {
            unreachable!("waited for a join");
        };
        assert_eq!(joined.id, a_id);
        assert_eq!(joined.name, "A");
        assert!(!joined.talking);

        a.engine.set_transmitting(true);
        assert_eq!(
            wait_for(&b.events, |e| matches!(e, EngineEvent::TalkStarted(_))),
            EngineEvent::TalkStarted(a_id)
        );
        let heard = eventually(|| {
            let heard = b.engine.snapshot();
            heard.peers.len() == 1
                && heard.peers[0].talking
                && heard.buffer_ms > 0
                && heard.speaker.rms > 0.1
                && heard.stats.packets_received > 0
        });
        assert!(heard, "B's snapshot: {:?}", b.engine.snapshot());
        let talking = eventually(|| {
            let talker = a.engine.snapshot();
            talker.transmitting && talker.mic.rms > 0.1 && talker.stats.packets_sent > 0
        });
        assert!(talking, "A's snapshot: {:?}", a.engine.snapshot());

        a.engine.set_transmitting(false);
        assert_eq!(
            wait_for(&b.events, |e| matches!(e, EngineEvent::TalkStopped(_))),
            EngineEvent::TalkStopped(a_id)
        );

        b.engine.set_volume(0.5);
        b.engine.set_muted(true);
        let settings = b.engine.snapshot();
        assert!((settings.volume - 0.5).abs() < f32::EPSILON);
        assert!(settings.muted);
        assert_eq!(settings.channel.get(), 3);

        drop(a);
        assert_eq!(
            wait_for(&b.events, |e| matches!(e, EngineEvent::PeerLeft(_))),
            EngineEvent::PeerLeft(a_id)
        );
        assert!(b.engine.snapshot().peers.is_empty());
    }

    #[test]
    fn twenty_starts_and_stops_leave_no_thread_behind() {
        let network = MemoryNetwork::new();
        let b = node(&network, "B", Vec::new());
        for round in 0..20 {
            let a = node(&network, "A", vec![b.addr]);
            let a_id = a.engine.id();
            assert!(matches!(
                wait_for(&b.events, |e| matches!(e, EngineEvent::PeerJoined(_))),
                EngineEvent::PeerJoined(peer) if peer.id == a_id
            ));
            a.engine.set_transmitting(true);
            after(50);
            let stopping = Instant::now();
            drop(a);
            let took = stopping.elapsed();
            assert!(
                took < Duration::from_secs(1),
                "round {round}: stopping took {took:?}"
            );
            assert_eq!(
                wait_for(&b.events, |e| matches!(e, EngineEvent::PeerLeft(_))),
                EngineEvent::PeerLeft(a_id)
            );
            let back = b
                .events
                .recv_timeout(Duration::from_millis(100))
                .ok()
                .filter(|e| matches!(e, EngineEvent::PeerJoined(peer) if peer.id == a_id));
            assert_eq!(back, None, "round {round}: A came back after leaving");
        }
        assert!(b.engine.snapshot().peers.is_empty());
    }

    #[test]
    fn a_taken_port_is_a_clear_error() {
        let taken = UdpTransport::bind(0).unwrap();
        let port = taken.local_addr().port();
        let Err(error) = Engine::start(EngineConfig {
            port,
            ..EngineConfig::default()
        }) else {
            unreachable!("the port is taken");
        };
        assert!(matches!(error, EngineError::Bind { .. }));
        assert!(
            error
                .to_string()
                .starts_with(&format!("couldn't open UDP port {port}"))
        );
    }

    #[test]
    fn ids_differ_between_engines() {
        let network = MemoryNetwork::new();
        let a = node(&network, "A", Vec::new());
        let b = node(&network, "B", Vec::new());
        assert_ne!(a.engine.id(), b.engine.id());
        assert_ne!(a.engine.port(), b.engine.port());
    }

    #[test]
    fn a_finished_press_reaches_whoever_asked_for_it() {
        let network = MemoryNetwork::new();
        let (sender, presses) = crossbeam_channel::bounded(4);
        let b = started(
            &network,
            440.0,
            EngineConfig {
                display_name: "B".into(),
                channel: ChannelId::try_from(3).unwrap(),
                transmissions: Some(sender),
                ..EngineConfig::default()
            },
        );
        let a = node(&network, "A", vec![b.addr]);
        a.engine.set_transmitting(true);
        after(1_000);
        a.engine.set_transmitting(false);
        let press = presses.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(press.sender, a.engine.id());
        let seconds = press.audio.len() as f32 / RATE as f32;
        assert!((0.6..1.5).contains(&seconds), "{seconds} s");
        assert_eq!(b.engine.snapshot().stats.dropped_presses, 0);
    }
}
