use std::collections::{HashMap, VecDeque};
use std::io;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::supports_keyboard_enhancement;
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout, Margin, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use takkie_core::ptt::{PttChange, PttController, PttInput, PttMode};
use takkie_core::voice::MicAdvice;
use takkie_core::{ChannelId, Passphrase, PeerId};
use takkie_engine::{Direction as Device, Engine, EngineEvent, EngineSnapshot, PeerInfo};
use takkie_speech::CaptionEvent;
use zeroize::Zeroizing;

use super::palette::{Colors, Ink, Palette};
use crate::captions::{Captions, Started};
use crate::settings::PttMode as PttChoice;

const MAX_EVENTS: usize = 100;
const MAX_CAPTIONS: usize = 50;
// Longer than the OS key-repeat delay, or a held key flickers off before
// the first repeat arrives.
const RELEASE_GUESS: Duration = Duration::from_millis(700);
/// "14:02:07  " in front of each log line.
const TIME_WIDTH: usize = 10;
/// Wide enough for every channel with its marks.
const FULL_CHANNEL_ROW: u16 = 90;
/// Wide enough for the other channels next to ours.
const SIDE_BY_SIDE: u16 = 64;

/// Whether this terminal tells us when a key is let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyReleases {
    /// The Windows console always does.
    Native,
    /// Through the kitty keyboard protocol, switched on while we run.
    Enhanced,
    /// Neither; a held key only shows up as repeats.
    Missing,
}

impl KeyReleases {
    fn detect(windows: bool, enhancement: io::Result<bool>) -> Self {
        if windows {
            Self::Native
        } else if enhancement.unwrap_or(false) {
            Self::Enhanced
        } else {
            Self::Missing
        }
    }

    pub fn reported(self) -> bool {
        self != Self::Missing
    }

    /// Why push-to-talk works as it does here, for the bottom line.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Native => "Windows reports key release",
            Self::Enhanced => "this terminal reports key release",
            Self::Missing => "this terminal does not report key release",
        }
    }
}

/// Every key the app answers to, as the help popup lists them.
const BINDINGS: [(&str, &str); 16] = [
    ("SPACE", "talk (hold or toggle, see the bottom line)"),
    ("T", "switch between hold and toggle"),
    ("M", "mute or unmute what you hear"),
    ("+ / -", "volume up or down"),
    ("↑ / ↓", "pick someone in the lists"),
    ("X", "mute or unmute the picked person"),
    ("B", "beeps on or off (when talk starts and ends)"),
    ("N", "noise removal: off, normal or strong"),
    ("L", "even out a quiet or loud voice, on or off"),
    ("C", "clarity lift: off, normal or strong"),
    ("R", "don't play people in the same room, on or off"),
    ("D", "show the microphone and speaker in use"),
    ("1-9, 0", "switch to channel 1 to 10"),
    ("P", "set or clear this channel's passphrase"),
    ("?", "this help"),
    ("Q / Esc", "quit"),
];

/// The keys the bottom of the screen always shows; `?` lists the rest.
const LEGEND: [(&str, &str); 7] = [
    ("1-9 0", "channel"),
    ("P", "passphrase"),
    ("M", "mute"),
    ("+ -", "volume"),
    ("D", "devices"),
    ("?", "help"),
    ("Q", "quit"),
];

#[derive(Debug, PartialEq, Eq)]
enum Key {
    Quit,
    Space(PttInput),
    SwitchMode,
    Help,
    Mute,
    Volume(i8),
    Devices,
    Channel(ChannelId),
    Passphrase,
    Pick(i8),
    MutePeer,
    Beeps,
    Noise,
    AutoLevel,
    Clarity,
    Room,
}

const MAX_SECRET: usize = 128;
const SHORT_SECRET: usize = 12;

#[derive(Debug, PartialEq, Eq)]
enum Typed {
    More,
    Done,
    Cancelled,
}

/// A passphrase being typed: masked on screen and wiped when dropped.
struct SecretInput {
    text: Zeroizing<String>,
}

impl SecretInput {
    fn new() -> Self {
        // Room for the longest entry up front, so growing never leaves a copy behind.
        Self {
            text: Zeroizing::new(String::with_capacity(MAX_SECRET * 4)),
        }
    }

    fn key(&mut self, code: KeyCode) -> Typed {
        match code {
            KeyCode::Enter => return Typed::Done,
            KeyCode::Esc => return Typed::Cancelled,
            KeyCode::Backspace => {
                self.text.pop();
            }
            KeyCode::Char(c) if self.len() < MAX_SECRET => self.text.push(c),
            _ => {}
        }
        Typed::More
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn masked(&self) -> String {
        "•".repeat(self.len())
    }

    /// The passphrase, or `None` for an empty entry.
    fn finish(mut self) -> Option<Passphrase> {
        Passphrase::new(std::mem::take(&mut *self.text)).ok()
    }
}

fn key_action(code: KeyCode, kind: KeyEventKind) -> Option<Key> {
    match (code, kind) {
        (KeyCode::Char(' '), KeyEventKind::Press) => Some(Key::Space(PttInput::Press)),
        (KeyCode::Char(' '), KeyEventKind::Repeat) => Some(Key::Space(PttInput::Repeat)),
        (KeyCode::Char(' '), KeyEventKind::Release) => Some(Key::Space(PttInput::Release)),
        (_, KeyEventKind::Release) => None,
        (KeyCode::Char('q' | 'Q') | KeyCode::Esc, _) => Some(Key::Quit),
        (KeyCode::Char('t' | 'T'), _) => Some(Key::SwitchMode),
        (KeyCode::Char('?'), _) => Some(Key::Help),
        (KeyCode::Char('m' | 'M'), _) => Some(Key::Mute),
        (KeyCode::Char('+' | '='), _) => Some(Key::Volume(1)),
        (KeyCode::Char('-' | '_'), _) => Some(Key::Volume(-1)),
        (KeyCode::Char('d' | 'D'), _) => Some(Key::Devices),
        (KeyCode::Char('p' | 'P'), _) => Some(Key::Passphrase),
        (KeyCode::Up, _) => Some(Key::Pick(-1)),
        (KeyCode::Down, _) => Some(Key::Pick(1)),
        (KeyCode::Char('x' | 'X'), _) => Some(Key::MutePeer),
        (KeyCode::Char('b' | 'B'), _) => Some(Key::Beeps),
        (KeyCode::Char('n' | 'N'), _) => Some(Key::Noise),
        (KeyCode::Char('l' | 'L'), _) => Some(Key::AutoLevel),
        (KeyCode::Char('c' | 'C'), _) => Some(Key::Clarity),
        (KeyCode::Char('r' | 'R'), _) => Some(Key::Room),
        (KeyCode::Char(digit @ '0'..='9'), _) => {
            let number = match digit {
                '0' => 10,
                _ => digit as u8 - b'0',
            };
            ChannelId::try_from(number).ok().map(Key::Channel)
        }
        _ => None,
    }
}

/// The peer `step` rows from the picked one, wrapping; from nothing, the
/// first going down and the last going up.
fn picked(peers: &[&PeerInfo], current: Option<PeerId>, step: i8) -> Option<PeerId> {
    let count = peers.len() as isize;
    if count == 0 {
        return None;
    }
    let at = current.and_then(|id| peers.iter().position(|peer| peer.id == id));
    let next = match at {
        Some(at) => (at as isize + isize::from(step)).rem_euclid(count),
        None if step < 0 => count - 1,
        None => 0,
    };
    peers.get(next as usize).map(|peer| peer.id)
}

/// One 10% step up or down, kept between 0% and 200%.
fn stepped(volume: f32, steps: i8) -> f32 {
    let tenths = (volume * 10.0).round() + f32::from(steps);
    tenths.clamp(0.0, 20.0) / 10.0
}

/// Hold where the terminal reports releases, toggle where it doesn't,
/// unless the user asked for one.
fn ptt_mode(choice: PttChoice, releases: KeyReleases) -> PttMode {
    match (choice, releases.reported()) {
        (PttChoice::Toggle, _) | (PttChoice::Auto, false) => PttMode::Toggle,
        (PttChoice::Auto | PttChoice::Hold, true) => PttMode::Hold,
        (PttChoice::Hold, false) => PttMode::HoldWithTimeout {
            timeout: RELEASE_GUESS,
        },
    }
}

fn other_mode(mode: PttMode, releases: KeyReleases) -> PttMode {
    match mode {
        PttMode::Toggle => ptt_mode(PttChoice::Hold, releases),
        PttMode::Hold | PttMode::HoldWithTimeout { .. } => PttMode::Toggle,
    }
}

fn mode_name(mode: PttMode) -> &'static str {
    match mode {
        PttMode::Hold => "hold",
        PttMode::HoldWithTimeout { .. } => "hold, release guessed",
        PttMode::Toggle => "toggle",
    }
}

fn mode_line(mode: PttMode, releases: KeyReleases) -> String {
    format!(
        "PTT: {} ({}) · T switches",
        mode_name(mode),
        releases.describe()
    )
}

/// What a log line is about, which picks its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Plain,
    Heard,
    Caution,
    OnAir,
}

#[derive(Debug)]
struct Logged {
    time: String,
    text: String,
    tone: Tone,
}

/// The newest log lines, oldest dropped first.
#[derive(Debug, Default)]
struct EventLog {
    lines: VecDeque<Logged>,
}

impl EventLog {
    fn push(&mut self, tone: Tone, text: impl Into<String>) {
        let time = jiff::ZonedDateTime::now().strftime("%H:%M:%S").to_string();
        self.push_at(&time, tone, text);
    }

