//! The receiving side: one jitter buffer and Opus decoder per sender, mixed
//! into 20 ms frames on a thread paced by the speaker.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use crossbeam_channel::{Receiver, Sender};

use takkie_core::dsp::{Level, Tone, apply_gain, mix_into, soft_limit};
use takkie_core::jitter::{Config, Insert, JitterBuffer, Playout};
use takkie_core::voice::Leveller;
use takkie_core::{PeerId, Seq};

use super::codec::{CodecError, VoiceDecoder};
use super::config::PREFERRED_RATE;
use super::earshot::{Earshot, Heard, MicTap, Nearby};
use super::io::AudioSink;
use super::resample::{FRAME, ResampleError, Resampler};
use super::tx::LevelMeter;
use crate::threads::{STOP_WITHIN, join_within};

/// An audio packet from the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RxPacket {
    /// Who sent it.
    pub sender: PeerId,
    /// Its sequence number.
    pub seq: Seq,
    /// The Opus packet.
    pub payload: Vec<u8>,
    /// Last packet of a push-to-talk press.
    pub end: bool,
}

/// One push-to-talk press someone finished, as the mixer decoded it.
#[derive(Clone, Debug, PartialEq)]
pub struct Transmission {
    /// Who spoke.
    pub sender: PeerId,
    /// When its first frame played.
    pub started: Instant,
    /// When its last frame played.
    pub ended: Instant,
    /// The voice, mono at 48 kHz, before any levelling or volume.
    pub audio: Vec<f32>,
}

/// A press longer than this is handed on in 30-second parts.
const MAX_PRESS: usize = PREFERRED_RATE as usize * 30;

/// A press whose end packet never came is over after this much silence.
const PRESS_GAP: Duration = Duration::from_millis(600);

/// What the mix thread is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixInput {
    /// Audio to play.
    Packet(RxPacket),
    /// This sender left, so their decoder and buffer can go.
    Left(PeerId),
}

struct Talker {
    jitter: JitterBuffer<Vec<u8>>,
    decoder: VoiceDecoder,
    leveller: Leveller,
    heard: Heard,
    nearby: Nearby,
    concealed: u32,
    talking: bool,
    end: Option<Seq>,
    over: bool,
    burst: usize,
    press: Vec<f32>,
    press_started: Option<Instant>,
    last_played: Option<Instant>,
}

/// The jitter buffer timing for a speaker that takes `burst` frames in one
/// go: that many packets leave at once, so that many more have to be waiting.
fn timing(burst: usize) -> Config {
    let extra = Duration::from_millis(20) * u32::try_from(burst.saturating_sub(1)).unwrap_or(0);
    let usual = Config::default();
    Config {
        target: usual.target + extra,
        max: usual.max + extra,
        ..usual
    }
}

/// More than this and the delay is worse than the gaps it avoids.
const MAX_BURST: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cue {
    Start,
    End,
    Test,
}

impl Cue {
    fn tone(self) -> Tone {
        match self {
            Self::Start => Tone::new(1_500.0, 60, PREFERRED_RATE),
            Self::End => Tone::new(1_000.0, 120, PREFERRED_RATE),
            Self::Test => Tone::new(660.0, 400, PREFERRED_RATE),
        }
    }
}

const BEEP_LEVEL: f32 = 0.2;

/// After 100 ms of guessing, silence sounds better than a drone.
const MAX_CONCEALED: u32 = 5;

/// How lost frames were covered, for stats.
#[derive(Debug, Default)]
pub struct MixCounters {
    /// Rebuilt from the next packet's FEC data.
    pub recovered: AtomicU64,
    /// Guessed with packet loss concealment.
    pub concealed: AtomicU64,
    /// Played as silence.
    pub silenced: AtomicU64,
    /// Audio waiting to be heard: jitter buffer plus speaker queue, in ms.
    pub buffer_ms: AtomicU32,
    /// The most audio the speaker has asked for in one go, in ms.
    pub block_ms: AtomicU32,
    /// Finished presses that didn't fit the queue they were meant for.
    pub dropped_presses: AtomicU64,
}

/// Playback settings the UI changes while audio runs.
#[derive(Debug)]
pub struct MixControls {
    volume: AtomicU32,
    muted: AtomicBool,
    half_duplex: AtomicBool,
    beeps: AtomicBool,
    test_sound: AtomicBool,
    even_voices: AtomicBool,
    mute_nearby: AtomicBool,
    muted_peers: ArcSwap<Vec<PeerId>>,
}

impl Default for MixControls {
    fn default() -> Self {
        Self {
            volume: AtomicU32::new(1.0_f32.to_bits()),
            muted: AtomicBool::new(false),
            half_duplex: AtomicBool::new(true),
            beeps: AtomicBool::new(false),
            test_sound: AtomicBool::new(false),
            even_voices: AtomicBool::new(false),
            mute_nearby: AtomicBool::new(true),
            muted_peers: ArcSwap::default(),
        }
    }
}

impl MixControls {
    /// Sets the playback gain, kept within 0 to 2.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_nan() {
            1.0
        } else {
            volume.clamp(0.0, 2.0)
        };
        self.volume.store(volume.to_bits(), Relaxed);
    }

    /// The playback gain.
    #[must_use]
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Relaxed))
    }

    /// Silences playback; decoding carries on.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
    }

    /// Whether playback is silenced.
    #[must_use]
    pub fn is_muted(&self) -> bool {
        self.muted.load(Relaxed)
    }

    /// Whether playback goes quiet while we transmit. On by default, like a
    /// walkie-talkie, and it stops the speaker echoing into the mic.
    pub fn set_half_duplex(&self, on: bool) {
        self.half_duplex.store(on, Relaxed);
    }

    /// Whether half-duplex is on.
    #[must_use]
    pub fn is_half_duplex(&self) -> bool {
        self.half_duplex.load(Relaxed)
    }

    /// Turns the beeps on or off: one when someone finishes talking, one
    /// when we start. They are made here, not sent.
    pub fn set_beeps(&self, on: bool) {
        self.beeps.store(on, Relaxed);
    }

    /// Whether the beeps are on.
    #[must_use]
    pub fn beeps(&self) -> bool {
        self.beeps.load(Relaxed)
    }

    /// Plays a short tone on our speaker only, at the playback volume. It
    /// plays even when muted, since it was asked for.
    pub fn play_test_sound(&self) {
        self.test_sound.store(true, Relaxed);
    }

    fn take_test_sound(&self) -> bool {
        self.test_sound.swap(false, Relaxed)
    }

    /// Brings every talker to the same level before mixing, or plays them
    /// as they were sent. Senders that level their own voice are untouched.
    pub fn set_even_voices(&self, on: bool) {
        self.even_voices.store(on, Relaxed);
    }

    /// Whether talkers are brought to the same level.
    #[must_use]
    pub fn even_voices(&self) -> bool {
        self.even_voices.load(Relaxed)
    }

    /// Stops playing a talker whose voice reaches our microphone through
    /// the air, or plays everyone regardless.
    pub fn set_mute_nearby(&self, on: bool) {
        self.mute_nearby.store(on, Relaxed);
    }

    /// Whether talkers in the same room are left unplayed.
    #[must_use]
    pub fn mute_nearby(&self) -> bool {
        self.mute_nearby.load(Relaxed)
    }

    /// Leaves one sender out of the mix, or puts them back.
    pub fn set_peer_muted(&self, peer: PeerId, muted: bool) {
        self.muted_peers.rcu(|peers| {
            let mut peers: Vec<PeerId> = peers.iter().copied().filter(|id| *id != peer).collect();
            if muted {
                peers.push(peer);
            }
            peers
        });
    }

    /// Whether this sender is left out of the mix.
    #[must_use]
    pub fn is_peer_muted(&self, peer: PeerId) -> bool {
        self.muted_peers.load().contains(&peer)
    }
}

/// State that outlives one mixer, so a speaker restart keeps it.
#[derive(Clone, Debug, Default)]
pub struct MixShared {
    /// The tx thread's push-to-talk flag.
    pub transmitting: Arc<AtomicBool>,
    /// Volume, mute and half-duplex.
    pub controls: Arc<MixControls>,
    /// Lost-frame counts.
    pub counters: Arc<MixCounters>,
    /// Senders whose voice is playing, published by the mix thread.
    pub talking: Arc<ArcSwap<Vec<PeerId>>>,
    /// What goes to the speaker, after volume and mute.
    pub level: Arc<LevelMeter>,
    /// What the microphone heard, from the tx thread.
    pub tap: Arc<MicTap>,
    /// Talkers in the same room, published by the mix thread.
    pub nearby: Arc<ArcSwap<Vec<PeerId>>>,
    /// Where finished presses go. `None` keeps none of them.
    pub transmissions: Option<Sender<Transmission>>,
}