    fn push_at(&mut self, time: &str, tone: Tone, text: impl Into<String>) {
        if self.lines.len() == MAX_EVENTS {
            self.lines.pop_front();
        }
        self.lines.push_back(Logged {
            time: time.to_owned(),
            text: text.into(),
            tone,
        });
    }
}

/// One caption as the screen shows it.
#[derive(Debug)]
struct Shown {
    name: String,
    said: String,
    english: String,
    took: Duration,
}

pub struct App {
    local_ip: String,
    port: u16,
    log: EventLog,
    transmitting: bool,
    choice: PttChoice,
    mode: PttMode,
    releases: KeyReleases,
    ptt: PttController,
    palette: Palette,
    help: bool,
    mic: Option<String>,
    speaker: Option<String>,
    input: Option<SecretInput>,
    picked: Option<PeerId>,
    captions: Option<VecDeque<Shown>>,
    // This session's passphrases, by channel. Never written anywhere.
    secrets: HashMap<ChannelId, Passphrase>,
}

impl App {
    pub fn new(local_ip: String, port: u16, choice: PttChoice) -> Self {
        Self {
            local_ip,
            port,
            log: EventLog::default(),
            transmitting: false,
            choice,
            mode: PttMode::Toggle,
            releases: KeyReleases::Missing,
            ptt: PttController::new(PttMode::Toggle),
            palette: Palette::new(Colors::Sixteen),
            help: false,
            mic: None,
            speaker: None,
            input: None,
            picked: None,
            captions: None,
            secrets: HashMap::new(),
        }
    }

    /// Keeps `passphrase` for `channel`, so switching back re-applies it.
    pub fn remember(&mut self, channel: ChannelId, passphrase: Passphrase) {
        self.secrets.insert(channel, passphrase);
    }

    fn remember_device(&mut self, event: &EngineEvent) {
        let (direction, state) = match event {
            EngineEvent::DeviceStarted {
                direction,
                description,
            } => (*direction, description.clone()),
            EngineEvent::DeviceLost(direction) => (*direction, "lost, retrying".to_owned()),
            _ => return,
        };
        match direction {
            Device::Input => self.mic = Some(state),
            Device::Output => self.speaker = Some(state),
        }
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.log.push(Tone::Plain, text);
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.log.push(Tone::Caution, text);
    }

    /// Makes room on screen for captions.
    pub(crate) fn show_captions(&mut self) {
        self.captions.get_or_insert_default();
    }

    fn caption(&mut self, event: CaptionEvent, snapshot: &EngineSnapshot) {
        match event {
            CaptionEvent::Caption(caption) => {
                let shown = self.captions.get_or_insert_default();
                if shown.len() == MAX_CAPTIONS {
                    shown.pop_front();
                }
                shown.push_back(Shown {
                    name: label(snapshot, caption.sender),
                    said: caption.said,
                    english: caption.english,
                    took: caption.took,
                });
            }
            CaptionEvent::Failed { sender, error } => self.warn(format!(
                "No caption for {}: {error}",
                label(snapshot, sender)
            )),
        }
    }
}

/// Takes over the terminal until the user quits. The terminal is put back
/// even if something panics.
pub fn run(
    mut app: App,
    engine: &Engine,
    events: &Receiver<EngineEvent>,
    panel: &Receiver<String>,
    mut captions: Option<Captions>,
) -> io::Result<()> {
    let mut terminal = ratatui::try_init()?;
    let windows = cfg!(windows);
    let releases = KeyReleases::detect(
        windows,
        if windows {
            Ok(false)
        } else {
            supports_keyboard_enhancement()
        },
    );
    if releases == KeyReleases::Enhanced {
        execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
        )?;
    }
    app.releases = releases;
    app.palette = Palette::new(Colors::detect(|name| std::env::var(name).ok()));
    tracing::info!(?releases, colors = ?app.palette.colors(), "terminal");
    app.mode = ptt_mode(app.choice, releases);
    app.ptt = PttController::new(app.mode);
    let result = run_app(
        &mut terminal,
        &mut app,
        engine,
        events,
        panel,
        captions.as_mut(),
    );
    if releases == KeyReleases::Enhanced {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    ratatui::restore();
    result
}

fn run_app(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    engine: &Engine,
    events: &Receiver<EngineEvent>,
    panel: &Receiver<String>,
    mut captions: Option<&mut Captions>,
) -> io::Result<()> {
    let tick_rate = Duration::from_millis(50);
    loop {
        let snapshot = engine.snapshot();
        for event in events.try_iter() {
            app.remember_device(&event);
            let (tone, text) = describe(&event, &snapshot);
            app.log.push(tone, text);
        }
        for line in panel.try_iter() {
            app.warn(line);
        }
        if let Some(captions) = captions.as_deref_mut() {
            for started in captions.notes() {
                match started {
                    Started::On => app.note("Captions on: Pidgin into English"),
                    Started::Off(why) => app.warn(format!("Captions off: {why}")),
                }
            }
            for event in captions.take() {
                app.caption(event, &snapshot);
            }
        }
        terminal.draw(|f| ui(f, app, &snapshot))?;

        if event::poll(tick_rate)?
            && let Event::Key(key) = event::read()?
        {
            if app.input.is_some() {
                typing(app, engine, snapshot.channel, key);
                continue;
            }
            match key_action(key.code, key.kind) {
                Some(Key::Space(input)) => feed(app, engine, input),
                _ if app.help => {
                    if key.kind != KeyEventKind::Release {
                        app.help = false;
                    }
                }
                Some(Key::Quit) => return Ok(()),
                Some(Key::SwitchMode) => {
                    set_talking(app, engine, false);
                    app.mode = other_mode(app.mode, app.releases);
                    app.ptt = PttController::new(app.mode);
                    app.note(format!("PTT: {}", mode_name(app.mode)));
                }
                Some(Key::Help) => app.help = true,
                Some(Key::Mute) => {
                    let muted = !snapshot.muted;
                    engine.set_muted(muted);
                    app.note(if muted { "sound muted" } else { "sound on" });
                }
                Some(Key::Volume(steps)) => {
                    let volume = stepped(snapshot.volume, steps);
                    engine.set_volume(volume);
                    app.note(format!("volume {:.0}%", volume * 100.0));
                }
                Some(Key::Devices) => {
                    let shown = |device: &Option<String>| {
                        device.clone().unwrap_or_else(|| "not running".to_owned())
                    };
                    let (mic, speaker) = (shown(&app.mic), shown(&app.speaker));
                    app.note(format!("microphone: {mic}"));
                    app.note(format!("speaker: {speaker}"));
                }
                Some(Key::Channel(channel)) if channel != snapshot.channel => {
                    set_talking(app, engine, false);
                    let secret = app.secrets.get(&channel).cloned();
                    app.note(format!(
                        "joined channel {}{}",
                        two(channel),
                        if secret.is_some() {
                            " (passphrase set)"
                        } else {
                            ""
                        }
                    ));
                    engine.set_channel(channel, secret);
                }
                Some(Key::Passphrase) => {
                    set_talking(app, engine, false);
                    app.input = Some(SecretInput::new());
                }
                Some(Key::Pick(step)) => {
                    let peers = ordered(&snapshot.peers, snapshot.channel);
                    app.picked = picked(&peers, app.picked, step);
                }
                Some(Key::MutePeer) => {
                    let peer = app
                        .picked
                        .and_then(|id| snapshot.peers.iter().find(|peer| peer.id == id));
                    match peer {
                        Some(peer) => {
                            engine.set_peer_muted(peer.id, !peer.muted);
                            app.note(format!(
                                "{} {}",
                                peer_name(peer),
                                if peer.muted { "unmuted" } else { "muted" }
                            ));
                        }
                        None => app.warn("Pick someone with ↑ or ↓ first"),
                    }
                }
                Some(Key::Beeps) => {
                    let beeps = !snapshot.beeps;
                    engine.set_beeps(beeps);
                    app.note(if beeps { "beeps on" } else { "beeps off" });
                }
                Some(Key::Noise) => {
                    let level = snapshot.noise_suppression.next();
                    engine.set_noise_suppression(level);
                    app.note(format!("noise removal {}", level.name()));
                }
                Some(Key::AutoLevel) => {
                    let on = !snapshot.auto_level;
                    engine.set_auto_level(on);
                    app.note(if on {
                        "even volume on"
                    } else {
                        "even volume off"
                    });
                }
                Some(Key::Clarity) => {
                    let clarity = snapshot.clarity.next();
                    engine.set_clarity(clarity);
                    app.note(format!("clarity {}", clarity.name()));
                }
                Some(Key::Room) => {
                    let on = !snapshot.mute_nearby;
                    engine.set_mute_nearby(on);
                    app.note(if on {
                        "people in the same room aren't played"
                    } else {
                        "everyone is played, even in the same room"
                    });
                }
                Some(Key::Channel(_)) | None => {}
            }
        }
        feed(app, engine, PttInput::Tick);
    }
}

fn typing(app: &mut App, engine: &Engine, channel: ChannelId, key: KeyEvent) {
    if key.kind == KeyEventKind::Release {
        return;
    }
    let Some(input) = &mut app.input else {
        return;
    };
    match input.key(key.code) {
        Typed::More => {}
        Typed::Cancelled => app.input = None,
        Typed::Done => {
            let passphrase = app.input.take().and_then(SecretInput::finish);
            match &passphrase {
                Some(secret) => {
                    if secret.expose_secret().chars().count() < SHORT_SECRET {
                        app.warn(
                            "That passphrase is short and easy to guess, a few words are safer",
                        );
                    }
                    app.secrets.insert(channel, secret.clone());
                    app.note(format!("channel {} is now private", two(channel)));
                }
                None => {
                    app.secrets.remove(&channel);
                    app.note(format!("channel {} is now open", two(channel)));
                }
            }
            engine.set_channel(channel, passphrase);
        }
    }
}

fn feed(app: &mut App, engine: &Engine, input: PttInput) {
    match app.ptt.handle(input, Instant::now()) {
        Some(PttChange::Started) => set_talking(app, engine, true),
        Some(PttChange::Stopped) => set_talking(app, engine, false),
        None => {}
    }
}

fn set_talking(app: &mut App, engine: &Engine, on: bool) {
    if app.transmitting == on {
        return;
    }
    app.transmitting = on;
    engine.set_transmitting(on);
    if on {
        app.log.push(Tone::OnAir, "you started talking");
    } else {
        app.note("you stopped talking");
    }
}

/// A channel as the radio writes it: 04, 10.
fn two(channel: ChannelId) -> String {
    format!("{:02}", channel.get())
}

fn peer_name(peer: &PeerInfo) -> String {
    if peer.name.is_empty() {
        peer.id.to_string()
    } else {
        peer.name.clone()
    }
}

fn label(snapshot: &EngineSnapshot, id: PeerId) -> String {
    snapshot
        .peers
        .iter()
        .find(|peer| peer.id == id && !peer.name.is_empty())
        .map_or_else(|| id.to_string(), |peer| peer.name.clone())
}

fn device_name(direction: Device) -> &'static str {
    match direction {
        Device::Input => "microphone",
        Device::Output => "speaker",
    }
}

/// One log line for an engine event.
fn describe(event: &EngineEvent, snapshot: &EngineSnapshot) -> (Tone, String) {
    match event {
        EngineEvent::PeerJoined(peer) => (
            Tone::Plain,
            format!("found {} on channel {}", peer_name(peer), two(peer.channel)),
        ),
        EngineEvent::PeerUpdated(peer) => (
            Tone::Plain,
            format!("{} is on channel {}", peer_name(peer), two(peer.channel)),
        ),
        EngineEvent::PeerLeft(id) => (Tone::Plain, format!("{} left", label(snapshot, *id))),
        EngineEvent::TalkStarted(id) => (
            Tone::Heard,
            format!("{} started talking", label(snapshot, *id)),
        ),
        EngineEvent::TalkStopped(id) => (
            Tone::Plain,
            format!("{} stopped talking", label(snapshot, *id)),
        ),
        EngineEvent::WrongPassphrase(id) => (
            Tone::Caution,
            format!(
                "{} is using a different passphrase, you can't hear each other",
                label(snapshot, *id)
            ),
        ),
        EngineEvent::DeviceStarted {
            direction,
            description,
        } => (
            Tone::Plain,
            format!("{}: {description}", device_name(*direction)),
        ),
        EngineEvent::DeviceLost(direction) => (
            Tone::Caution,
            format!("{} lost, retrying", device_name(*direction)),
        ),
        EngineEvent::Warning(warning) => (Tone::Caution, warning.to_string()),
        other => (Tone::Plain, format!("{other:?}")),
    }
}

/// Our channel first, then by name, nameless ones last.
fn ordered(peers: &[PeerInfo], mine: ChannelId) -> Vec<&PeerInfo> {
    let mut peers: Vec<&PeerInfo> = peers.iter().collect();
    peers.sort_by_key(|peer| {
        (
            peer.channel != mine,
            peer.name.is_empty(),
            peer.name.to_lowercase(),
            peer.id,
        )
    });
    peers
}

fn split_by_channel(snapshot: &EngineSnapshot) -> (Vec<&PeerInfo>, Vec<&PeerInfo>) {
    ordered(&snapshot.peers, snapshot.channel)
        .into_iter()
        .partition(|peer| peer.channel == snapshot.channel)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Air {
    Standby,
    Receiving,
    Transmitting,
}

/// What the channel is doing, in one line.
#[derive(Debug, PartialEq, Eq)]
struct Status {
    air: Air,
    line: String,
    /// The line asks for something to be fixed.
    warning: bool,
}

fn mic_warning(advice: MicAdvice) -> Option<&'static str> {
    match advice {
        MicAdvice::Fine => None,
        MicAdvice::TooQuiet => Some("Microphone too quiet: move closer"),
        MicAdvice::Clipping => Some("Microphone too loud: move back a little"),
    }
}

/// The status line, worded as the app's display.
fn status(transmitting: bool, snapshot: &EngineSnapshot) -> Status {
    let (mine, _) = split_by_channel(snapshot);
    let talkers: Vec<String> = mine
        .iter()
        .filter(|peer| peer.talking)
        .map(|peer| peer_name(peer))
        .collect();
    let others = match talkers.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} and {} more", rest.len()),
    };
    let show = |air, line: String, warning| Status { air, line, warning };
    let mic = mic_warning(snapshot.mic_advice);
    let channel = snapshot.channel.get();
    if transmitting {
        return match (mic, talkers.is_empty()) {
            (Some(mic), _) => show(Air::Transmitting, mic.to_owned(), true),
            (None, true) => show(
                Air::Transmitting,
                format!("You are talking on channel {channel}"),
                false,
            ),
            (None, false) => show(
                Air::Transmitting,
                format!("You and {others} are talking"),
                false,
            ),
        };
    }
    if !talkers.is_empty() {
        let verb = if talkers.len() == 1 { "is" } else { "are" };
        return show(Air::Receiving, format!("{others} {verb} talking"), false);
    }
    let mismatch = mine
        .iter()
        .find(|peer| peer.mismatch)
        .map(|peer| format!("{} uses a different passphrase", peer_name(peer)));
    match mic.map(str::to_owned).or(mismatch) {
        Some(problem) => show(Air::Standby, problem, true),
        None if mine.is_empty() => show(Air::Standby, "Nobody else here yet".to_owned(), false),
        None => show(Air::Standby, format!("Channel {channel} is free"), false),
    }
}

/// How tall each part of the screen is; zero leaves it out.
#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    header: u16,
    channels: u16,
    status: u16,
    people: u16,
    mic: u16,
    log: u16,
    talk: u16,
    keys: u16,
    mode: u16,
}

impl Plan {
    /// Hands out `height` rows, most important part first, so a short
    /// terminal keeps the channel, who is talking and the talk state.
    fn new(height: u16, people_wanted: u16) -> Self {
        let mut left = height;
        let mut take = |rows: u16| {
            if left >= rows {
                left -= rows;
                rows
            } else {
                0
            }
        };
        let mut plan = Self {
            status: take(1),
            talk: take(1),
            channels: take(1),
            header: take(1),
            keys: take(1),
            people: take(3),
            mic: take(1),
            log: take(3),
            mode: take(1),
        };
        if plan.talk > 0 {
            plan.talk += take(2);
        }
        if plan.channels > 0 {
            plan.channels += take(2);
        }
        if plan.people > 0 {
            for _ in plan.people..people_wanted {
                plan.people += take(1);
            }
        }
        let rest = left;
        if plan.log > 0 {
            plan.log += rest;
        } else if plan.people > 0 {
            plan.people += rest;
        }
        plan
    }
}

/// A box for the people lists: room for the longer list, at least one row.
fn people_wanted(snapshot: &EngineSnapshot) -> u16 {
    let (mine, others) = split_by_channel(snapshot);
    let rows = mine.len().max(others.len()).max(1);
    u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(2)
}

fn ui(f: &mut Frame, app: &App, snapshot: &EngineSnapshot) {
    let palette = app.palette;
    let screen = f.area();
    f.render_widget(Block::new().style(palette.base()), screen);
    let area = screen.inner(Margin::new(1, 0));
    let plan = Plan::new(area.height, people_wanted(snapshot));
    let [
        header,
        channels,
        status_row,
        people,
        mic,
        log,
        talk,
        keys,
        mode,
        _,
    ] = Layout::vertical([
        Constraint::Length(plan.header),
        Constraint::Length(plan.channels),
        Constraint::Length(plan.status),
        Constraint::Length(plan.people),
        Constraint::Length(plan.mic),
        Constraint::Length(plan.log),
        Constraint::Length(plan.talk),
        Constraint::Length(plan.keys),
        Constraint::Length(plan.mode),
        Constraint::Fill(1),
    ])
    .areas(area);

    render_header(f, header, app, snapshot);
    render_channels(f, channels, app, snapshot);
    render_status(f, status_row, app, snapshot);
    render_people(f, people, app, snapshot);
    render_mic(f, mic, app, snapshot);
    match &app.captions {
        Some(captions) => {
            let [events, said] = Layout::horizontal([Constraint::Fill(3), Constraint::Fill(2)])
                .spacing(1)
                .areas(log);
            render_log(f, events, app);
            render_captions(f, said, palette, captions);
        }
        None => render_log(f, log, app),
    }
    render_talk(f, talk, app);
    render_keys(f, keys, palette);
    f.render_widget(
        Paragraph::new(mode_line(app.mode, app.releases)).style(palette.fg(Ink::Muted)),
        mode,
    );
    if app.help {
        render_help(f, screen, palette, snapshot);
    }
    if let Some(input) = &app.input {
        render_secret(f, screen, palette, input, snapshot.channel);
    }
}

fn boxed(palette: Palette, title: String) -> Block<'static> {
    Block::bordered()
        .border_style(palette.fg(Ink::Line))
        .title(Line::styled(format!(" {title} "), palette.fg(Ink::Muted)))
}