/// Every sender's buffer and decoder, mixed one frame at a time.
pub struct Mixer {
    talkers: HashMap<PeerId, Talker>,
    frame: Vec<f32>,
    counters: Arc<MixCounters>,
    controls: Arc<MixControls>,
    transmitting: Arc<AtomicBool>,
    level: Arc<LevelMeter>,
    beep: Option<(Tone, Cue)>,
    was_transmitting: bool,
    sounded: bool,
    burst: usize,
    tap: Arc<MicTap>,
    earshot: Earshot,
    nearby: Arc<ArcSwap<Vec<PeerId>>>,
    ticks: u32,
    transmissions: Option<Sender<Transmission>>,
}

/// Ticks between two looks at who is in the room: one a second.
const NEARBY_EVERY: u32 = 50;

impl Mixer {
    /// A mixer with no senders yet, never transmitting.
    #[must_use]
    pub fn new() -> Self {
        Self::with_shared(MixShared::default())
    }

    /// A mixer that follows the same push-to-talk flag as the tx thread.
    #[must_use]
    pub fn with_transmitting(transmitting: Arc<AtomicBool>) -> Self {
        Self::with_shared(MixShared {
            transmitting,
            ..MixShared::default()
        })
    }

    /// A mixer using state that outlives it.
    #[must_use]
    pub fn with_shared(shared: MixShared) -> Self {
        Self {
            talkers: HashMap::new(),
            frame: vec![0.0; FRAME],
            counters: shared.counters,
            controls: shared.controls,
            transmitting: shared.transmitting,
            level: shared.level,
            beep: None,
            was_transmitting: false,
            sounded: false,
            burst: 1,
            tap: shared.tap,
            earshot: Earshot::default(),
            nearby: shared.nearby,
            ticks: 0,
            transmissions: shared.transmissions,
        }
    }

    /// Volume and mute, shared with the UI.
    #[must_use]
    pub fn controls(&self) -> Arc<MixControls> {
        Arc::clone(&self.controls)
    }

    /// Senders whose voice is playing, in id order.
    #[must_use]
    pub fn talking(&self) -> Vec<PeerId> {
        let mut talking: Vec<PeerId> = self
            .talkers
            .iter()
            .filter(|(_, talker)| talker.talking)
            .map(|(id, _)| *id)
            .collect();
        talking.sort();
        talking
    }

    /// Lost-frame counts, shared with other threads.
    #[must_use]
    pub fn counters(&self) -> Arc<MixCounters> {
        Arc::clone(&self.counters)
    }

    /// Queues a packet that arrived at `now`, adding its sender on their
    /// first packet.
    ///
    /// # Errors
    /// [`CodecError`] if a new sender's decoder can't be created.
    pub fn receive(&mut self, packet: RxPacket, now: Instant) -> Result<(), CodecError> {
        let burst = self.burst;
        let talker = match self.talkers.entry(packet.sender) {
            std::collections::hash_map::Entry::Occupied(entry) => {
                let talker = entry.into_mut();
                // Between transmissions, so nothing waiting is thrown away.
                if talker.burst != burst && talker.jitter.is_empty() && !talker.talking {
                    talker.jitter = JitterBuffer::with_config(timing(burst));
                    talker.burst = burst;
                }
                talker
            }
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(Talker {
                jitter: JitterBuffer::with_config(timing(burst)),
                decoder: VoiceDecoder::new()?,
                leveller: Leveller::new(PREFERRED_RATE),
                heard: Heard::default(),
                nearby: Nearby::default(),
                concealed: 0,
                talking: false,
                end: None,
                over: false,
                burst,
                press: Vec::new(),
                press_started: None,
                last_played: None,
            }),
        };
        if packet.end {
            match talker.jitter.insert_end(packet.seq, packet.payload, now) {
                Insert::Stored | Insert::Restarted => talker.end = Some(packet.seq),
                // Too late to play, but it still says the transmission is over.
                Insert::Late => talker.over = true,
                Insert::Duplicate => {}
            }
        } else {
            talker.jitter.insert(packet.seq, packet.payload, now);
        }
        Ok(())
    }

    /// Forgets a sender who left, handing on what they had said.
    pub fn remove(&mut self, sender: PeerId) {
        if let Some(mut talker) = self.talkers.remove(&sender) {
            let keep = self.transmissions.as_ref();
            let press = (&mut talker.press, &mut talker.press_started);
            finish(sender, press, Instant::now(), keep, &self.counters);
        }
    }

    /// How many senders have a decoder.
    #[must_use]
    pub fn senders(&self) -> usize {
        self.talkers.len()
    }

    /// Most packets waiting for any one sender.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.talkers
            .values()
            .map(|t| t.jitter.len())
            .max()
            .unwrap_or(0)
    }

    /// Says how many frames the speaker takes in one go, so each sender's
    /// buffer keeps that many more waiting.
    pub fn set_burst(&mut self, frames: usize) {
        self.burst = frames.clamp(1, MAX_BURST);
    }

    /// Whether any frame since the last call had something to hear in it.
    pub fn take_sounded(&mut self) -> bool {
        std::mem::take(&mut self.sounded)
    }

    // Once a second: who among the talkers can our microphone hear through
    // the air? Publishes the list when it changes.
    fn look_around(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if !self.ticks.is_multiple_of(NEARBY_EVERY) {
            return;
        }
        let mut here = Vec::new();
        for (id, talker) in &mut self.talkers {
            let lead = self.earshot.compare(&talker.heard, &self.tap);
            if talker.nearby.judge(lead) {
                here.push(*id);
            }
        }
        here.sort();
        if **self.nearby.load() != here {
            tracing::info!(count = here.len(), "talkers in the same room changed");
            self.nearby.store(Arc::new(here));
        }
    }

    /// Mixes the next 20 ms from every sender into `out`, covering lost
    /// frames with FEC when the next packet is here and concealment if not,
    /// then applies volume, mute, half-duplex, the beeps and the limiter.
    pub fn tick(&mut self, now: Instant, out: &mut [f32]) {
        out.fill(0.0);
        let frame = &mut self.frame;
        let counters = &self.counters;
        let muted_peers = self.controls.muted_peers.load();
        let even_voices = self.controls.even_voices();
        let mute_nearby = self.controls.mute_nearby();
        let keep = self.transmissions.as_ref();
        let mut ended = false;
        for (
            id,
            Talker {
                jitter,
                decoder,
                leveller,
                heard,
                nearby,
                concealed,
                talking,
                end,
                over,
                press,
                press_started,
                last_played,
                ..
            },
        ) in &mut self.talkers
        {
            let audible = !muted_peers.contains(id) && !(mute_nearby && nearby.here());
            if std::mem::take(over) {
                ended |= audible;
                finish(*id, (press, press_started), now, keep, counters);
            }
            let (seq, played) = match jitter.pop_next(now) {
                Playout::NotReady => {
                    *talking = false;
                    // The buffer started over with the end packet unplayed.
                    if jitter.is_empty() && end.take().is_some() {
                        ended |= audible;
                        finish(*id, (press, press_started), now, keep, counters);
                    } else if last_played
                        .is_some_and(|at| now.saturating_duration_since(at) >= PRESS_GAP)
                    {
                        finish(*id, (press, press_started), now, keep, counters);
                    }
                    continue;
                }
                Playout::Packet { seq, payload } => {
                    let decoded = matches!(decoder.decode(&payload, frame), Ok(FRAME));
                    if decoded {
                        *concealed = 0;
                        *talking = true;
                    }
                    (seq, decoded || conceal(decoder, concealed, frame, counters))
                }
                Playout::Fec { seq, next } => {
                    let rebuilt = matches!(decoder.decode_fec(next, frame), Ok(FRAME));
                    if rebuilt {
                        counters.recovered.fetch_add(1, Relaxed);
                        *concealed = 0;
                        *talking = true;
                    }
                    (seq, rebuilt || conceal(decoder, concealed, frame, counters))
                }
                Playout::Plc { seq } => (seq, conceal(decoder, concealed, frame, counters)),
            };
            if played {
                heard.push(frame, now);
                *last_played = Some(now);
                if keep.is_some() {
                    if press.is_empty() {
                        *press_started = Some(now);
                    }
                    press.extend_from_slice(frame);
                    if press.len() >= MAX_PRESS {
                        finish(*id, (press, press_started), now, keep, counters);
                    }
                }
            }
            if !played {
                *talking = false;
            } else if audible {
                if even_voices {
                    leveller.process(frame);
                }
                mix_into(out, frame);
            }
            if *end == Some(seq) {
                *end = None;
                ended |= audible;
                finish(*id, (press, press_started), now, keep, counters);
            }
        }
        let volume = self.controls.volume();
        let muted = self.controls.is_muted();
        let transmitting = self.transmitting.load(Relaxed);
        let talking_over = self.controls.is_half_duplex() && transmitting;
        apply_gain(out, volume);
        if muted || talking_over {
            out.fill(0.0);
        }
        let over = self.beep.as_mut().is_some_and(|(tone, cue)| {
            let heard = *cue == Cue::Test || (!muted && (*cue == Cue::Start || !talking_over));
            tone.mix_into(out, if heard { BEEP_LEVEL * volume } else { 0.0 });
            tone.is_done()
        });
        if over {
            self.beep = None;
        }
        soft_limit(out);
        self.look_around();

        // Armed after mixing, so a beep starts on the frame after its cause.
        if self.controls.beeps() {
            if ended {
                self.beep = Some((Cue::End.tone(), Cue::End));
            }
            if transmitting && !self.was_transmitting {
                self.beep = Some((Cue::Start.tone(), Cue::Start));
            }
        }
        if self.controls.take_test_sound() {
            self.beep = Some((Cue::Test.tone(), Cue::Test));
        }
        self.was_transmitting = transmitting;
        let level = Level::of(out);
        self.sounded |= level.peak > 0.0;
        self.level.set(level);
    }
}

// Never waits: a full queue loses the press and counts it.
fn finish(
    sender: PeerId,
    (press, started): (&mut Vec<f32>, &mut Option<Instant>),
    now: Instant,
    keep: Option<&Sender<Transmission>>,
    counters: &MixCounters,
) {
    let Some(keep) = keep else { return };
    if press.is_empty() {
        return;
    }
    let transmission = Transmission {
        sender,
        started: started.take().unwrap_or(now),
        ended: now,
        audio: std::mem::take(press),
    };
    if keep.try_send(transmission).is_err() {
        counters.dropped_presses.fetch_add(1, Relaxed);
    }
}

fn conceal(
    decoder: &mut VoiceDecoder,
    concealed: &mut u32,
    frame: &mut [f32],
    counters: &MixCounters,
) -> bool {
    if *concealed < MAX_CONCEALED && matches!(decoder.conceal(frame), Ok(FRAME)) {
        *concealed += 1;
        counters.concealed.fetch_add(1, Relaxed);
        true
    } else {
        counters.silenced.fetch_add(1, Relaxed);
        false
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

// Where a paused speaker costs nothing to wake. Desktop Bluetooth headsets
// go to sleep when paused and then swallow the first syllable.
const PAUSE_WHEN_IDLE: bool = cfg!(target_os = "android");

/// How full the speaker queue is kept. Enough to ride out scheduling
/// hiccups without adding much delay.
const TARGET_MS: usize = 40;

/// Tops the speaker queue up from the mixer, so the speaker's own clock
/// decides how fast frames are made and delay can't build up.
pub struct Pacer {
    resampler: Resampler,
    frame: Vec<f32>,
    device: Vec<f32>,
    target: usize,
    frame_samples: usize,
}

impl Pacer {
    /// A pacer for a speaker at `device_rate`.
    ///
    /// # Errors
    /// [`ResampleError`] if the rate can't be converted.
    pub fn new(device_rate: u32) -> Result<Self, ResampleError> {
        let resampler = Resampler::playback(device_rate)?;
        let device = vec![0.0; resampler.output_max()];
        Ok(Self {
            resampler,
            frame: vec![0.0; FRAME],
            device,
            target: device_rate as usize * TARGET_MS / 1_000,
            frame_samples: (device_rate as usize / 50).max(1),
        })
    }

    /// How much to keep queued: the usual target, or one whole request
    /// from the device plus a frame to spare, whichever is more.
    fn wanted(&self, sink: &dyn AudioSink) -> usize {
        self.target.max(sink.largest_request() + self.frame_samples)
    }

    /// How many frames the device takes in one go.
    fn burst(&self, sink: &dyn AudioSink) -> usize {
        sink.largest_request().div_ceil(self.frame_samples).max(1)
    }

    /// Mixes frames into `sink` until it holds the target, and returns how
    /// many it made.
    ///
    /// # Errors
    /// [`ResampleError`] if resampling fails.
    pub fn fill(
        &mut self,
        mixer: &mut Mixer,
        sink: &mut dyn AudioSink,
        now: Instant,
    ) -> Result<usize, ResampleError> {
        let mut made = 0;
        let wanted = self.wanted(sink);
        while sink.queued() < wanted {
            mixer.tick(now, &mut self.frame);
            let written = self.resampler.process(&self.frame, &mut self.device)?;
            made += 1;
            if sink.write(&self.device[..written]) < written {
                break;
            }
        }
        Ok(made)
    }

    /// Mixes one frame without playing it, and says whether there is
    /// anything to hear in it.
    fn rehearse(&mut self, mixer: &mut Mixer, at: Instant) -> bool {
        mixer.tick(at, &mut self.frame);
        mixer.take_sounded()
    }

    /// Plays the frame [`rehearse`](Self::rehearse) just mixed.
    fn play_rehearsed(&mut self, sink: &mut dyn AudioSink) -> Result<(), ResampleError> {
        let written = self.resampler.process(&self.frame, &mut self.device)?;
        sink.write(&self.device[..written]);
        Ok(())
    }
}

/// How long the speaker keeps running after the last sound.
const IDLE_AFTER: Duration = Duration::from_secs(2);
/// A running speaker that takes nothing for this long has died quietly.
const STALLED_AFTER: Duration = Duration::from_secs(3);
const FRAME_TIME: Duration = Duration::from_millis(20);

/// Runs the speaker only while there is something to hear.
///
/// Feeding silence to a device keeps it awake for nothing, and some phones
/// stop a stream that has played only zeros for a minute, without an error.
/// While the speaker is paused the mixer is paced by the clock, so "who is
/// talking" and the jitter buffers keep moving.
pub struct Playback {
    pacer: Pacer,
    pause_when_idle: bool,
    playing: bool,
    last_sound: Instant,
    next_tick: Instant,
    queued: usize,
    moved: Instant,
    given_up: bool,
}

impl Playback {
    /// Playback for a speaker at `device_rate`, running from `now`.
    ///
    /// # Errors
    /// [`ResampleError`] if the rate can't be converted.
    pub fn new(
        device_rate: u32,
        pause_when_idle: bool,
        now: Instant,
    ) -> Result<Self, ResampleError> {
        Ok(Self {
            pacer: Pacer::new(device_rate)?,
            pause_when_idle,
            playing: true,
            last_sound: now,
            next_tick: now,
            queued: 0,
            moved: now,
            given_up: false,
        })
    }

    /// Whether the speaker is running.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Moves audio along. Call it every few milliseconds.
    ///
    /// # Errors
    /// [`ResampleError`] if resampling fails.
    pub fn step(
        &mut self,
        mixer: &mut Mixer,
        sink: &mut dyn AudioSink,
        now: Instant,
    ) -> Result<(), ResampleError> {
        mixer.set_burst(self.pacer.burst(sink));
        if self.playing {
            self.pacer.fill(mixer, sink, now)?;
            if mixer.take_sounded() {
                self.last_sound = now;
            } else if self.pause_when_idle
                && now.saturating_duration_since(self.last_sound) >= IDLE_AFTER
            {
                sink.set_playing(false);
                self.playing = false;
                self.next_tick = now;
            }
            self.watch(sink, now);
        } else {
            self.keep_time(mixer, sink, now)?;
        }
        Ok(())
    }

    fn keep_time(
        &mut self,
        mixer: &mut Mixer,
        sink: &mut dyn AudioSink,
        now: Instant,
    ) -> Result<(), ResampleError> {
        // After a long stall, don't replay the time that was missed.
        if now.saturating_duration_since(self.next_tick) > FRAME_TIME * 10 {
            self.next_tick = now;
        }
        while self.next_tick <= now {
            let at = self.next_tick;
            self.next_tick += FRAME_TIME;
            if self.pacer.rehearse(mixer, at) {
                sink.set_playing(true);
                self.playing = true;
                self.last_sound = now;
                self.moved = now;
                return self.pacer.play_rehearsed(sink);
            }
        }
        Ok(())
    }

    fn watch(&mut self, sink: &mut dyn AudioSink, now: Instant) {
        let queued = sink.queued();
        if queued != self.queued || queued < self.pacer.wanted(sink) {
            self.queued = queued;
            self.moved = now;
        } else if !self.given_up && now.saturating_duration_since(self.moved) >= STALLED_AFTER {
            tracing::warn!("the speaker stopped taking audio; reopening it");
            sink.give_up();
            self.given_up = true;
        }
    }
}

/// The running mix thread. Dropping it stops the thread.
pub struct MixThread {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    counters: Arc<MixCounters>,
    controls: Arc<MixControls>,
}

impl MixThread {
    /// Starts mixing `packets` into `sink`, with `shared` state that
    /// outlives the thread.
    ///
    /// # Errors
    /// [`MixError`] for an unusable speaker rate, or if the thread can't start.
    pub fn spawn(
        packets: Receiver<MixInput>,
        mut sink: Box<dyn AudioSink>,
        shared: MixShared,
    ) -> Result<Self, MixError> {
        let mut playback = Playback::new(sink.sample_rate(), PAUSE_WHEN_IDLE, Instant::now())?;
        let rate = sink.sample_rate().max(1) as usize;
        let talking = Arc::clone(&shared.talking);
        let mut mixer = Mixer::with_shared(shared);
        let counters = mixer.counters();
        let counting = Arc::clone(&counters);
        let controls = mixer.controls();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("takkie-mix".into())
            .spawn(move || {
                while !stopping.load(Relaxed) {
                    for input in packets.try_iter() {
                        match input {
                            MixInput::Packet(packet) => {
                                if let Err(error) = mixer.receive(packet, Instant::now()) {
                                    tracing::warn!("dropped a packet: {error}");
                                }
                            }
                            MixInput::Left(sender) => mixer.remove(sender),
                        }
                    }
                    if let Err(error) = playback.step(&mut mixer, sink.as_mut(), Instant::now()) {
                        tracing::error!("mix stopped: {error}");
                        return;
                    }
                    let waiting = mixer.buffered() * 20 + sink.queued() * 1_000 / rate;
                    counting
                        .buffer_ms
                        .store(u32::try_from(waiting).unwrap_or(u32::MAX), Relaxed);
                    let block = sink.largest_request() * 1_000 / rate;
                    counting
                        .block_ms
                        .store(u32::try_from(block).unwrap_or(u32::MAX), Relaxed);
                    let now_talking = mixer.talking();
                    if **talking.load() != now_talking {
                        talking.store(Arc::new(now_talking));
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            })?;
        Ok(Self {
            stop,
            handle: Some(handle),
            counters,
            controls,
        })
    }

    /// Lost-frame counts.
    #[must_use]
    pub fn counters(&self) -> Arc<MixCounters> {
        Arc::clone(&self.counters)
    }

    /// Volume and mute.
    #[must_use]
    pub fn controls(&self) -> Arc<MixControls> {
        Arc::clone(&self.controls)
    }
}

impl Drop for MixThread {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(handle) = self.handle.take() {
            join_within(handle, STOP_WITHIN);
        }
    }
}

/// Why the mix thread couldn't start.
#[derive(Debug, thiserror::Error)]
pub enum MixError {
    /// The speaker rate can't be converted.
    #[error(transparent)]
    Resample(#[from] ResampleError),
    /// The OS wouldn't start the thread.
    #[error("couldn't start the mix thread: {0}")]
    Thread(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;
    use std::time::Duration;

    use super::*;
    use crate::audio::codec::VoiceEncoder;
    use crate::audio::fake::FakeSink;

    fn packets(frequency: f32, count: usize) -> Vec<Vec<u8>> {
        let mut encoder = VoiceEncoder::new().unwrap();
        (0..count)
            .map(|f| {
                let frame: Vec<f32> = (0..FRAME)
                    .map(|i| 0.3 * (TAU * frequency * (f * FRAME + i) as f32 / 48_000.0).sin())
                    .collect();
                encoder.encode(&frame).unwrap().to_vec()
            })
            .collect()
    }

    fn decoded(packets: &[Vec<u8>]) -> Vec<f32> {
        let mut decoder = VoiceDecoder::new().unwrap();
        let mut out = vec![0.0; FRAME];
        packets
            .iter()
            .flat_map(|packet| {
                decoder.decode(packet, &mut out).unwrap();
                out.clone()
            })
            .collect()
    }

    fn rx(sender: u64, seq: usize, payload: &[u8]) -> RxPacket {
        RxPacket {
            sender: PeerId::new(sender),
            seq: Seq::new(seq as u32),
            payload: payload.to_vec(),
            end: false,
        }
    }

    #[test]
    fn two_senders_mix_to_the_sum_of_each_decoded_alone() {
        let a = packets(440.0, 10);
        let b = packets(1_200.0, 10);
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        for (seq, (pa, pb)) in a.iter().zip(&b).enumerate() {
            mixer.receive(rx(1, seq, pa), t0).unwrap();
            mixer.receive(rx(2, seq, pb), t0).unwrap();
        }
        assert_eq!(mixer.senders(), 2);

        let mut mixed = Vec::new();
        let mut out = vec![0.0; FRAME];
        for _ in 0..10 {
            mixer.tick(t0 + Duration::from_millis(60), &mut out);
            mixed.extend_from_slice(&out);
        }
        let expected: Vec<f32> = decoded(&a)
            .iter()
            .zip(decoded(&b))
            .map(|(x, y)| x + y)
            .collect();
        assert_eq!(mixed.len(), expected.len());
        assert!(
            mixed
                .iter()
                .zip(&expected)
                .all(|(m, e)| (m - e).abs() < 1e-6)
        );
    }

    // Half a second of tone, half a second of near silence, like words.
    fn words(amplitude: f32, seconds: usize) -> Vec<Vec<u8>> {
        let mut encoder = VoiceEncoder::new().unwrap();
        (0..seconds * 50)
            .map(|f| {
                let size = if (f / 25).is_multiple_of(2) {
                    amplitude
                } else {
                    amplitude * 0.01
                };
                let frame: Vec<f32> = (0..FRAME)
                    .map(|i| size * (TAU * 300.0 * (f * FRAME + i) as f32 / 48_000.0).sin())
                    .collect();
                encoder.encode(&frame).unwrap().to_vec()
            })
            .collect()
    }

    // The level of the last word each sender spoke, in dB.
    fn last_word(mixer: &mut Mixer, senders: &[(u64, f32)], seconds: usize) -> f32 {
        let t0 = Instant::now();
        let streams: Vec<(u64, Vec<Vec<u8>>)> = senders
            .iter()
            .map(|(id, amplitude)| (*id, words(*amplitude, seconds)))
            .collect();
        let mut out = vec![0.0; FRAME];
        let mut heard = Vec::new();
        for frame in 0..seconds * 50 {
            let now = t0 + Duration::from_millis(20) * frame as u32;
            for (id, stream) in &streams {
                mixer.receive(rx(*id, frame, &stream[frame]), now).unwrap();
            }
            mixer.tick(now, &mut out);
            heard.extend_from_slice(&out);
        }
        let word = &heard[heard.len() - FRAME * 45..heard.len() - FRAME * 30];
        20.0 * rms(word).log10()
    }

    #[test]
    fn a_quiet_sender_and_a_loud_one_play_equally_loud() {
        let evening = || {
            let mixer = Mixer::new();
            mixer.controls().set_even_voices(true);
            mixer
        };
        let quiet = last_word(&mut evening(), &[(1, 0.02)], 12);
        let loud = last_word(&mut evening(), &[(2, 0.5)], 12);
        assert!(
            (quiet - loud).abs() < 3.0,
            "quiet {quiet} dB, loud {loud} dB"
        );
        assert!((quiet + 20.0).abs() < 3.0, "{quiet} dB");
    }

    #[test]
    fn voices_play_as_sent_unless_evening_is_on() {
        let mut mixer = Mixer::new();
        let quiet = last_word(&mut mixer, &[(1, 0.02)], 12);
        assert!((quiet + 37.0).abs() < 2.0, "{quiet} dB");
    }

    #[test]
    fn two_evened_voices_at_full_volume_stay_inside_full_scale() {
        let mut mixer = Mixer::new();
        mixer.controls().set_even_voices(true);
        mixer.controls().set_volume(2.0);
        let t0 = Instant::now();
        let (a, b) = (words(0.02, 12), words(0.5, 12));
        let mut out = vec![0.0; FRAME];
        let mut loudest = 0.0_f32;
        for frame in 0..a.len() {
            let now = t0 + Duration::from_millis(20) * frame as u32;
            mixer.receive(rx(1, frame, &a[frame]), now).unwrap();
            mixer.receive(rx(2, frame, &b[frame]), now).unwrap();
            mixer.tick(now, &mut out);
            loudest = loudest.max(Level::of(&out).peak);
        }
        assert!(loudest <= 1.0, "{loudest}");
        assert!(loudest > 0.3, "{loudest}");
    }

    // Noisy bursts with gaps, a little like syllables.
    fn syllables(seconds: usize) -> Vec<f32> {
        let mut state = 0x1357_9BDF_u32;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let mut out = Vec::new();
        let mut low = 0.0;
        while out.len() < 48_000 * seconds {
            let burst = 4_000 + (next() % 9_000) as usize;
            for i in 0..burst {
                let white = (next() as f32 / u32::MAX as f32 - 0.5) * 2.0;
                low = 0.9 * low + 0.1 * white;
                let shape = (std::f32::consts::PI * i as f32 / burst as f32).sin();
                out.push(0.15 * shape * (low * 3.0 + 0.3 * white));
            }
            out.extend(std::iter::repeat_n(0.0, 1_500 + (next() % 6_000) as usize));
        }
        out.truncate(48_000 * seconds);
        out
    }

    // A talker in the same room: our microphone hears each frame 160 ms
    // before its packet arrives. Returns the peers found in the room and the
    // level played over the last second.
    fn same_room(mute_nearby: bool) -> (Vec<PeerId>, f32) {
        let shared = MixShared::default();
        shared.controls.set_mute_nearby(mute_nearby);
        let (tap, nearby) = (Arc::clone(&shared.tap), Arc::clone(&shared.nearby));
        let mut mixer = Mixer::with_shared(shared);
        let voice = syllables(8);
        let mut encoder = VoiceEncoder::new().unwrap();
        let frames: Vec<&[f32]> = voice
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|frame| frame.as_slice())
            .collect();
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        let mut played = Vec::new();
        for (index, frame) in frames.iter().enumerate() {
            let now = t0 + Duration::from_millis(20) * index as u32;
            let through_air: Vec<f32> = frames.get(index + 8).map_or(vec![0.0; FRAME], |ahead| {
                ahead.iter().map(|s| s * 0.3).collect()
            });
            tap.push(&through_air, now);
            let packet = encoder.encode(frame).unwrap().to_vec();
            mixer.receive(rx(1, index, &packet), now).unwrap();
            mixer.tick(now, &mut out);
            played.extend_from_slice(&out);
        }
        let last_second = &played[played.len() - 48_000..];
        (nearby.load().to_vec(), rms(last_second))
    }

    #[test]
    fn a_talker_in_the_same_room_stops_being_played() {
        let (here, level) = same_room(true);
        assert_eq!(here, [PeerId::new(1)]);
        assert!(level < 1e-4, "still playing at {level}");
    }

    #[test]
    fn with_the_guard_off_a_talker_in_the_room_is_still_played() {
        let (here, level) = same_room(false);
        assert_eq!(here, [PeerId::new(1)]);
        assert!(level > 0.01, "{level}");
    }

    #[test]
    fn a_talker_elsewhere_is_never_taken_for_one_in_the_room() {
        let shared = MixShared::default();
        let (tap, nearby) = (Arc::clone(&shared.tap), Arc::clone(&shared.nearby));
        let mut mixer = Mixer::with_shared(shared);
        let voice = syllables(8);
        let mut encoder = VoiceEncoder::new().unwrap();
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        for (index, frame) in voice.as_chunks::<FRAME>().0.iter().enumerate() {
            let now = t0 + Duration::from_millis(20) * index as u32;
            // Our own speaker playing them, a little after it was mixed.
            let behind = index.saturating_sub(4) * FRAME;
            let speaker: Vec<f32> = voice[behind..behind + FRAME].to_vec();
            tap.push(&speaker, now);
            let packet = encoder.encode(frame).unwrap().to_vec();
            mixer.receive(rx(1, index, &packet), now).unwrap();
            mixer.tick(now, &mut out);
        }
        assert!(nearby.load().is_empty());
    }

    #[test]
    fn nothing_plays_before_the_jitter_delay_or_without_senders() {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        let mut out = vec![9.0; FRAME];
        mixer.tick(t0, &mut out);
        assert!(out.iter().all(|s| *s == 0.0));
        mixer.receive(rx(1, 0, &packets(440.0, 1)[0]), t0).unwrap();
        out.fill(9.0);
        mixer.tick(t0 + Duration::from_millis(10), &mut out);
        assert!(out.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_sender_who_leaves_is_dropped() {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        mixer.receive(rx(7, 0, &packets(440.0, 1)[0]), t0).unwrap();
        mixer.remove(PeerId::new(7));
        assert_eq!(mixer.senders(), 0);
    }

    fn simulate(minutes: u64, sender_drift: f64, speaker_drift: f64) -> (usize, usize, usize) {
        use crate::audio::fake::FakeSink;
        use crate::audio::io::AudioSink as _;

        let rate = 48_000_u32;
        let payload = packets(440.0, 1).remove(0);
        let mut mixer = Mixer::new();
        let mut pacer = Pacer::new(rate).unwrap();
        let mut sink = FakeSink::new(rate, rate as usize / 5);
        let t0 = Instant::now();
        let step = Duration::from_millis(5);
        let sender_period = 0.020 * (1.0 + sender_drift);
        let mut next_packet = 0.0;
        let mut seq = 0_usize;
        let mut owed = 0.0;
        let (mut most_queued, mut most_buffered) = (0, 0);
        for i in 0..minutes * 60 * 200 {
            let now = t0 + step * i as u32;
            let elapsed = (step * i as u32).as_secs_f64();
            while next_packet <= elapsed {
                mixer.receive(rx(1, seq, &payload), now).unwrap();
                seq += 1;
                next_packet += sender_period;
            }
            owed += f64::from(rate) * 0.005 * (1.0 + speaker_drift);
            sink.play(owed as usize);
            owed -= owed.floor();
            pacer.fill(&mut mixer, &mut sink, now).unwrap();
            if i > 200 {
                most_queued = most_queued.max(sink.queued());
                most_buffered = most_buffered.max(mixer.buffered());
            }
        }
        (most_queued, most_buffered, sink.underruns())
    }

    #[test]
    fn delay_stays_bounded_when_the_sender_runs_fast() {
        let (queued, buffered, _) = simulate(5, -0.001, 0.001);
        assert!(
            queued <= 48_000 * 60 / 1_000,
            "speaker queue reached {queued}"
        );
        assert!(buffered <= 10, "jitter buffer reached {buffered} packets");
    }

    #[test]
    fn delay_stays_bounded_when_the_speaker_runs_fast() {
        let (queued, buffered, _) = simulate(5, 0.001, -0.001);
        assert!(
            queued <= 48_000 * 60 / 1_000,
            "speaker queue reached {queued}"
        );
        assert!(buffered <= 10, "jitter buffer reached {buffered} packets");
    }

    #[test]
    fn the_pacer_keeps_the_queue_at_the_target() {
        use crate::audio::fake::FakeSink;
        use crate::audio::io::AudioSink as _;

        let mut mixer = Mixer::new();
        let mut pacer = Pacer::new(44_100).unwrap();
        let mut sink = FakeSink::new(44_100, 44_100 / 5);
        let made = pacer.fill(&mut mixer, &mut sink, Instant::now()).unwrap();
        assert!(made >= 2);
        assert!(sink.queued() >= 44_100 * 40 / 1_000);
        assert_eq!(
            pacer.fill(&mut mixer, &mut sink, Instant::now()).unwrap(),
            0
        );
    }

    fn rms(frame: &[f32]) -> f32 {
        (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt()
    }

    fn live(mixer: &mut Mixer, sent: &[Vec<u8>], keep: impl Fn(usize) -> bool) -> Vec<Vec<f32>> {
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        let mut played = Vec::new();
        for tick in 0..sent.len() + 3 {
            let now = t0 + Duration::from_millis(20 * tick as u64);
            if let Some(payload) = sent.get(tick).filter(|_| keep(tick)) {
                mixer.receive(rx(1, tick, payload), now).unwrap();
            }
            mixer.tick(now, &mut out);
            if tick >= 3 {
                played.push(out.clone());
            }
        }
        played
    }

    #[test]
    fn five_percent_random_loss_leaves_no_frame_missing() {
        let sent = packets(440.0, 200);
        let mut seed = 7_u32;
        let lost: Vec<bool> = (0..sent.len())
            .map(|seq| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seq > 2 && seq < 197 && (seed >> 16).is_multiple_of(20)
            })
            .collect();
        let dropped = lost.iter().filter(|l| **l).count() as u64;
        assert!(dropped >= 5, "only {dropped} packets dropped");

        let mut mixer = Mixer::new();
        let played = live(&mut mixer, &sent, |seq| !lost[seq]);
        let silent = played
            .iter()
            .skip(1)
            .filter(|frame| rms(frame) < 0.01)
            .count();
        assert_eq!(silent, 0, "{silent} frames came out silent");
        let counters = mixer.counters();
        let covered = counters.recovered.load(Relaxed) + counters.concealed.load(Relaxed);
        assert_eq!(covered, dropped);
        assert_eq!(counters.silenced.load(Relaxed), 0);
    }

    #[test]
    fn a_single_gap_is_rebuilt_from_fec() {
        let sent = packets(440.0, 10);
        let mut mixer = Mixer::new();
        live(&mut mixer, &sent, |seq| seq != 5);
        let counters = mixer.counters();
        assert_eq!(counters.recovered.load(Relaxed), 1);
        assert_eq!(counters.concealed.load(Relaxed), 0);
    }

    #[test]
    fn a_long_gap_is_concealed_then_silenced() {
        let sent = packets(440.0, 20);
        let mut mixer = Mixer::new();
        live(&mut mixer, &sent, |seq| !(3..12).contains(&seq));
        let counters = mixer.counters();
        assert_eq!(counters.concealed.load(Relaxed), 5);
        assert_eq!(counters.silenced.load(Relaxed), 3);
        assert_eq!(counters.recovered.load(Relaxed), 1);
    }

    #[test]
    fn a_corrupt_packet_is_concealed() {
        let mut sent = packets(440.0, 3);
        sent[1] = vec![0xFF, 0xFF, 0xFF];
        let mut mixer = Mixer::new();
        let played = live(&mut mixer, &sent, |_| true);
        assert!(rms(&played[1]) > 0.0);
        assert_eq!(mixer.counters().concealed.load(Relaxed), 1);
    }

    fn chorus(mixer: &mut Mixer, senders: u64, frames: usize, end_last: bool) -> Vec<Vec<f32>> {
        let streams: Vec<Vec<Vec<u8>>> = (0..senders)
            .map(|i| packets(300.0 + 170.0 * i as f32, frames))
            .collect();
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        let mut played = Vec::new();
        for tick in 0..frames + 3 {
            let now = t0 + Duration::from_millis(20 * tick as u64);
            for (i, stream) in streams.iter().enumerate() {
                if let Some(payload) = stream.get(tick) {
                    let mut packet = rx(i as u64 + 1, tick, payload);
                    packet.end = end_last && tick + 1 == frames;
                    mixer.receive(packet, now).unwrap();
                }
            }
            mixer.tick(now, &mut out);
            if tick >= 3 {
                played.push(out.clone());
            }
        }
        played
    }

    fn peak(frames: &[Vec<f32>]) -> f32 {
        frames.iter().flatten().fold(0.0, |p, s| p.max(s.abs()))
    }

    #[test]
    fn one_two_and_five_senders_mix_and_stay_within_one() {
        for senders in [1, 2, 5] {
            let mut mixer = Mixer::new();
            let played = chorus(&mut mixer, senders, 20, false);
            assert_eq!(mixer.talking().len(), senders as usize);
            assert!(peak(&played) <= 1.0, "{senders} senders peaked over 1");
            assert!(played.iter().skip(1).all(|frame| rms(frame) > 0.01));
        }
    }

    #[test]
    fn five_loud_senders_are_limited() {
        let mut mixer = Mixer::new();
        let played = chorus(&mut mixer, 5, 20, false);
        let unlimited: f32 = 5.0 * 0.3;
        assert!(unlimited > 1.0);
        assert!(peak(&played) <= 1.0);
    }

    #[test]
    fn volume_scales_the_output() {
        let mut full = Mixer::new();
        let loud = rms(&chorus(&mut full, 1, 10, false)[5]);
        let mut half = Mixer::new();
        half.controls().set_volume(0.5);
        let quiet = rms(&chorus(&mut half, 1, 10, false)[5]);
        assert!((quiet / loud - 0.5).abs() < 0.01, "{quiet} vs {loud}");
    }

    #[test]
    fn volume_is_kept_in_range() {
        let controls = MixControls::default();
        assert_eq!(controls.volume(), 1.0);
        controls.set_volume(5.0);
        assert_eq!(controls.volume(), 2.0);
        controls.set_volume(-1.0);
        assert_eq!(controls.volume(), 0.0);
        controls.set_volume(f32::NAN);
        assert_eq!(controls.volume(), 1.0);
    }

    #[test]
    fn mute_silences_but_keeps_decoding() {
        let mut mixer = Mixer::new();
        mixer.controls().set_muted(true);
        let played = chorus(&mut mixer, 2, 10, false);
        assert!(played.iter().all(|frame| rms(frame) == 0.0));
        assert_eq!(mixer.talking().len(), 2);
        assert_eq!(mixer.counters().silenced.load(Relaxed), 0);
        assert!(mixer.controls().is_muted());
    }

    #[test]
    fn a_muted_peer_is_left_out_of_the_mix_but_still_decoded() {
        let mut both = Mixer::new();
        let two = rms(&chorus(&mut both, 2, 10, false)[5]);
        let mut alone = Mixer::new();
        let one = rms(&chorus(&mut alone, 1, 10, false)[5]);

        let mut mixer = Mixer::new();
        mixer.controls().set_peer_muted(PeerId::new(2), true);
        let played = chorus(&mut mixer, 2, 10, false);
        assert!((rms(&played[5]) - one).abs() < 1e-6);
        assert!((two - one).abs() > 0.01);
        assert_eq!(mixer.talking().len(), 2);
        assert_eq!(mixer.counters().silenced.load(Relaxed), 0);
    }

    #[test]
    fn muting_a_peer_twice_and_unmuting_once_leaves_them_unmuted() {
        let controls = MixControls::default();
        let (kitchen, attic) = (PeerId::new(1), PeerId::new(2));
        controls.set_peer_muted(kitchen, true);
        controls.set_peer_muted(kitchen, true);
        controls.set_peer_muted(attic, true);
        assert!(controls.is_peer_muted(kitchen) && controls.is_peer_muted(attic));
        controls.set_peer_muted(kitchen, false);
        assert!(!controls.is_peer_muted(kitchen));
        assert!(controls.is_peer_muted(attic));
    }

    fn crossings(frame: &[f32]) -> usize {
        frame
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count()
    }

    fn after_a_press(mixer: &mut Mixer) -> Vec<Vec<f32>> {
        let spoken = chorus(mixer, 1, 10, true).len();
        let t0 = Instant::now() + Duration::from_millis(20 * spoken as u64 + 60);
        let mut out = vec![0.0; FRAME];
        (0..10)
            .map(|tick| {
                mixer.tick(t0 + Duration::from_millis(20 * tick), &mut out);
                out.clone()
            })
            .collect()
    }

    #[test]
    fn a_beep_follows_the_end_of_a_transmission() {
        let mut mixer = Mixer::new();
        mixer.controls().set_beeps(true);
        let tail = after_a_press(&mut mixer);
        assert!(
            tail[..6].iter().all(|frame| rms(frame) > 0.05),
            "the beep lasts six frames"
        );
        assert!(
            (38..=42).contains(&crossings(&tail[2])),
            "the beep is 1 kHz"
        );
        assert!(tail[6..].iter().all(|frame| rms(frame) == 0.0));
        assert!(mixer.controls().beeps());
    }

    fn ticks(mixer: &mut Mixer, t0: Instant, range: std::ops::Range<u64>) -> Vec<Vec<f32>> {
        let mut out = vec![0.0; FRAME];
        range
            .map(|tick| {
                mixer.tick(t0 + Duration::from_millis(20 * tick), &mut out);
                out.clone()
            })
            .collect()
    }

    fn beeped(frames: &[Vec<f32>]) -> bool {
        frames
            .iter()
            .any(|frame| rms(frame) > 0.05 && (38..=42).contains(&crossings(frame)))
    }

    #[test]
    fn an_end_packet_that_arrives_too_late_still_beeps() {
        let sent = packets(440.0, 7);
        let mut mixer = Mixer::new();
        mixer.controls().set_beeps(true);
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        for tick in 0..16_u64 {
            let now = t0 + Duration::from_millis(20 * tick);
            if let Some(payload) = sent.get(tick as usize).filter(|_| tick < 6) {
                mixer.receive(rx(1, tick as usize, payload), now).unwrap();
            }
            mixer.tick(now, &mut out);
        }
        assert!(mixer.talking().is_empty());

        let mut last = rx(1, 6, &sent[6]);
        last.end = true;
        mixer
            .receive(last, t0 + Duration::from_millis(320))
            .unwrap();
        assert!(beeped(&ticks(&mut mixer, t0, 16..26)));
    }

    #[test]
    fn a_stall_that_drops_the_end_packet_still_beeps() {
        let sent = packets(440.0, 6);
        let mut mixer = Mixer::new();
        mixer.controls().set_beeps(true);
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        for (tick, payload) in sent.iter().enumerate() {
            let now = t0 + Duration::from_millis(20 * tick as u64);
            let mut packet = rx(1, tick, payload);
            packet.end = tick + 1 == sent.len();
            mixer.receive(packet, now).unwrap();
            mixer.tick(now, &mut out);
        }
        assert_eq!(mixer.talking().len(), 1);
        assert!(mixer.buffered() > 0);

        let frames = ticks(&mut mixer, t0, 30..40);
        assert!(mixer.talking().is_empty());
        assert!(beeped(&frames));
        assert!(!beeped(&ticks(&mut mixer, t0, 40..60)));
    }

    #[test]
    fn a_short_press_received_before_playback_starts_beeps_once_at_its_end() {
        let sent = packets(440.0, 3);
        let mut mixer = Mixer::new();
        mixer.controls().set_beeps(true);
        let t0 = Instant::now();
        for (seq, payload) in sent.iter().enumerate() {
            let mut packet = rx(1, seq, payload);
            packet.end = seq + 1 == sent.len();
            mixer.receive(packet, t0).unwrap();
        }
        assert!(!beeped(&ticks(&mut mixer, t0, 0..3)));
        let frames = ticks(&mut mixer, t0, 3..16);
        let beeping = frames
            .iter()
            .filter(|frame| (38..=42).contains(&crossings(frame)))
            .count();
        assert_eq!(beeping, 6, "one beep of six frames");
    }

    #[test]
    fn no_beep_unless_asked_for_or_when_muted() {
        let mut off = Mixer::new();
        assert!(after_a_press(&mut off).iter().all(|f| rms(f) == 0.0));

        let mut muted = Mixer::new();
        muted.controls().set_beeps(true);
        muted.controls().set_muted(true);
        assert!(after_a_press(&mut muted).iter().all(|f| rms(f) == 0.0));

        let mut peer_muted = Mixer::new();
        peer_muted.controls().set_beeps(true);
        peer_muted.controls().set_peer_muted(PeerId::new(1), true);
        assert!(after_a_press(&mut peer_muted).iter().all(|f| rms(f) == 0.0));
    }

    #[test]
    fn the_beep_follows_the_volume() {
        let mut full = Mixer::new();
        full.controls().set_beeps(true);
        let loud = rms(&after_a_press(&mut full)[2]);
        let mut half = Mixer::new();
        half.controls().set_beeps(true);
        half.controls().set_volume(0.5);
        let quiet = rms(&after_a_press(&mut half)[2]);
        assert!((quiet / loud - 0.5).abs() < 0.01, "{quiet} vs {loud}");
    }

    #[test]
    fn the_test_sound_plays_once_at_the_volume_even_when_muted() {
        let mut mixer = Mixer::new();
        mixer.controls().set_muted(true);
        mixer.controls().set_volume(0.5);
        let t0 = Instant::now();
        mixer.controls().play_test_sound();
        let frames = ticks(&mut mixer, t0, 0..30);
        assert_eq!(rms(&frames[0]), 0.0, "it starts on the next frame");
        assert!(frames[1..21].iter().all(|frame| rms(frame) > 0.02));
        assert!(frames[21..].iter().all(|frame| rms(frame) == 0.0));
        assert!((25..=28).contains(&crossings(&frames[5])), "660 Hz");
        let peak = frames[5].iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        assert!((peak - BEEP_LEVEL * 0.5).abs() < 0.01, "{peak}");
    }

    #[test]
    fn pressing_to_talk_beeps_even_in_half_duplex() {
        let transmitting = Arc::new(AtomicBool::new(false));
        let mut mixer = Mixer::with_transmitting(Arc::clone(&transmitting));
        mixer.controls().set_beeps(true);
        let t0 = Instant::now();
        let mut out = vec![0.0; FRAME];
        let mut frames = Vec::new();
        for tick in 0..8 {
            transmitting.store(tick >= 1, Relaxed);
            mixer.tick(t0 + Duration::from_millis(20 * tick), &mut out);
            frames.push(out.clone());
        }
        assert!(frames[..2].iter().all(|frame| rms(frame) == 0.0));
        assert!(frames[2..5].iter().all(|frame| rms(frame) > 0.05));
        assert!((58..=62).contains(&crossings(&frames[3])));
        assert!(frames[5..].iter().all(|frame| rms(frame) == 0.0));
    }

    #[test]
    fn talking_stops_when_the_press_ends() {
        let mut mixer = Mixer::new();
        chorus(&mut mixer, 2, 10, true);
        let mut out = vec![0.0; FRAME];
        mixer.tick(Instant::now() + Duration::from_secs(1), &mut out);
        assert!(mixer.talking().is_empty());
    }

    fn speaker(mixer: &mut Mixer, transmitting: &AtomicBool, talk_from: usize) -> Vec<f32> {
        use crate::audio::fake::FakeSink;

        let sent = packets(440.0, 30);
        let mut pacer = Pacer::new(48_000).unwrap();
        let mut sink = FakeSink::new(48_000, 48_000 / 5);
        let t0 = Instant::now();
        for (tick, payload) in sent.iter().enumerate() {
            let now = t0 + Duration::from_millis(20 * tick as u64);
            transmitting.store(tick >= talk_from && tick < talk_from + 10, Relaxed);
            mixer.receive(rx(1, tick, payload), now).unwrap();
            pacer.fill(mixer, &mut sink, now).unwrap();
            sink.play(FRAME);
        }
        sink.played().to_vec()
    }

    fn frame_rms(samples: &[f32], frame: usize) -> f32 {
        rms(&samples[frame * FRAME..(frame + 1) * FRAME])
    }

    const STEP: Duration = Duration::from_millis(5);

    fn quiet(
        playback: &mut Playback,
        mixer: &mut Mixer,
        sink: &mut FakeSink,
        from: Instant,
        steps: u32,
    ) {
        for step in 0..steps {
            playback.step(mixer, sink, from + STEP * step).unwrap();
            sink.play(240);
        }
    }

    fn a_transmission(
        playback: &mut Playback,
        mixer: &mut Mixer,
        sink: &mut FakeSink,
        from: Instant,
    ) {
        let sent = packets(440.0, 10);
        for step in 0..120_u32 {
            let now = from + STEP * step;
            if step % 4 == 0
                && let Some(payload) = sent.get(step as usize / 4)
            {
                mixer
                    .receive(rx(1, step as usize / 4, payload), now)
                    .unwrap();
            }
            playback.step(mixer, sink, now).unwrap();
            sink.play(240);
        }
    }

    fn loud(samples: &[f32]) -> usize {
        samples.iter().filter(|sample| sample.abs() > 0.02).count()
    }

    fn heard_after_quiet(pause_when_idle: bool) -> (usize, bool) {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        let mut sink = FakeSink::new(48_000, 9_600);
        let mut playback = Playback::new(48_000, pause_when_idle, t0).unwrap();
        quiet(&mut playback, &mut mixer, &mut sink, t0, 500);
        let paused = sink.is_paused();
        assert_eq!(paused, !playback.is_playing());
        let before = sink.played().len();
        a_transmission(&mut playback, &mut mixer, &mut sink, t0 + STEP * 500);
        assert!(playback.is_playing() && !sink.is_paused());
        (loud(&sink.played()[before..]), paused)
    }

    #[test]
    fn the_speaker_pauses_when_quiet_and_wakes_without_losing_the_start() {
        let (kept_running, never_paused) = heard_after_quiet(false);
        let (woken, paused) = heard_after_quiet(true);
        assert!(!never_paused && paused);
        assert!(kept_running > 8 * FRAME, "only {kept_running} loud samples");
        assert!(
            woken.abs_diff(kept_running) < FRAME / 2,
            "{woken} loud samples after waking, {kept_running} without pausing"
        );
    }

    #[test]
    fn a_muted_speaker_stays_paused_but_still_shows_who_talks() {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        mixer.controls().set_muted(true);
        let mut sink = FakeSink::new(48_000, 9_600);
        let mut playback = Playback::new(48_000, true, t0).unwrap();
        quiet(&mut playback, &mut mixer, &mut sink, t0, 500);
        assert!(sink.is_paused());

        let sent = packets(440.0, 10);
        let from = t0 + STEP * 500;
        let mut talked = false;
        for step in 0..60_u32 {
            let now = from + STEP * step;
            if step % 4 == 0
                && let Some(payload) = sent.get(step as usize / 4)
            {
                mixer
                    .receive(rx(1, step as usize / 4, payload), now)
                    .unwrap();
            }
            playback.step(&mut mixer, &mut sink, now).unwrap();
            talked |= mixer.talking().len() == 1;
        }
        assert!(talked, "the talker never showed");
        assert!(sink.is_paused() && !playback.is_playing());
    }

    #[test]
    fn a_speaker_that_stops_taking_audio_is_given_up_on_once() {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        let mut sink = FakeSink::new(48_000, 9_600);
        let mut playback = Playback::new(48_000, false, t0).unwrap();
        quiet(&mut playback, &mut mixer, &mut sink, t0, 200);
        assert!(!sink.has_given_up());
        for step in 200..900 {
            playback
                .step(&mut mixer, &mut sink, t0 + STEP * step)
                .unwrap();
        }
        assert!(sink.has_given_up());
        assert!(playback.is_playing());
    }

    #[test]
    fn a_speaker_that_takes_80_ms_at_a_time_never_runs_dry() {
        let t0 = Instant::now();
        let sent = packets(440.0, 90);
        let mut mixer = Mixer::new();
        let mut sink = FakeSink::new(48_000, 48_000);
        sink.ask_for(3_840);
        let mut playback = Playback::new(48_000, false, t0).unwrap();
        for step in 0..480_u32 {
            let now = t0 + STEP * step;
            playback.step(&mut mixer, &mut sink, now).unwrap();
            if step % 4 == 0
                && let Some(payload) = sent.get(step as usize / 4)
            {
                let mut packet = rx(1, step as usize / 4, payload);
                packet.end = step as usize / 4 + 1 == sent.len();
                mixer.receive(packet, now).unwrap();
            }
            if step % 16 == 15 {
                sink.play(3_840);
            }
        }
        assert_eq!(sink.underruns(), 0);
        let counters = mixer.counters();
        assert_eq!(counters.concealed.load(Relaxed), 0);
        assert_eq!(counters.silenced.load(Relaxed), 0);
        assert!(loud(sink.played()) > 80 * FRAME, "most of it was heard");
    }

    #[test]
    fn an_ordinary_speaker_keeps_the_short_queue() {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        let mut sink = FakeSink::new(48_000, 48_000);
        sink.ask_for(480);
        let mut playback = Playback::new(48_000, false, t0).unwrap();
        playback.step(&mut mixer, &mut sink, t0).unwrap();
        assert!(
            sink.queued() <= 48_000 * 60 / 1_000,
            "{} queued",
            sink.queued()
        );
        assert_eq!(timing(1), Config::default());
        assert_eq!(
            timing(4).target,
            Config::default().target + Duration::from_millis(60)
        );
    }

    #[test]
    fn a_paused_speaker_is_not_mistaken_for_a_dead_one() {
        let t0 = Instant::now();
        let mut mixer = Mixer::new();
        let mut sink = FakeSink::new(48_000, 9_600);
        let mut playback = Playback::new(48_000, true, t0).unwrap();
        quiet(&mut playback, &mut mixer, &mut sink, t0, 3_000);
        assert!(sink.is_paused());
        assert!(!sink.has_given_up());
    }

    #[test]
    fn half_duplex_silences_the_speaker_while_transmitting() {
        let transmitting = Arc::new(AtomicBool::new(false));
        let mut mixer = Mixer::with_transmitting(Arc::clone(&transmitting));
        let played = speaker(&mut mixer, &transmitting, 10);
        assert!(frame_rms(&played, 8) > 0.01);
        assert!((12..18).all(|f| frame_rms(&played, f) == 0.0));
        assert!(frame_rms(&played, 24) > 0.01);
        assert!(mixer.controls().is_half_duplex());
    }

    #[test]
    fn decoding_continues_while_transmitting() {
        let transmitting = Arc::new(AtomicBool::new(false));
        let mut mixer = Mixer::with_transmitting(Arc::clone(&transmitting));
        speaker(&mut mixer, &transmitting, 10);
        assert_eq!(mixer.counters().silenced.load(Relaxed), 0);
        assert_eq!(mixer.counters().concealed.load(Relaxed), 0);
    }

    #[test]
    fn full_duplex_keeps_playing_while_transmitting() {
        let transmitting = Arc::new(AtomicBool::new(false));
        let mut mixer = Mixer::with_transmitting(Arc::clone(&transmitting));
        mixer.controls().set_half_duplex(false);
        let played = speaker(&mut mixer, &transmitting, 10);
        assert!((12..18).all(|f| frame_rms(&played, f) > 0.01));
    }

    fn keeping(capacity: usize) -> (MixShared, Receiver<Transmission>) {
        let (sender, receiver) = crossbeam_channel::bounded(capacity);
        let shared = MixShared {
            transmissions: Some(sender),
            ..MixShared::default()
        };
        (shared, receiver)
    }

    fn pressed(shared: MixShared, senders: u64, frames: usize, end_last: bool) -> Mixer {
        let mut mixer = Mixer::with_shared(shared);
        let spoken = chorus(&mut mixer, senders, frames, end_last).len();
        let t0 = Instant::now() + Duration::from_millis(20 * spoken as u64 + 60);
        ticks(&mut mixer, t0, 0..40);
        mixer
    }

    #[test]
    fn a_finished_press_is_handed_on_once_and_whole() {
        let (shared, presses) = keeping(4);
        pressed(shared, 1, 10, true);
        let press = presses.try_recv().unwrap();
        assert_eq!(press.sender, PeerId::new(1));
        assert_eq!(press.audio.len(), 10 * FRAME);
        assert!(press.ended >= press.started);
        assert!(presses.try_recv().is_err());
    }

    #[test]
    fn a_press_whose_end_packet_was_lost_ends_after_a_silence() {
        let (shared, presses) = keeping(4);
        pressed(shared, 1, 10, false);
        let frames = presses.try_recv().unwrap().audio.len() / FRAME;
        assert!((10..=15).contains(&frames), "{frames} frames");
        assert!(presses.try_recv().is_err());
    }

    #[test]
    fn a_muted_peer_still_hands_on_their_press() {
        let (shared, presses) = keeping(4);
        shared.controls.set_peer_muted(PeerId::new(1), true);
        pressed(shared, 1, 10, true);
        assert_eq!(presses.try_recv().unwrap().sender, PeerId::new(1));
    }

    #[test]
    fn a_full_queue_drops_the_press_and_counts_it() {
        let (shared, presses) = keeping(1);
        let mixer = pressed(shared, 2, 10, true);
        assert_eq!(presses.len(), 1);
        assert_eq!(mixer.counters().dropped_presses.load(Relaxed), 1);
    }

    #[test]
    fn nothing_is_kept_when_nobody_asked() {
        let mixer = pressed(MixShared::default(), 1, 10, true);
        assert!(
            mixer
                .talkers
                .values()
                .all(|talker| talker.press.capacity() == 0)
        );
        assert_eq!(mixer.counters().dropped_presses.load(Relaxed), 0);
    }

    #[test]
    fn a_sender_who_leaves_mid_press_hands_on_what_they_said() {
        let (shared, presses) = keeping(4);
        let mut mixer = Mixer::with_shared(shared);
        chorus(&mut mixer, 1, 10, false);
        mixer.remove(PeerId::new(1));
        assert!(!presses.try_recv().unwrap().audio.is_empty());
    }
}