/// A popup in the middle of `screen`, at most `width` by `height`.
fn popup(screen: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(screen.width);
    let height = height.min(screen.height);
    Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    )
}

fn render_secret(
    f: &mut Frame,
    screen: Rect,
    palette: Palette,
    input: &SecretInput,
    channel: ChannelId,
) {
    let area = popup(screen, 64, 5);
    let lines = vec![
        Line::styled(format!(" {}", input.masked()), palette.fg(Ink::Text)),
        Line::from(""),
        Line::styled(
            " Enter sets it · empty makes the channel open · Esc cancels",
            palette.fg(Ink::Muted),
        ),
    ];
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).style(palette.base()).block(
            Block::bordered()
                .border_style(palette.fg(Ink::Caution))
                .title(format!(
                    " Passphrase for channel {} (hidden) ",
                    two(channel)
                )),
        ),
        area,
    );
}

/// What a setting in the help is set to now, for the keys that change one.
fn setting(keys: &str, snapshot: &EngineSnapshot) -> Option<String> {
    let on_off = |on: bool| if on { "on" } else { "off" }.to_owned();
    match keys {
        "M" => Some(if snapshot.muted { "muted" } else { "not muted" }.to_owned()),
        "+ / -" => Some(format!("{:.0}%", snapshot.volume * 100.0)),
        "B" => Some(on_off(snapshot.beeps)),
        "N" => Some(snapshot.noise_suppression.name().to_owned()),
        "L" => Some(on_off(snapshot.auto_level)),
        "C" => Some(snapshot.clarity.name().to_owned()),
        "R" => Some(on_off(snapshot.mute_nearby)),
        _ => None,
    }
}

fn render_help(f: &mut Frame, screen: Rect, palette: Palette, snapshot: &EngineSnapshot) {
    let height = u16::try_from(BINDINGS.len() + 2).unwrap_or(u16::MAX);
    let area = popup(screen, 72, height);
    let lines: Vec<Line> = BINDINGS
        .iter()
        .map(|(keys, what)| {
            let mut spans = vec![
                Span::styled(format!(" {keys:<9}"), palette.strong(Ink::Text)),
                Span::styled(*what, palette.fg(Ink::Text)),
            ];
            if let Some(now) = setting(keys, snapshot) {
                spans.push(Span::styled(
                    format!(" (now {now})"),
                    palette.fg(Ink::Muted),
                ));
            }
            Line::from(spans)
        })
        .collect();
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines)
            .style(palette.base())
            .block(boxed(palette, "Keys (any key closes)".to_owned())),
        area,
    );
}

fn render_header(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    let palette = app.palette;
    let muted = palette.fg(Ink::Muted);
    let receiving = snapshot
        .peers
        .iter()
        .any(|peer| peer.talking && peer.channel == snapshot.channel);
    let lamp = |ink, lit| {
        let (shape, style) = palette.lamp(ink, lit);
        Span::styled(shape, style)
    };
    let lamps = Line::from(vec![
        Span::styled("TX ", muted),
        lamp(Ink::Signal, app.transmitting),
        Span::raw("  "),
        Span::styled("RX ", muted),
        lamp(Ink::Receive, receiving),
    ]);
    let mut station = Line::from(vec![
        Span::styled("TAKKIE", palette.strong(Ink::Text)),
        Span::raw("  "),
        Span::styled(snapshot.name.clone(), palette.fg(Ink::Text)),
        Span::styled(" · ", muted),
        Span::styled(format!("{}:{}", app.local_ip, app.port), muted),
    ]);
    if station.width() + 1 + lamps.width() > usize::from(area.width) {
        station.spans.truncate(3);
    }
    let width = u16::try_from(lamps.width()).unwrap_or(u16::MAX);
    let [left, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(width)])
        .spacing(1)
        .areas(area);
    f.render_widget(Paragraph::new(station), left);
    f.render_widget(Paragraph::new(lamps), right);
}

/// Each channel with a dot per person on it and `*` where we hold a passphrase.
fn channel_row(app: &App, snapshot: &EngineSnapshot, width: u16) -> Line<'static> {
    let palette = app.palette;
    let full = width >= FULL_CHANNEL_ROW;
    let cell = if full { 9 } else { (width / 10).clamp(3, 8) };
    let mut counts = [0_usize; 10];
    for peer in &snapshot.peers {
        if let Some(count) = counts.get_mut(usize::from(peer.channel.get()) - 1) {
            *count += 1;
        }
    }
    let mut spans = Vec::new();
    for (count, channel) in counts.iter().zip(1_u8..) {
        let Ok(id) = ChannelId::try_from(channel) else {
            continue;
        };
        let locked = app.secrets.contains_key(&id) || (id == snapshot.channel && snapshot.private);
        let star = if locked { "*" } else { "" };
        let dots = "·".repeat((*count).min(3));
        let (number, marks) = match cell {
            9.. => (format!(" {channel:02} "), format!("{:<4} ", dots + star)),
            5.. => (format!(" {channel:02}"), format!("{star:<1} ")),
            4 => (format!("{channel:02}"), format!("{star:<1} ")),
            _ => (format!("{channel:02}"), " ".to_owned()),
        };
        if id == snapshot.channel {
            let chip = palette.tag(Ink::Lcd, Ink::LcdText);
            spans.push(Span::styled(number, chip));
            spans.push(Span::styled(marks, chip));
        } else {
            spans.push(Span::styled(number, palette.fg(Ink::Text)));
            spans.push(Span::styled(marks, palette.fg(Ink::Muted)));
        }
    }
    let legend = "· person  * passphrase";
    let used = cell * 10;
    let room = width.saturating_sub(used);
    if full && usize::from(room) >= legend.chars().count() + 2 {
        let pad = usize::from(room) - legend.chars().count();
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(legend, palette.fg(Ink::Muted)));
    }
    Line::from(spans)
}

fn render_channels(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    if area.height == 0 {
        return;
    }
    let inner = if area.height >= 3 {
        let block = boxed(app.palette, "Channel".to_owned());
        let inner = block.inner(area);
        f.render_widget(block, area);
        inner
    } else {
        area
    };
    f.render_widget(
        Paragraph::new(channel_row(app, snapshot, inner.width)),
        inner,
    );
}

fn render_status(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    let palette = app.palette;
    let shown = status(app.transmitting, snapshot);
    let (tag, tag_style) = match shown.air {
        Air::Transmitting => (" TX ", palette.tag(Ink::Signal, Ink::LcdText)),
        Air::Receiving => (" RX ", palette.tag(Ink::Receive, Ink::LcdText)),
        Air::Standby => (" STANDBY ", palette.tag(Ink::Raised, Ink::Text)),
    };
    let line_style = match shown.air {
        _ if shown.warning => palette.fg(Ink::Caution),
        Air::Transmitting => palette.strong(Ink::Signal),
        Air::Receiving => palette.fg(Ink::Receive),
        Air::Standby => palette.fg(Ink::Text),
    };
    let left = Line::from(vec![
        Span::styled(
            format!(" CH {} ", two(snapshot.channel)),
            palette.tag(Ink::Lcd, Ink::LcdText),
        ),
        Span::raw(" "),
        Span::styled(tag, tag_style),
        Span::raw(" "),
        Span::styled(shown.line, line_style),
    ]);
    let muted = palette.fg(Ink::Muted);
    let mut facts = vec![
        Span::styled(if snapshot.private { "locked" } else { "open" }, muted),
        Span::styled(format!(" · buffer {} ms", snapshot.buffer_ms), muted),
        Span::styled(format!(" · vol {:.0}%", snapshot.volume * 100.0), muted),
    ];
    if snapshot.muted {
        facts.push(Span::styled(" · ", muted));
        facts.push(Span::styled("muted", palette.strong(Ink::Caution)));
    }
    let right = Line::from(facts);
    let fits = left.width() + 2 + right.width() <= usize::from(area.width);
    if fits {
        let width = u16::try_from(right.width()).unwrap_or(u16::MAX);
        let [left_area, right_area] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(width)]).areas(area);
        f.render_widget(Paragraph::new(left), left_area);
        f.render_widget(Paragraph::new(right), right_area);
    } else {
        f.render_widget(Paragraph::new(left), area);
    }
}

/// A peak level as a meter fill, on a -60 to 0 dB scale.
fn meter(peak: f32) -> f64 {
    if peak <= 0.001 {
        return 0.0;
    }
    f64::from((20.0 * peak.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// A small equaliser next to whoever is talking, from the speaker level.
fn level_bars(peak: f32) -> String {
    const STEPS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let level = meter(peak);
    [0.4, 0.7, 1.0, 0.7, 0.4]
        .iter()
        .map(|shape| {
            let step = (shape * level * 8.0).round().clamp(1.0, 8.0) as usize;
            STEPS.get(step).copied().unwrap_or('▁')
        })
        .collect()
}

fn here_line(app: &App, peer: &PeerInfo, name_width: usize, speaker: f32) -> Line<'static> {
    let palette = app.palette;
    let muted = palette.fg(Ink::Muted);
    let (marker, marker_style) = if peer.talking {
        ("▶", palette.fg(Ink::Receive))
    } else if peer.mismatch {
        ("!", palette.strong(Ink::Caution))
    } else {
        ("·", muted)
    };
    let mut name_style = palette.fg(if peer.talking {
        Ink::Receive
    } else {
        Ink::Text
    });
    if app.picked == Some(peer.id) {
        name_style = name_style.add_modifier(Modifier::REVERSED);
    }
    let mut spans = vec![
        Span::styled(marker, marker_style),
        Span::raw(" "),
        Span::styled(format!("{:<name_width$}", peer_name(peer)), name_style),
        Span::raw("  "),
    ];
    if peer.talking {
        spans.push(Span::styled(
            format!("{} talking", level_bars(speaker)),
            palette.fg(Ink::Receive),
        ));
    } else if peer.mismatch {
        spans.push(Span::styled("wrong passphrase", palette.fg(Ink::Caution)));
    } else {
        spans.push(Span::styled("idle", muted));
    }
    if peer.muted {
        spans.push(Span::styled(" · muted", muted));
    }
    if peer.nearby {
        spans.push(Span::styled(" · in the room", muted));
    }
    Line::from(spans)
}

fn elsewhere_line(app: &App, peer: &PeerInfo, name_width: usize) -> Line<'static> {
    let palette = app.palette;
    let mut name_style = palette.fg(Ink::Text);
    if app.picked == Some(peer.id) {
        name_style = name_style.add_modifier(Modifier::REVERSED);
    }
    let mut spans = vec![
        Span::styled(format!("{:<name_width$}", peer_name(peer)), name_style),
        Span::styled(
            format!("  ch {}", two(peer.channel)),
            palette.fg(Ink::Muted),
        ),
    ];
    if peer.muted {
        spans.push(Span::styled(" · muted", palette.fg(Ink::Muted)));
    }
    Line::from(spans)
}

fn name_width(peers: &[&PeerInfo]) -> usize {
    peers
        .iter()
        .map(|peer| peer_name(peer).chars().count())
        .max()
        .unwrap_or(0)
        .min(20)
}

fn render_people(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    if area.height == 0 {
        return;
    }
    let palette = app.palette;
    let (mine, others) = split_by_channel(snapshot);
    let (here_area, others_area) = if area.width >= SIDE_BY_SIDE {
        let [here, others] = Layout::horizontal([Constraint::Fill(3), Constraint::Fill(2)])
            .spacing(1)
            .areas(area);
        (here, Some(others))
    } else {
        (area, None)
    };

    let width = name_width(&mine);
    let lines: Vec<Line> = if mine.is_empty() {
        vec![Line::styled("Nobody else here yet", palette.fg(Ink::Muted))]
    } else {
        mine.iter()
            .map(|peer| here_line(app, peer, width, snapshot.speaker.peak))
            .collect()
    };
    let title = format!("On channel {} ({})", two(snapshot.channel), mine.len());
    f.render_widget(
        Paragraph::new(lines).block(boxed(palette, title)),
        here_area,
    );

    if let Some(others_area) = others_area {
        let width = name_width(&others);
        let lines: Vec<Line> = if others.is_empty() {
            vec![Line::styled(
                "Nobody on other channels",
                palette.fg(Ink::Muted),
            )]
        } else {
            others
                .iter()
                .map(|peer| elsewhere_line(app, peer, width))
                .collect()
        };
        f.render_widget(
            Paragraph::new(lines).block(boxed(palette, "Other channels".to_owned())),
            others_area,
        );
    }
}

/// A device as the engine describes it, without the stream format after it.
fn without_format(description: &str) -> &str {
    match description.rfind(" (") {
        Some(at) if description.ends_with(')') => &description[..at],
        _ => description,
    }
}

fn render_mic(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    if area.height == 0 {
        return;
    }
    let palette = app.palette;
    let gauge = (area.width / 3).clamp(8, 32);
    let lit = ((meter(snapshot.mic.peak) * f64::from(gauge)).round() as u16).min(gauge);
    let mut spans = vec![
        Span::styled("MIC ", palette.fg(Ink::Muted)),
        Span::styled("█".repeat(usize::from(lit)), palette.fg(Ink::Lcd)),
        Span::styled("░".repeat(usize::from(gauge - lit)), palette.fg(Ink::Line)),
        Span::raw("  "),
    ];
    match &app.mic {
        Some(device) => spans.push(Span::styled(
            without_format(device).to_owned(),
            palette.fg(Ink::Text),
        )),
        None => spans.push(Span::styled("not running yet", palette.fg(Ink::Muted))),
    }
    let advice = match snapshot.mic_advice {
        MicAdvice::Fine => None,
        MicAdvice::TooQuiet => Some("  too quiet"),
        MicAdvice::Clipping => Some("  too loud"),
    };
    if let Some(advice) = advice {
        spans.push(Span::styled(advice, palette.strong(Ink::Caution)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Rows at most `width` cells wide, broken between words where it can.
fn word_wrapped(text: &str, width: usize) -> Vec<String> {
    let fits = |row: &str| Span::raw(row).width() <= width;
    let mut rows = Vec::new();
    let mut row = String::new();
    for word in text.split_whitespace() {
        let joined = if row.is_empty() {
            word.to_owned()
        } else {
            format!("{row} {word}")
        };
        if fits(&joined) {
            row = joined;
            continue;
        }
        if !row.is_empty() {
            rows.push(std::mem::take(&mut row));
        }
        for c in word.chars() {
            row.push(c);
            if !fits(&row) && row.chars().count() > 1 {
                row.pop();
                rows.push(std::mem::replace(&mut row, c.to_string()));
            }
        }
    }
    rows.push(row);
    rows
}

/// A log line in its rows, the time in front of the first.
fn log_rows(palette: Palette, logged: &Logged, width: usize) -> Vec<Line<'static>> {
    let style = match logged.tone {
        Tone::Plain => palette.fg(Ink::Text),
        Tone::Heard => palette.fg(Ink::Receive),
        Tone::Caution => palette.fg(Ink::Caution),
        Tone::OnAir => palette.fg(Ink::Signal),
    };
    // Without colour a warning still needs to look like one.
    let text = match (palette.colors(), logged.tone) {
        (Colors::Off, Tone::Caution) => format!("! {}", logged.text),
        _ => logged.text.clone(),
    };
    word_wrapped(&text, width.saturating_sub(TIME_WIDTH).max(1))
        .into_iter()
        .enumerate()
        .map(|(row, part)| {
            let lead = if row == 0 {
                Span::styled(format!("{}  ", logged.time), palette.fg(Ink::Muted))
            } else {
                Span::raw(" ".repeat(TIME_WIDTH))
            };
            Line::from(vec![lead, Span::styled(part, style)])
        })
        .collect()
}

fn render_log(f: &mut Frame, area: Rect, app: &App) {
    if area.height == 0 {
        return;
    }
    let block = boxed(app.palette, "Log".to_owned());
    let inner = block.inner(area);
    let height = usize::from(inner.height);
    let mut rows: Vec<Line> = Vec::new();
    for logged in app.log.lines.iter().rev() {
        let mut chunk = log_rows(app.palette, logged, usize::from(inner.width));
        chunk.append(&mut rows);
        rows = chunk;
        if rows.len() >= height {
            break;
        }
    }
    let skip = rows.len().saturating_sub(height);
    let rows: Vec<Line> = rows.into_iter().skip(skip).collect();
    f.render_widget(Paragraph::new(rows).block(block), area);
}

fn render_captions(f: &mut Frame, area: Rect, palette: Palette, captions: &VecDeque<Shown>) {
    if area.height == 0 {
        return;
    }
    let block = boxed(palette, "Captions, Pidgin into English".to_owned());
    let inner = block.inner(area);
    let width = usize::from(inner.width);
    let height = usize::from(inner.height);
    let mut rows: Vec<Line> = Vec::new();
    for caption in captions.iter().rev() {
        let mut chunk = vec![Line::styled(
            format!("{} · {:.1} s", caption.name, caption.took.as_secs_f32()),
            palette.fg(Ink::Receive),
        )];
        for (text, style) in [
            (caption.english.as_str(), palette.fg(Ink::Text)),
            (caption.said.as_str(), palette.fg(Ink::Muted)),
        ] {
            chunk.extend(
                word_wrapped(text, width)
                    .into_iter()
                    .map(|row| Line::styled(row, style)),
            );
        }
        chunk.append(&mut rows);
        rows = chunk;
        if rows.len() >= height {
            break;
        }
    }
    let skip = rows.len().saturating_sub(height);
    let rows: Vec<Line> = rows.into_iter().skip(skip).collect();
    f.render_widget(Paragraph::new(rows).block(block), area);
}

/// The talk bar: the key, what it does now, and how to stop.
fn talk_line(app: &App) -> Line<'static> {
    let palette = app.palette;
    let on_air = app.transmitting;
    let (chip, action, action_style) = if on_air {
        (
            palette.tag(Ink::Signal, Ink::LcdText),
            "ON AIR",
            palette.strong(Ink::Signal),
        )
    } else {
        let action = match app.mode {
            PttMode::Toggle => "START TALKING",
            PttMode::Hold | PttMode::HoldWithTimeout { .. } => "HOLD TO TALK",
        };
        (
            palette.tag(Ink::Lcd, Ink::LcdText),
            action,
            palette.strong(Ink::Text),
        )
    };
    let hint = match (on_air, app.mode) {
        (true, PttMode::Toggle) => "press SPACE again to stop",
        (true, _) => "let go of SPACE to stop",
        (false, PttMode::Toggle) => "toggle mode: press again to stop",
        (false, PttMode::Hold) => "hold mode: let go to stop",
        (false, PttMode::HoldWithTimeout { .. }) => {
            "hold mode: keep holding, the release is guessed"
        }
    };
    Line::from(vec![
        Span::raw(" "),
        Span::styled(" SPACE ", chip),
        Span::raw("  "),
        Span::styled(action, action_style),
        Span::raw("  "),
        Span::styled(hint, palette.fg(Ink::Muted)),
    ])
}

fn render_talk(f: &mut Frame, area: Rect, app: &App) {
    if area.height == 0 {
        return;
    }
    f.render_widget(Block::new().style(app.palette.raised()), area);
    let row = Rect {
        y: area.y + area.height / 2,
        height: 1,
        ..area
    };
    f.render_widget(Paragraph::new(talk_line(app)), row);
}

fn render_keys(f: &mut Frame, area: Rect, palette: Palette) {
    let mut spans = Vec::new();
    for (at, (keys, what)) in LEGEND.iter().enumerate() {
        if at > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(*keys, palette.strong(Ink::Text)));
        spans.push(Span::styled(format!(" {what}"), palette.fg(Ink::Muted)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use takkie_core::ChannelId;
    use takkie_core::dsp::Level;
    use takkie_core::voice::Strength;
    use takkie_engine::{EngineStats, PeerInfo};
    use takkie_speech::{Caption, SpeechError};

    use super::*;

    fn kitchen() -> PeerInfo {
        PeerInfo {
            id: PeerId::new(7),
            name: "Kitchen".into(),
            channel: ChannelId::try_from(2).unwrap(),
            addr: SocketAddr::from(([192, 168, 1, 5], 40_000)),
            talking: false,
            last_seen: Instant::now(),
            mismatch: false,
            muted: false,
            nearby: false,
        }
    }

    fn peer(id: u64, name: &str, channel: u8, talking: bool) -> PeerInfo {
        PeerInfo {
            id: PeerId::new(id),
            name: name.into(),
            channel: ChannelId::try_from(channel).unwrap(),
            talking,
            ..kitchen()
        }
    }

    fn channel(n: u8) -> ChannelId {
        ChannelId::try_from(n).unwrap()
    }

    #[test]
    fn every_key_maps_to_its_action() {
        use KeyEventKind::{Press, Release};
        let press = |c| key_action(KeyCode::Char(c), Press);
        assert_eq!(press('?'), Some(Key::Help));
        assert_eq!(press('m'), Some(Key::Mute));
        assert_eq!(press('+'), Some(Key::Volume(1)));
        assert_eq!(press('='), Some(Key::Volume(1)));
        assert_eq!(press('-'), Some(Key::Volume(-1)));
        assert_eq!(press('D'), Some(Key::Devices));
        assert_eq!(press('p'), Some(Key::Passphrase));
        assert_eq!(press('x'), Some(Key::MutePeer));
        assert_eq!(press('B'), Some(Key::Beeps));
        assert_eq!(press('n'), Some(Key::Noise));
        assert_eq!(press('L'), Some(Key::AutoLevel));
        assert_eq!(press('c'), Some(Key::Clarity));
        assert_eq!(press('R'), Some(Key::Room));
        assert_eq!(key_action(KeyCode::Up, Press), Some(Key::Pick(-1)));
        assert_eq!(key_action(KeyCode::Down, Press), Some(Key::Pick(1)));
        assert_eq!(key_action(KeyCode::Down, Release), None);
        assert_eq!(press('1'), Some(Key::Channel(channel(1))));
        assert_eq!(press('9'), Some(Key::Channel(channel(9))));
        assert_eq!(press('0'), Some(Key::Channel(channel(10))));
        assert_eq!(key_action(KeyCode::Char('m'), Release), None);
    }

    #[test]
    fn volume_moves_in_ten_percent_steps_within_limits() {
        assert!((stepped(1.0, 1) - 1.1).abs() < 1e-6);
        assert!((stepped(1.0, -1) - 0.9).abs() < 1e-6);
        assert_eq!(stepped(2.0, 1), 2.0);
        assert_eq!(stepped(0.0, -1), 0.0);
        assert!((stepped(0.30000004, 1) - 0.4).abs() < 1e-6);
    }

    fn sized(app: &App, snapshot: &EngineSnapshot, width: u16, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| ui(f, app, snapshot)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let row: String = (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect();
                format!("{}\n", row.trim_end())
            })
            .collect()
    }

    fn screen(app: &App, snapshot: &EngineSnapshot) -> String {
        sized(app, snapshot, 100, 24)
    }

    fn talking_peers() -> EngineSnapshot {
        let mut state = snapshot(vec![
            peer(1, "Bedroom", 2, true),
            peer(2, "Office", 5, false),
            peer(3, "", 2, false),
        ]);
        state.buffer_ms = 48;
        state.speaker.peak = 0.3;
        state
    }

    #[test]
    fn captions_wrap_between_words() {
        assert_eq!(
            word_wrapped("Carry the chairs to the back", 10),
            ["Carry the", "chairs to", "the back"]
        );
        assert_eq!(word_wrapped("abcdefghijkl", 5), ["abcde", "fghij", "kl"]);
        assert_eq!(word_wrapped("go abcdefgh", 5), ["go", "abcde", "fgh"]);
        assert_eq!(word_wrapped("", 5), [""]);
    }

    fn logged(text: &str, tone: Tone) -> Logged {
        Logged {
            time: "14:02:09".into(),
            text: text.into(),
            tone,
        }
    }

    #[test]
    fn a_long_log_line_wraps_under_its_text() {
        let line = logged("dock-tablet is using a different passphrase", Tone::Caution);
        let rows: Vec<String> = log_rows(Palette::new(Colors::True), &line, 32)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            rows,
            [
                "14:02:09  dock-tablet is using a",
                "          different passphrase",
            ]
        );
    }

    #[test]
    fn without_colour_a_warning_in_the_log_is_marked() {
        let warning = logged("output lost, retrying", Tone::Caution);
        let plain = logged("found Bedroom on channel 02", Tone::Plain);
        let off = Palette::new(Colors::Off);
        assert_eq!(
            log_rows(off, &warning, 80)[0].to_string(),
            "14:02:09  ! output lost, retrying"
        );
        assert_eq!(
            log_rows(off, &plain, 80)[0].to_string(),
            "14:02:09  found Bedroom on channel 02"
        );
        let colour = Palette::new(Colors::Sixteen);
        assert_eq!(
            log_rows(colour, &warning, 80)[0].to_string(),
            "14:02:09  output lost, retrying"
        );
    }

    #[test]
    fn screen_with_nobody_around() {
        insta::assert_snapshot!(screen(&app(), &snapshot(Vec::new())));
    }

    #[test]
    fn screen_with_peers_and_one_talking() {
        let mut app = app();
        app.mode = PttMode::Hold;
        app.releases = KeyReleases::Native;
        app.log
            .push_at("12:00:01", Tone::Plain, "found Bedroom on channel 02");
        app.log
            .push_at("12:00:05", Tone::Heard, "Bedroom started talking");
        insta::assert_snapshot!(screen(&app, &talking_peers()));
    }

    #[test]
    fn screen_while_transmitting_with_an_error_in_the_log() {
        let mut app = app();
        app.mode = PttMode::Hold;
        app.releases = KeyReleases::Native;
        app.transmitting = true;
        app.mic = Some("Headset Microphone (48000 Hz)".into());
        app.log
            .push_at("12:00:07", Tone::Caution, "speaker lost, retrying");
        app.log.push_at(
            "12:00:08",
            Tone::Caution,
            "error: mic stopped device=Headset",
        );
        let mut state = talking_peers();
        state.mic.peak = 0.5;
        state.volume = 0.7;
        state.muted = true;
        insta::assert_snapshot!(screen(&app, &state));
    }

    #[test]
    fn screen_with_a_picked_peer_and_a_muted_one() {
        let mut app = app();
        app.picked = Some(PeerId::new(3));
        let mut state = talking_peers();
        state.peers[0].muted = true;
        insta::assert_snapshot!(screen(&app, &state));
    }

    fn said(sender: u64, said: &str, english: &str, took_ms: u64) -> CaptionEvent {
        CaptionEvent::Caption(Caption {
            sender: PeerId::new(sender),
            said: said.into(),
            english: english.into(),
            spoke_for: Duration::from_secs(3),
            took: Duration::from_millis(took_ms),
        })
    }

    #[test]
    fn screen_with_captions() {
        let mut app = app();
        app.mode = PttMode::Hold;
        app.show_captions();
        app.log
            .push_at("12:00:02", Tone::Plain, "Captions on: Pidgin into English");
        let state = talking_peers();
        app.caption(
            said(
                1,
                "Wetin you dey do for there?",
                "What are you doing there?",
                3400,
            ),
            &state,
        );
        app.caption(
            said(
                2,
                "Make una carry di chair go back, di meeting don start for inside",
                "Carry the chairs to the back, the meeting has started inside",
                5100,
            ),
            &state,
        );
        insta::assert_snapshot!(screen(&app, &state));
    }

    #[test]
    fn only_the_newest_captions_are_kept() {
        let mut app = app();
        let state = talking_peers();
        for n in 0..MAX_CAPTIONS + 5 {
            app.caption(said(1, &format!("{n}"), &format!("{n}"), 1000), &state);
        }
        let kept = app.captions.as_ref().unwrap();
        assert_eq!(kept.len(), MAX_CAPTIONS);
        assert_eq!(kept.front().unwrap().said, "5");
        assert_eq!(kept.back().unwrap().name, "Bedroom");
    }

    #[test]
    fn a_failed_caption_says_why_in_the_log() {
        let mut app = app();
        let state = talking_peers();
        app.caption(
            CaptionEvent::Failed {
                sender: PeerId::new(2),
                error: SpeechError::Transcribe("timed out".into()),
            },
            &state,
        );
        let line = app.log.lines.back().unwrap();
        assert_eq!(
            line.text,
            "No caption for Office: speech to text failed: timed out"
        );
        assert_eq!(line.tone, Tone::Caution);
        assert!(app.captions.as_ref().is_none_or(VecDeque::is_empty));
    }

    #[test]
    fn up_and_down_walk_the_list_in_screen_order_and_wrap() {
        let state = talking_peers();
        let peers = ordered(&state.peers, channel(2));
        let ids = |n| Some(PeerId::new(n));
        assert_eq!(picked(&peers, None, 1), ids(1));
        assert_eq!(picked(&peers, ids(1), 1), ids(3));
        assert_eq!(picked(&peers, ids(3), 1), ids(2));
        assert_eq!(picked(&peers, ids(2), 1), ids(1));
        assert_eq!(picked(&peers, None, -1), ids(2));
        assert_eq!(picked(&peers, ids(1), -1), ids(2));
        assert_eq!(picked(&peers, ids(99), 1), ids(1));
        assert_eq!(picked(&[], ids(1), 1), None);
    }

    #[test]
    fn a_peer_row_says_talking_idle_or_wrong_passphrase() {
        let app = app();
        let mut talking = peer(1, "mira-laptop", 2, true);
        talking.muted = true;
        assert_eq!(
            here_line(&app, &talking, 11, 1.0).to_string(),
            "▶ mira-laptop  ▃▆█▆▃ talking · muted"
        );
        let mut near = peer(9, "", 2, false);
        near.nearby = true;
        assert_eq!(
            here_line(&app, &near, 16, 0.0).to_string(),
            format!("· {}  idle · in the room", PeerId::new(9))
        );
        let mut stranger = peer(5, "dock-tablet", 2, false);
        stranger.mismatch = true;
        assert_eq!(
            here_line(&app, &stranger, 11, 0.0).to_string(),
            "! dock-tablet  wrong passphrase"
        );
        assert_eq!(
            elsewhere_line(&app, &peer(4, "field-phone", 7, false), 11).to_string(),
            "field-phone  ch 07"
        );
    }

    #[test]
    fn the_talking_bars_follow_the_speaker_level() {
        assert_eq!(level_bars(0.0), "▁▁▁▁▁");
        assert_eq!(level_bars(1.0), "▃▆█▆▃");
    }

    #[test]
    fn screen_with_the_help_popup() {
        let mut app = app();
        app.help = true;
        insta::assert_snapshot!(screen(&app, &talking_peers()));
    }

    fn app() -> App {
        App::new("192.168.1.2".into(), 5000, PttChoice::Auto)
    }

    #[test]
    fn the_help_popup_lists_every_binding_and_the_settings_now() {
        let mut app = app();
        let mut state = snapshot(Vec::new());
        assert!(!screen(&app, &state).contains("any key closes"));
        app.help = true;
        let shown = screen(&app, &state);
        for (keys, what) in BINDINGS {
            assert!(shown.contains(keys), "help is missing {keys}");
            assert!(shown.contains(what), "help is missing: {what}");
        }
        assert!(
            shown.contains("on or off (when talk starts and ends) (now off)"),
            "{shown}"
        );
        assert!(
            shown.contains("off, normal or strong (now normal)"),
            "{shown}"
        );
        state.noise_suppression = Strength::Strong;
        state.auto_level = false;
        state.beeps = true;
        let shown = screen(&app, &state);
        assert!(
            shown.contains("off, normal or strong (now strong)"),
            "{shown}"
        );
        assert!(shown.contains("loud voice, on or off (now off)"), "{shown}");
        assert!(
            shown.contains("(when talk starts and ends) (now on)"),
            "{shown}"
        );
    }

    #[test]
    fn volume_mute_and_the_lock_show_on_the_status_line() {
        let mut state = snapshot(Vec::new());
        let shown = screen(&app(), &state);
        assert!(shown.contains("open · buffer 0 ms · vol 100%"), "{shown}");
        assert!(!shown.contains("muted"));
        state.volume = 0.7;
        state.muted = true;
        state.private = true;
        let shown = screen(&app(), &state);
        assert!(
            shown.contains("locked · buffer 0 ms · vol 70% · muted"),
            "{shown}"
        );
    }

    #[test]
    fn the_mic_line_names_the_device_and_warns() {
        let mut app = app();
        let mut state = snapshot(Vec::new());
        assert!(screen(&app, &state).contains("MIC "));
        assert!(screen(&app, &state).contains("not running yet"));
        app.mic = Some("Built-in Microphone (48000 Hz)".into());
        state.mic_advice = MicAdvice::Clipping;
        let shown = screen(&app, &state);
        assert!(shown.contains("Built-in Microphone  too loud"), "{shown}");
        assert!(!shown.contains("48000"));
    }

    #[test]
    fn device_events_are_remembered_for_the_d_key() {
        let mut app = app();
        app.remember_device(&EngineEvent::DeviceStarted {
            direction: Device::Input,
            description: "Headset (48000 Hz)".into(),
        });
        app.remember_device(&EngineEvent::DeviceLost(Device::Output));
        assert_eq!(app.mic.as_deref(), Some("Headset (48000 Hz)"));
        assert_eq!(app.speaker.as_deref(), Some("lost, retrying"));
        assert_eq!(without_format("Headset (48000 Hz)"), "Headset");
        assert_eq!(without_format("USB (2) Mic"), "USB (2) Mic");
    }

    #[test]
    fn the_status_line_is_worded_like_the_app() {
        let line = |transmitting, state: &EngineSnapshot| {
            let shown = status(transmitting, state);
            (shown.air, shown.line, shown.warning)
        };
        assert_eq!(
            line(false, &snapshot(Vec::new())),
            (Air::Standby, "Nobody else here yet".to_owned(), false)
        );
        let quiet = snapshot(vec![peer(1, "Bedroom", 2, false)]);
        assert_eq!(
            line(false, &quiet),
            (Air::Standby, "Channel 2 is free".to_owned(), false)
        );
        assert_eq!(
            line(true, &quiet),
            (
                Air::Transmitting,
                "You are talking on channel 2".to_owned(),
                false
            )
        );

        let one = snapshot(vec![
            peer(1, "Bedroom", 2, true),
            peer(2, "Office", 5, true),
        ]);
        assert_eq!(
            line(false, &one),
            (Air::Receiving, "Bedroom is talking".to_owned(), false)
        );
        assert_eq!(
            line(true, &one),
            (
                Air::Transmitting,
                "You and Bedroom are talking".to_owned(),
                false
            )
        );

        let many = snapshot(vec![
            peer(1, "Bedroom", 2, true),
            peer(3, "Attic", 2, true),
            peer(4, "", 2, true),
        ]);
        assert_eq!(line(false, &many).1, "Attic and 2 more are talking");

        let mut loud = quiet.clone();
        loud.mic_advice = MicAdvice::Clipping;
        assert_eq!(
            line(true, &loud),
            (
                Air::Transmitting,
                "Microphone too loud: move back a little".to_owned(),
                true
            )
        );
    }

    #[test]
    fn a_wrong_passphrase_is_marked_and_explained() {
        let mut stranger = peer(5, "Garage", 2, false);
        stranger.mismatch = true;
        let state = snapshot(vec![stranger.clone()]);
        assert_eq!(
            status(false, &state),
            Status {
                air: Air::Standby,
                line: "Garage uses a different passphrase".into(),
                warning: true,
            }
        );
        assert_eq!(
            describe(&EngineEvent::WrongPassphrase(stranger.id), &state),
            (
                Tone::Caution,
                "Garage is using a different passphrase, you can't hear each other".into()
            )
        );
    }

    fn typed(text: &str) -> SecretInput {
        let mut input = SecretInput::new();
        for c in text.chars() {
            assert_eq!(input.key(KeyCode::Char(c)), Typed::More);
        }
        input
    }

    #[test]
    fn a_typed_passphrase_is_masked_edited_and_handed_over() {
        let mut input = typed("hunter2");
        assert_eq!(input.masked(), "•••••••");
        input.key(KeyCode::Backspace);
        assert_eq!(input.masked(), "••••••");
        assert_eq!(input.key(KeyCode::Enter), Typed::Done);
        assert_eq!(input.finish().unwrap().expose_secret(), "hunter");
        assert_eq!(SecretInput::new().key(KeyCode::Esc), Typed::Cancelled);
        assert!(SecretInput::new().finish().is_none());
    }

    #[test]
    fn a_passphrase_stops_at_its_limit_without_growing_the_buffer() {
        let input = typed(&"é".repeat(MAX_SECRET + 20));
        assert_eq!(input.len(), MAX_SECRET);
        assert!(input.text.capacity() >= MAX_SECRET * 4);
        assert_eq!(input.text.len(), MAX_SECRET * 2);
    }

    #[test]
    fn the_passphrase_popup_never_shows_what_was_typed() {
        let mut app = app();
        app.input = Some(typed("correct horse"));
        let shown = screen(&app, &snapshot(Vec::new()));
        assert!(shown.contains("•••••••••••••"));
        assert!(!shown.contains("correct"));
        assert!(!shown.contains("horse"));
        insta::assert_snapshot!(shown);
    }

    #[test]
    fn the_channel_row_marks_people_and_passphrases() {
        let mut app = app();
        app.remember(
            channel(5),
            Passphrase::new("a few random words".into()).unwrap(),
        );
        let mut state = snapshot(vec![
            peer(1, "a", 2, false),
            peer(2, "b", 2, false),
            peer(3, "c", 7, false),
            peer(4, "d", 7, false),
            peer(5, "e", 7, false),
            peer(6, "f", 7, false),
        ]);
        state.private = true;
        let wide = channel_row(&app, &state, 120).to_string();
        assert!(wide.starts_with(" 01       02 ··*   03"), "{wide}");
        assert!(wide.contains(" 05 *    "), "{wide}");
        assert!(wide.contains(" 07 ···  "), "{wide}");
        assert!(wide.ends_with("· person  * passphrase"), "{wide}");
        assert!(
            !channel_row(&app, &state, 100)
                .to_string()
                .contains("person")
        );
        let narrow = channel_row(&app, &state, 40).to_string();
        assert_eq!(narrow, "01  02* 03  04  05* 06  07  08  09  10  ");
    }

    #[test]
    fn the_talk_bar_and_the_bottom_line_say_how_space_works() {
        let mut app = app();
        app.mode = PttMode::Toggle;
        assert_eq!(
            talk_line(&app).to_string(),
            "  SPACE   START TALKING  toggle mode: press again to stop"
        );
        app.transmitting = true;
        assert_eq!(
            talk_line(&app).to_string(),
            "  SPACE   ON AIR  press SPACE again to stop"
        );
        app.mode = PttMode::Hold;
        assert_eq!(
            talk_line(&app).to_string(),
            "  SPACE   ON AIR  let go of SPACE to stop"
        );
        app.transmitting = false;
        assert!(
            talk_line(&app)
                .to_string()
                .contains("HOLD TO TALK  hold mode")
        );
        assert_eq!(
            mode_line(PttMode::Toggle, KeyReleases::Missing),
            "PTT: toggle (this terminal does not report key release) · T switches"
        );
        assert_eq!(
            mode_line(PttMode::Hold, KeyReleases::Native),
            "PTT: hold (Windows reports key release) · T switches"
        );
    }

    #[test]
    fn short_and_narrow_terminals_keep_the_channel_the_talker_and_the_talk_state() {
        let state = talking_peers();
        for (width, height) in [(40, 2), (40, 6), (30, 12), (100, 3)] {
            let shown = sized(&app(), &state, width, height);
            assert!(shown.contains("CH 02"), "{width}x{height}:\n{shown}");
            assert!(shown.contains("Bedroom is"), "{width}x{height}:\n{shown}");
            assert!(shown.contains("SPACE"), "{width}x{height}:\n{shown}");
        }
        let narrow = sized(&app(), &state, 50, 24);
        assert!(narrow.contains("On channel 02 (2)"), "{narrow}");
        assert!(!narrow.contains("Other channels"), "{narrow}");
        let header = sized(&app(), &state, 40, 6);
        assert!(header.starts_with(" TAKKIE  studio-pc"), "{header}");
        assert!(!header.contains("192.168"), "{header}");
        assert!(
            header
                .lines()
                .next()
                .is_some_and(|row| row.ends_with("TX ■  RX ■"))
        );
    }

    #[test]
    fn rows_go_to_the_status_and_talk_bar_first_and_the_log_last() {
        let tiny = Plan::new(2, 4);
        assert_eq!(
            tiny,
            Plan {
                status: 1,
                talk: 1,
                ..Plan::default()
            }
        );
        let full = Plan::new(24, 4);
        assert_eq!(
            full,
            Plan {
                header: 1,
                channels: 3,
                status: 1,
                people: 4,
                mic: 1,
                log: 9,
                talk: 3,
                keys: 1,
                mode: 1,
            }
        );
        let tall = Plan::new(60, 4);
        assert_eq!(tall.people, 4);
        assert_eq!(tall.log, 45);
    }

    #[test]
    fn meters_use_a_decibel_scale() {
        assert_eq!(meter(0.0), 0.0);
        assert_eq!(meter(0.0005), 0.0);
        assert!((meter(1.0) - 1.0).abs() < 1e-6);
        assert!((meter(0.1) - 2.0 / 3.0).abs() < 1e-3);
        assert!((meter(0.01) - 1.0 / 3.0).abs() < 1e-3);
        assert_eq!(meter(4.0), 1.0);
    }

    #[test]
    fn our_channel_comes_first_then_names() {
        let peers = [
            peer(1, "zed", 2, false),
            peer(2, "Amy", 5, false),
            peer(4, "", 2, false),
            peer(3, "bob", 2, false),
        ];
        let names: Vec<&str> = ordered(&peers, channel(2))
            .iter()
            .map(|peer| peer.name.as_str())
            .collect();
        assert_eq!(names, ["bob", "zed", "", "Amy"]);
    }

    fn snapshot(peers: Vec<PeerInfo>) -> EngineSnapshot {
        EngineSnapshot {
            id: PeerId::new(1),
            name: "studio-pc".into(),
            channel: channel(2),
            private: false,
            transmitting: false,
            muted: false,
            half_duplex: true,
            beeps: false,
            noise_suppression: Strength::Normal,
            auto_level: true,
            clarity: Strength::Normal,
            mic_advice: MicAdvice::Fine,
            mute_nearby: true,
            volume: 1.0,
            mic: Level::default(),
            speaker: Level::default(),
            buffer_ms: 0,
            peers,
            stats: EngineStats::default(),
        }
    }

    #[test]
    fn windows_always_reports_releases_and_others_need_the_protocol() {
        assert_eq!(KeyReleases::detect(true, Ok(false)), KeyReleases::Native);
        assert_eq!(KeyReleases::detect(false, Ok(true)), KeyReleases::Enhanced);
        assert_eq!(KeyReleases::detect(false, Ok(false)), KeyReleases::Missing);
        let no_answer = Err(io::Error::other("no reply"));
        assert_eq!(KeyReleases::detect(false, no_answer), KeyReleases::Missing);
        assert!(KeyReleases::Native.reported());
        assert!(!KeyReleases::Missing.reported());
    }

    #[test]
    fn only_space_cares_about_releases() {
        use KeyEventKind::{Press, Release, Repeat};
        let space = |kind| key_action(KeyCode::Char(' '), kind);
        assert_eq!(space(Press), Some(Key::Space(PttInput::Press)));
        assert_eq!(space(Repeat), Some(Key::Space(PttInput::Repeat)));
        assert_eq!(space(Release), Some(Key::Space(PttInput::Release)));
        assert_eq!(key_action(KeyCode::Char('q'), Press), Some(Key::Quit));
        assert_eq!(key_action(KeyCode::Esc, Press), Some(Key::Quit));
        assert_eq!(key_action(KeyCode::Char('T'), Press), Some(Key::SwitchMode));
        assert_eq!(key_action(KeyCode::Char('q'), Release), None);
        assert_eq!(key_action(KeyCode::Char('t'), Release), None);
        assert_eq!(key_action(KeyCode::Char('z'), Press), None);
    }

    #[test]
    fn auto_holds_where_releases_arrive_and_toggles_elsewhere() {
        use KeyReleases::{Enhanced, Missing, Native};
        let guess = PttMode::HoldWithTimeout {
            timeout: RELEASE_GUESS,
        };
        assert_eq!(ptt_mode(PttChoice::Auto, Native), PttMode::Hold);
        assert_eq!(ptt_mode(PttChoice::Auto, Enhanced), PttMode::Hold);
        assert_eq!(ptt_mode(PttChoice::Auto, Missing), PttMode::Toggle);
        assert_eq!(ptt_mode(PttChoice::Toggle, Native), PttMode::Toggle);
        assert_eq!(ptt_mode(PttChoice::Hold, Native), PttMode::Hold);
        assert_eq!(ptt_mode(PttChoice::Hold, Missing), guess);
    }

    #[test]
    fn t_swaps_between_hold_and_toggle() {
        use KeyReleases::{Missing, Native};
        let guess = PttMode::HoldWithTimeout {
            timeout: RELEASE_GUESS,
        };
        assert_eq!(other_mode(PttMode::Hold, Native), PttMode::Toggle);
        assert_eq!(other_mode(PttMode::Toggle, Native), PttMode::Hold);
        assert_eq!(other_mode(PttMode::Toggle, Missing), guess);
        assert_eq!(other_mode(guess, Missing), PttMode::Toggle);
    }

    #[test]
    fn the_log_keeps_the_newest_lines_with_a_time() {
        let mut log = EventLog::default();
        for i in 0..150 {
            log.push(Tone::Plain, format!("event {i}"));
        }
        assert_eq!(log.lines.len(), MAX_EVENTS);
        assert_eq!(log.lines[0].text, "event 50");
        let time = &log.lines[0].time;
        assert_eq!(time.len(), 8, "{time}");
        assert!(
            time.char_indices().all(|(i, c)| if i == 2 || i == 5 {
                c == ':'
            } else {
                c.is_ascii_digit()
            }),
            "{time}"
        );
    }

    #[test]
    fn events_read_with_peer_names() {
        let known = snapshot(vec![kitchen()]);
        let id = kitchen().id;
        assert_eq!(
            describe(&EngineEvent::PeerJoined(kitchen()), &known),
            (Tone::Plain, "found Kitchen on channel 02".into())
        );
        assert_eq!(
            describe(&EngineEvent::TalkStarted(id), &known),
            (Tone::Heard, "Kitchen started talking".into())
        );
        assert_eq!(
            describe(&EngineEvent::PeerLeft(id), &known),
            (Tone::Plain, "Kitchen left".into())
        );
        assert_eq!(
            describe(&EngineEvent::DeviceLost(Device::Output), &known),
            (Tone::Caution, "speaker lost, retrying".into())
        );
    }

    #[test]
    fn unknown_peers_show_their_id() {
        let id = PeerId::new(0xab);
        assert_eq!(
            describe(&EngineEvent::PeerLeft(id), &snapshot(Vec::new())).1,
            format!("{id} left")
        );
    }
}
