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
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, LineGauge, List, ListItem, ListState, Paragraph},
};
use takkie_core::ptt::{PttChange, PttController, PttInput, PttMode};
use takkie_core::voice::MicAdvice;
use takkie_core::{ChannelId, Passphrase, PeerId};
use takkie_engine::{Direction as Device, Engine, EngineEvent, EngineSnapshot, PeerInfo};
use takkie_speech::CaptionEvent;

use crate::captions::Captions;
use crate::settings::PttMode as PttChoice;
use zeroize::Zeroizing;

const MAX_EVENTS: usize = 100;
const MAX_CAPTIONS: usize = 50;
// Longer than the OS key-repeat delay, or a held key flickers off before
// the first repeat arrives.
const RELEASE_GUESS: Duration = Duration::from_millis(700);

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

    pub fn describe(self) -> &'static str {
        match self {
            Self::Native => "⌨️ Key releases: reported by Windows",
            Self::Enhanced => "⌨️ Key releases: reported (kitty keyboard protocol)",
            Self::Missing => "⌨️ Key releases: not reported by this terminal",
        }
    }
}

/// Every key the app answers to, as the help popup lists them.
const BINDINGS: [(&str, &str); 16] = [
    ("SPACE", "talk (hold or toggle, see the footer)"),
    ("T", "switch between hold and toggle"),
    ("M", "mute or unmute what you hear"),
    ("+ / -", "volume up or down"),
    ("↑ / ↓", "pick someone in the peer list"),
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

fn mode_label(mode: PttMode) -> &'static str {
    match mode {
        PttMode::Hold => "HOLD SPACE to talk",
        PttMode::HoldWithTimeout { .. } => "HOLD SPACE to talk (release guessed)",
        PttMode::Toggle => "SPACE starts and stops talking",
    }
}

/// The newest event lines, oldest dropped first.
#[derive(Debug, Default)]
pub struct EventLog {
    lines: VecDeque<String>,
}

impl EventLog {
    pub fn push(&mut self, text: impl AsRef<str>) {
        let time = jiff::ZonedDateTime::now().strftime("%H:%M:%S").to_string();
        self.push_at(&time, text);
    }

    fn push_at(&mut self, time: &str, text: impl AsRef<str>) {
        if self.lines.len() == MAX_EVENTS {
            self.lines.pop_front();
        }
        self.lines.push_back(format!("[{time}] {}", text.as_ref()));
    }

    pub fn lines(&self) -> std::collections::vec_deque::Iter<'_, String> {
        self.lines.iter()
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
    name: String,
    local_ip: String,
    port: u16,
    log: EventLog,
    transmitting: bool,
    choice: PttChoice,
    mode: PttMode,
    ptt: PttController,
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
    pub fn new(name: String, local_ip: String, port: u16, choice: PttChoice) -> Self {
        Self {
            name,
            local_ip,
            port,
            log: EventLog::default(),
            transmitting: false,
            choice,
            mode: PttMode::Toggle,
            ptt: PttController::new(PttMode::Toggle),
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

    pub fn note(&mut self, text: impl AsRef<str>) {
        self.log.push(text);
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
            CaptionEvent::Failed { sender, error } => self.log.push(format!(
                "⚠️ No caption for {}: {error}",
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
    tracing::info!(?releases, "key releases");
    app.note(releases.describe());
    app.mode = ptt_mode(app.choice, releases);
    app.ptt = PttController::new(app.mode);
    app.note(format!("🎤 PTT: {}", mode_label(app.mode)));
    let result = run_app(
        &mut terminal,
        &mut app,
        engine,
        events,
        panel,
        captions.as_mut(),
        releases,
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
    releases: KeyReleases,
) -> io::Result<()> {
    let tick_rate = Duration::from_millis(50);
    loop {
        let snapshot = engine.snapshot();
        for event in events.try_iter() {
            app.remember_device(&event);
            app.log.push(describe(&event, &snapshot));
        }
        for line in panel.try_iter() {
            app.log.push(line);
        }
        if let Some(captions) = captions.as_deref_mut() {
            for note in captions.notes() {
                app.log.push(note);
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
                    app.mode = other_mode(app.mode, releases);
                    app.ptt = PttController::new(app.mode);
                    app.log.push(format!("🔁 PTT: {}", mode_label(app.mode)));
                }
                Some(Key::Help) => app.help = true,
                Some(Key::Mute) => {
                    let muted = !snapshot.muted;
                    engine.set_muted(muted);
                    app.log.push(if muted { "🔇 Muted" } else { "🔊 Unmuted" });
                }
                Some(Key::Volume(steps)) => {
                    let volume = stepped(snapshot.volume, steps);
                    engine.set_volume(volume);
                    app.log.push(format!("🔉 Volume {:.0}%", volume * 100.0));
                }
                Some(Key::Devices) => {
                    let shown = |device: &Option<String>| {
                        device.clone().unwrap_or_else(|| "not running".to_owned())
                    };
                    app.log.push(format!("🎤 Mic: {}", shown(&app.mic)));
                    app.log.push(format!("🔈 Speaker: {}", shown(&app.speaker)));
                }
                Some(Key::Channel(channel)) if channel != snapshot.channel => {
                    set_talking(app, engine, false);
                    let secret = app.secrets.get(&channel).cloned();
                    app.log.push(format!(
                        "📻 Channel {channel}{}",
                        if secret.is_some() { " (private)" } else { "" }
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
                            app.log.push(format!(
                                "{} {}",
                                if peer.muted {
                                    "🔊 Unmuted"
                                } else {
                                    "🔇 Muted"
                                },
                                label(&snapshot, peer.id)
                            ));
                        }
                        None => app.log.push("👆 Pick someone with ↑ or ↓ first"),
                    }
                }
                Some(Key::Beeps) => {
                    let beeps = !snapshot.beeps;
                    engine.set_beeps(beeps);
                    app.log.push(if beeps {
                        "🔔 Beeps on"
                    } else {
                        "🔕 Beeps off"
                    });
                }
                Some(Key::Noise) => {
                    let level = snapshot.noise_suppression.next();
                    engine.set_noise_suppression(level);
                    app.log.push(format!("🧹 Noise removal {}", level.name()));
                }
                Some(Key::AutoLevel) => {
                    let on = !snapshot.auto_level;
                    engine.set_auto_level(on);
                    app.log.push(if on {
                        "🎚️ Even volume on"
                    } else {
                        "🎚️ Even volume off"
                    });
                }
                Some(Key::Clarity) => {
                    let clarity = snapshot.clarity.next();
                    engine.set_clarity(clarity);
                    app.log.push(format!("✨ Clarity {}", clarity.name()));
                }
                Some(Key::Room) => {
                    let on = !snapshot.mute_nearby;
                    engine.set_mute_nearby(on);
                    app.log.push(if on {
                        "🏠 People in the same room aren't played"
                    } else {
                        "🏠 Everyone is played, even in the same room"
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
                        app.log.push(
                            "⚠️ That passphrase is short and easy to guess, a few words are safer",
                        );
                    }
                    app.secrets.insert(channel, secret.clone());
                    app.log.push(format!("🔒 Channel {channel} is now private"));
                }
                None => {
                    app.secrets.remove(&channel);
                    app.log.push(format!("🔓 Channel {channel} is now open"));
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
    app.log.push(if on {
        "🔴 PTT ACTIVE - Transmitting"
    } else {
        "⚫ PTT OFF"
    });
}

fn label(snapshot: &EngineSnapshot, id: PeerId) -> String {
    snapshot
        .peers
        .iter()
        .find(|peer| peer.id == id && !peer.name.is_empty())
        .map_or_else(|| id.to_string(), |peer| peer.name.clone())
}

/// One log line for an engine event.
pub fn describe(event: &EngineEvent, snapshot: &EngineSnapshot) -> String {
    match event {
        EngineEvent::PeerJoined(peer) => format!("✅ {} joined (ch {})", peer.name, peer.channel),
        EngineEvent::PeerUpdated(peer) => format!("✏️ {} is on ch {}", peer.name, peer.channel),
        EngineEvent::PeerLeft(id) => format!("👋 {} left", label(snapshot, *id)),
        EngineEvent::TalkStarted(id) => format!("🗣️ {} is talking", label(snapshot, *id)),
        EngineEvent::TalkStopped(id) => format!("🤐 {} stopped", label(snapshot, *id)),
        EngineEvent::WrongPassphrase(id) => format!(
            "🔐 {} is on this channel with another passphrase, you can't hear each other",
            label(snapshot, *id)
        ),
        EngineEvent::DeviceStarted {
            direction,
            description,
        } => format!("🎧 {direction}: {description}"),
        EngineEvent::DeviceLost(direction) => format!("⚠️ {direction} lost, retrying"),
        EngineEvent::Warning(warning) => format!("⚠️ {warning}"),
        other => format!("{other:?}"),
    }
}

fn ui(f: &mut Frame, app: &App, snapshot: &EngineSnapshot) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(f.area());
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(rows[1]);
    let left = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(5),
            Constraint::Length(3),
            Constraint::Length(6),
        ])
        .split(columns[0]);

    render_header(f, rows[0], app, snapshot);
    render_peers(f, left[0], snapshot, app.picked, Instant::now());
    render_ptt_status(f, left[1], app, snapshot);
    render_levels(f, left[2], snapshot);
    if let Some(captions) = &app.captions {
        let right = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(columns[1]);
        render_captions(f, right[0], captions);
        render_events(f, right[1], app);
    } else {
        render_events(f, columns[1], app);
    }
    render_footer(f, rows[2], app.mode);
    if app.help {
        render_help(f, f.area());
    }
    if let Some(input) = &app.input {
        render_secret(f, f.area(), input, snapshot.channel);
    }
}

fn render_secret(f: &mut Frame, screen: Rect, input: &SecretInput, channel: ChannelId) {
    let width = 64.min(screen.width);
    let height = 5.min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    let lines = vec![
        Line::from(Span::styled(
            format!(" {}", input.masked()),
            Style::default().fg(Color::White),
        )),
        Line::from(""),
        Line::from(Span::styled(
            " Enter sets it · empty makes the channel open · Esc cancels",
            Style::default().fg(Color::Gray),
        )),
    ];
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .title(format!("🔒 Passphrase for channel {channel} (hidden)"))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow)),
        ),
        area,
    );
}

fn render_help(f: &mut Frame, screen: Rect) {
    let width = 62.min(screen.width);
    let height = (BINDINGS.len() as u16 + 2).min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    let lines: Vec<Line> = BINDINGS
        .iter()
        .map(|(keys, what)| {
            Line::from(vec![
                Span::styled(
                    format!(" {keys:<9}"),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(*what),
            ])
        })
        .collect();
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .title("❓ Keys (any key closes)")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow)),
        ),
        area,
    );
}

fn render_header(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    let gray = Style::default().fg(Color::Gray);
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            "🎵 local-takkie   ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            app.name.clone(),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if snapshot.private {
                "   🔒 channel "
            } else {
                "   channel "
            },
            gray,
        ),
        Span::styled(
            snapshot.channel.to_string(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("   port ", gray),
        Span::styled(app.port.to_string(), Style::default().fg(Color::Yellow)),
        Span::styled(format!("   {}", app.local_ip), gray),
    ]))
    .alignment(Alignment::Center)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    f.render_widget(header, area);
}

/// What the channel is doing: us talking, someone else talking, or free.
fn channel_state(transmitting: bool, snapshot: &EngineSnapshot) -> (String, Color) {
    let talkers: Vec<String> = ordered(&snapshot.peers, snapshot.channel)
        .into_iter()
        .filter(|peer| peer.talking && peer.channel == snapshot.channel)
        .map(|peer| {
            if peer.name.is_empty() {
                peer.id.to_string()
            } else {
                peer.name.clone()
            }
        })
        .collect();
    let who = match talkers.as_slice() {
        [] => None,
        [one] => Some(format!("{one} is talking")),
        [first, rest @ ..] => Some(format!("{first} and {} more are talking", rest.len())),
    };
    match (transmitting, who) {
        (true, None) => ("🔴 TRANSMITTING".to_owned(), Color::Red),
        (true, Some(who)) => (format!("🔴 TRANSMITTING ({who} too)"), Color::Red),
        (false, Some(who)) => (format!("🟡 BUSY: {who}"), Color::Yellow),
        (false, None) => ("🟢 FREE".to_owned(), Color::Green),
    }
}

fn render_ptt_status(f: &mut Frame, area: Rect, app: &App, snapshot: &EngineSnapshot) {
    let (text, color) = channel_state(app.transmitting, snapshot);
    let ptt = Paragraph::new(text)
        .style(Style::default().fg(color).add_modifier(Modifier::BOLD))
        .alignment(Alignment::Center)
        .block(
            Block::default()
                .title(format!("🎤 Push-to-Talk ({})", mode_label(app.mode)))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if app.transmitting {
                    Color::Red
                } else {
                    Color::White
                })),
        );
    f.render_widget(ptt, area);
}

/// A peak level as a meter fill, on a -60 to 0 dB scale.
fn meter(peak: f32) -> f64 {
    if peak <= 0.001 {
        return 0.0;
    }
    f64::from((20.0 * peak.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

fn render_levels(f: &mut Frame, area: Rect, snapshot: &EngineSnapshot) {
    let block = Block::default().title("🔊 Levels").borders(Borders::ALL);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);
    let gauge = |label: &'static str, peak: f32, color: Color| {
        LineGauge::default()
            .label(label)
            .ratio(meter(peak))
            .filled_symbol("█")
            .unfilled_symbol("░")
            .filled_style(Style::default().fg(color))
            .unfilled_style(Style::default().fg(Color::DarkGray))
    };
    f.render_widget(gauge("Mic     ", snapshot.mic.peak, Color::Green), rows[0]);
    f.render_widget(
        gauge("Speaker ", snapshot.speaker.peak, Color::Cyan),
        rows[1],
    );
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Buffer  ", Style::default().fg(Color::Gray)),
            Span::raw(format!("{} ms", snapshot.buffer_ms)),
            Span::styled("    Volume  ", Style::default().fg(Color::Gray)),
            Span::raw(format!("{:.0}%", snapshot.volume * 100.0)),
            Span::styled("    Beeps  ", Style::default().fg(Color::Gray)),
            Span::raw(if snapshot.beeps { "on" } else { "off" }),
            Span::styled(
                if snapshot.muted { "  MUTED" } else { "" },
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
        ])),
        rows[2],
    );
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Noise   ", Style::default().fg(Color::Gray)),
            Span::raw(snapshot.noise_suppression.name()),
            Span::styled("    Even  ", Style::default().fg(Color::Gray)),
            Span::raw(if snapshot.auto_level { "on" } else { "off" }),
            Span::styled("    Clarity  ", Style::default().fg(Color::Gray)),
            Span::raw(snapshot.clarity.name()),
            Span::styled(
                match snapshot.mic_advice {
                    MicAdvice::Fine => "",
                    MicAdvice::TooQuiet => "  MIC TOO QUIET",
                    MicAdvice::Clipping => "  MIC TOO LOUD",
                },
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        rows[3],
    );
}

/// How long ago, as a peer list shows it.
fn ago(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0 => "now".to_owned(),
        seconds @ 1..=59 => format!("{seconds} s ago"),
        seconds => format!("{} min ago", seconds / 60),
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

fn peer_line(peer: &PeerInfo, mine: ChannelId, now: Instant) -> Line<'static> {
    let here = peer.channel == mine;
    let text = Style::default().fg(if here { Color::White } else { Color::DarkGray });
    let (dot, dot_style) = if peer.talking {
        (
            "●",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        ("○", Style::default().fg(Color::DarkGray))
    };
    let name = if peer.name.is_empty() {
        peer.id.to_string()
    } else {
        peer.name.clone()
    };
    Line::from(vec![
        Span::styled(format!("{dot} "), dot_style),
        Span::styled(format!("{name:<20}"), text),
        Span::styled(format!(" ch {:<3}", peer.channel.get()), text),
        Span::styled(
            ago(now.saturating_duration_since(peer.last_seen)),
            Style::default().fg(Color::Gray),
        ),
        Span::styled(
            if peer.muted { "  🔇 muted" } else { "" },
            Style::default().fg(Color::Yellow),
        ),
        Span::styled(
            if peer.nearby {
                "  🏠 in the room"
            } else {
                ""
            },
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            if peer.mismatch {
                "  🔐 other passphrase"
            } else {
                ""
            },
            Style::default().fg(Color::Red),
        ),
    ])
}

fn render_peers(
    f: &mut Frame,
    area: Rect,
    snapshot: &EngineSnapshot,
    picked: Option<PeerId>,
    now: Instant,
) {
    let here = snapshot
        .peers
        .iter()
        .filter(|peer| peer.channel == snapshot.channel)
        .count();
    let peers = ordered(&snapshot.peers, snapshot.channel);
    let row = picked.and_then(|id| peers.iter().position(|peer| peer.id == id));
    let items: Vec<ListItem> = peers
        .into_iter()
        .map(|peer| ListItem::new(peer_line(peer, snapshot.channel, now)))
        .collect();
    let list = List::new(items)
        .highlight_symbol("▶ ")
        .highlight_style(Style::default().add_modifier(Modifier::BOLD))
        .block(
            Block::default()
                .title(format!(
                    "👥 Peers ({here} on your channel, {} in all)",
                    snapshot.peers.len()
                ))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::White)),
        );
    f.render_stateful_widget(list, area, &mut ListState::default().with_selected(row));
}

/// Splits `line` into rows at most `width` cells wide; rows after the
/// first are indented.
fn wrapped(line: &str, width: usize) -> Vec<String> {
    const INDENT: &str = "  ";
    let mut rows = Vec::new();
    let mut row = String::new();
    for c in line.chars() {
        row.push(c);
        if Span::raw(row.as_str()).width() > width && row.chars().count() > INDENT.len() + 1 {
            row.pop();
            rows.push(std::mem::replace(&mut row, format!("{INDENT}{c}")));
        }
    }
    rows.push(row);
    rows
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

fn render_events(f: &mut Frame, area: Rect, app: &App) {
    let width = area.width.saturating_sub(2) as usize;
    let height = area.height.saturating_sub(2) as usize;
    let mut rows: Vec<String> = Vec::new();
    for line in app.log.lines().rev() {
        let mut chunk = wrapped(line, width);
        chunk.append(&mut rows);
        rows = chunk;
        if rows.len() >= height {
            break;
        }
    }
    let skip = rows.len().saturating_sub(height);
    let items: Vec<ListItem> = rows.into_iter().skip(skip).map(ListItem::new).collect();
    let list = List::new(items).block(
        Block::default()
            .title("📋 Events Log")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::White)),
    );
    f.render_widget(list, area);
}

fn render_captions(f: &mut Frame, area: Rect, captions: &VecDeque<Shown>) {
    let width = area.width.saturating_sub(2) as usize;
    let height = area.height.saturating_sub(2) as usize;
    let mut rows: Vec<Line> = Vec::new();
    for caption in captions.iter().rev() {
        let mut chunk = vec![Line::from(Span::styled(
            format!("{} · {:.1} s", caption.name, caption.took.as_secs_f32()),
            Style::default().fg(Color::Cyan),
        ))];
        for (text, style) in [
            (caption.english.as_str(), Style::default().fg(Color::White)),
            (caption.said.as_str(), Style::default().fg(Color::Gray)),
        ] {
            chunk.extend(
                word_wrapped(text, width)
                    .into_iter()
                    .map(|row| Line::from(Span::styled(row, style))),
            );
        }
        chunk.append(&mut rows);
        rows = chunk;
        if rows.len() >= height {
            break;
        }
    }
    let skip = rows.len().saturating_sub(height);
    let items: Vec<ListItem> = rows.into_iter().skip(skip).map(ListItem::new).collect();
    let list = List::new(items).block(
        Block::default()
            .title("🌍 Captions, Pidgin into English")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    f.render_widget(list, area);
}

fn render_footer(f: &mut Frame, area: Rect, mode: PttMode) {
    let footer_text = Paragraph::new(format!("{} | ? keys | Q or ESC quit", mode_label(mode)))
        .style(Style::default().fg(Color::Gray))
        .alignment(Alignment::Center)
        .block(Block::default().borders(Borders::ALL));
    f.render_widget(footer_text, area);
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
        let channel = |n| Some(Key::Channel(ChannelId::try_from(n).unwrap()));
        assert_eq!(press('1'), channel(1));
        assert_eq!(press('9'), channel(9));
        assert_eq!(press('0'), channel(10));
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

    fn screen(app: &App, snapshot: &EngineSnapshot) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        terminal.draw(|f| ui(f, app, snapshot)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                let row: String = (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect();
                format!(
                    "{}
",
                    row.trim_end()
                )
            })
            .collect()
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
    fn long_log_lines_wrap_instead_of_being_cut() {
        assert_eq!(wrapped("short", 10), ["short"]);
        assert_eq!(wrapped("abcdefghijklmnop", 10), ["abcdefghij", "  klmnop"]);
        let line = "❌ mic stopped device=Headset";
        let rows = wrapped(line, 12);
        assert!(rows.iter().all(|row| Span::raw(row.as_str()).width() <= 12));
        let joined: String = rows
            .iter()
            .enumerate()
            .map(|(i, row)| if i == 0 { row.as_str() } else { &row[2..] })
            .collect();
        assert_eq!(joined, line);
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

    #[test]
    fn screen_with_nobody_around() {
        insta::assert_snapshot!(screen(&app(), &snapshot(Vec::new())));
    }

    #[test]
    fn screen_with_peers_and_one_talking() {
        let mut app = app();
        app.mode = PttMode::Hold;
        app.log.push_at("12:00:01", "✅ Bedroom joined (ch 2)");
        app.log.push_at("12:00:05", "🗣️ Bedroom is talking");
        insta::assert_snapshot!(screen(&app, &talking_peers()));
    }

    #[test]
    fn screen_while_transmitting_with_an_error_in_the_log() {
        let mut app = app();
        app.mode = PttMode::Hold;
        app.transmitting = true;
        app.log.push_at("12:00:07", "⚠️ output lost, retrying");
        app.log.push_at("12:00:08", "❌ mic stopped device=Headset");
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
            .push_at("12:00:02", "🌍 Captions on: Pidgin into English");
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
        let line = app.log.lines().last().unwrap();
        assert!(
            line.ends_with("⚠️ No caption for Office: speech to text failed: timed out"),
            "{line}"
        );
        assert!(app.captions.as_ref().is_none_or(VecDeque::is_empty));
    }

    #[test]
    fn up_and_down_walk_the_list_in_screen_order_and_wrap() {
        let mine = ChannelId::try_from(2).unwrap();
        let state = talking_peers();
        let peers = ordered(&state.peers, mine);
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
    fn a_muted_peer_is_marked_in_the_list() {
        let mine = ChannelId::try_from(2).unwrap();
        let now = Instant::now();
        let mut quiet = peer(5, "Garage", 2, true);
        quiet.muted = true;
        assert!(peer_line(&quiet, mine, now).to_string().contains("muted"));
        let heard = peer_line(&peer(6, "Attic", 2, false), mine, now).to_string();
        assert!(!heard.contains("muted"));
    }

    #[test]
    fn screen_with_the_help_popup() {
        let mut app = app();
        app.help = true;
        insta::assert_snapshot!(screen(&app, &talking_peers()));
    }

    fn app() -> App {
        App::new(
            "Kitchen".into(),
            "192.168.1.2".into(),
            5000,
            PttChoice::Auto,
        )
    }

    #[test]
    fn the_help_popup_lists_every_binding() {
        let mut app = app();
        let quiet = snapshot(Vec::new());
        assert!(!screen(&app, &quiet).contains("any key closes"));
        app.help = true;
        let shown = screen(&app, &quiet);
        for (keys, what) in BINDINGS {
            assert!(shown.contains(keys), "help is missing {keys}");
            assert!(shown.contains(what), "help is missing: {what}");
        }
    }

    #[test]
    fn volume_and_mute_show_in_the_levels_box() {
        let mut state = snapshot(Vec::new());
        state.volume = 0.7;
        state.muted = true;
        let shown = screen(&app(), &state);
        assert!(shown.contains("Volume  70%"), "{shown}");
        assert!(shown.contains("MUTED"));
        assert!(shown.contains("Beeps  off"));
        state.beeps = true;
        assert!(screen(&app(), &state).contains("Beeps  on"));
    }

    #[test]
    fn the_voice_processing_shows_in_the_levels_box() {
        let mut state = snapshot(Vec::new());
        let shown = screen(&app(), &state);
        assert!(shown.contains("Noise   normal"), "{shown}");
        assert!(shown.contains("Even  on"));
        assert!(shown.contains("Clarity  normal"));
        assert!(!shown.contains("MIC TOO"));
        state.noise_suppression = Strength::Strong;
        state.auto_level = false;
        state.clarity = Strength::Off;
        state.mic_advice = MicAdvice::Clipping;
        let shown = screen(&app(), &state);
        assert!(shown.contains("Noise   strong"), "{shown}");
        assert!(shown.contains("Even  off"));
        assert!(shown.contains("Clarity  off"));
        assert!(shown.contains("MIC TOO LOUD"));
        state.mic_advice = MicAdvice::TooQuiet;
        assert!(screen(&app(), &state).contains("MIC TOO QUIET"));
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
    }

    #[test]
    fn the_channel_is_free_busy_or_ours() {
        let nobody = snapshot(vec![peer(1, "Bedroom", 2, false)]);
        assert_eq!(channel_state(false, &nobody).0, "🟢 FREE");
        assert_eq!(channel_state(true, &nobody).0, "🔴 TRANSMITTING");

        let one = snapshot(vec![
            peer(1, "Bedroom", 2, true),
            peer(2, "Office", 5, true),
        ]);
        assert_eq!(
            channel_state(false, &one),
            ("🟡 BUSY: Bedroom is talking".to_owned(), Color::Yellow)
        );
        assert_eq!(
            channel_state(true, &one).0,
            "🔴 TRANSMITTING (Bedroom is talking too)"
        );

        let many = snapshot(vec![
            peer(1, "Bedroom", 2, true),
            peer(3, "Attic", 2, true),
            peer(4, "", 2, true),
        ]);
        assert_eq!(
            channel_state(false, &many).0,
            "🟡 BUSY: Attic and 2 more are talking"
        );
    }

    #[test]
    fn a_wrong_passphrase_is_marked_and_explained() {
        let mine = ChannelId::try_from(2).unwrap();
        let now = Instant::now();
        let mut stranger = peer(5, "Garage", 2, false);
        stranger.mismatch = true;
        let line = peer_line(&stranger, mine, now).to_string();
        assert!(line.ends_with("🔐 other passphrase"), "{line}");
        let fine = peer_line(&peer(6, "Attic", 2, false), mine, now).to_string();
        assert!(!fine.contains("passphrase"));
        assert_eq!(
            describe(
                &EngineEvent::WrongPassphrase(stranger.id),
                &snapshot(vec![stranger])
            ),
            "🔐 Garage is on this channel with another passphrase, you can't hear each other"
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
    fn a_private_channel_shows_a_lock_in_the_header() {
        let mut state = snapshot(Vec::new());
        assert!(!screen(&app(), &state).contains("🔒"));
        state.private = true;
        assert!(screen(&app(), &state).contains("🔒"));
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
    fn last_heard_reads_naturally() {
        assert_eq!(ago(Duration::from_millis(400)), "now");
        assert_eq!(ago(Duration::from_secs(7)), "7 s ago");
        assert_eq!(ago(Duration::from_secs(59)), "59 s ago");
        assert_eq!(ago(Duration::from_secs(150)), "2 min ago");
    }

    #[test]
    fn our_channel_comes_first_then_names() {
        let mine = ChannelId::try_from(2).unwrap();
        let peers = [
            peer(1, "zed", 2, false),
            peer(2, "Amy", 5, false),
            peer(4, "", 2, false),
            peer(3, "bob", 2, false),
        ];
        let names: Vec<&str> = ordered(&peers, mine)
            .iter()
            .map(|peer| peer.name.as_str())
            .collect();
        assert_eq!(names, ["bob", "zed", "", "Amy"]);
    }

    #[test]
    fn a_peer_line_shows_talking_name_channel_and_last_heard() {
        let mine = ChannelId::try_from(2).unwrap();
        let now = Instant::now();
        let mut talking = peer(1, "Kitchen", 2, true);
        talking.last_seen = now - Duration::from_secs(3);
        let line = peer_line(&talking, mine, now).to_string();
        assert!(line.starts_with("● Kitchen"), "{line}");
        assert!(line.contains("ch 2"), "{line}");
        assert!(line.ends_with("3 s ago"), "{line}");
        let quiet = peer_line(&peer(9, "", 5, false), mine, now).to_string();
        assert!(
            quiet.starts_with(&format!("○ {}", PeerId::new(9))),
            "{quiet}"
        );
    }

    fn snapshot(peers: Vec<PeerInfo>) -> EngineSnapshot {
        EngineSnapshot {
            id: PeerId::new(1),
            name: "studio-pc".into(),
            channel: ChannelId::try_from(2).unwrap(),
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
        assert_eq!(other_mode(PttMode::Hold, Native), PttMode::Toggle);
        assert_eq!(other_mode(PttMode::Toggle, Native), PttMode::Hold);
        assert_eq!(
            other_mode(PttMode::Toggle, Missing),
            PttMode::HoldWithTimeout {
                timeout: RELEASE_GUESS
            }
        );
        assert_eq!(
            other_mode(
                PttMode::HoldWithTimeout {
                    timeout: RELEASE_GUESS
                },
                Missing
            ),
            PttMode::Toggle
        );
    }

    #[test]
    fn the_log_keeps_the_newest_lines_with_a_time() {
        let mut log = EventLog::default();
        for i in 0..150 {
            log.push(format!("event {i}"));
        }
        let lines: Vec<&String> = log.lines().collect();
        assert_eq!(lines.len(), MAX_EVENTS);
        assert!(lines[0].ends_with("] event 50"));
        assert!(lines[0].starts_with('['));
    }

    #[test]
    fn a_logged_line_starts_with_the_time_of_day() {
        let mut log = EventLog::default();
        log.push("hello");
        let line = log.lines().next().unwrap();
        let (time, text) = line.strip_prefix('[').unwrap().split_once("] ").unwrap();
        assert_eq!(text, "hello");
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
            "✅ Kitchen joined (ch 2)"
        );
        assert_eq!(
            describe(&EngineEvent::TalkStarted(id), &known),
            "🗣️ Kitchen is talking"
        );
        assert_eq!(
            describe(&EngineEvent::PeerLeft(id), &known),
            "👋 Kitchen left"
        );
    }

    #[test]
    fn unknown_peers_show_their_id() {
        let id = PeerId::new(0xab);
        assert_eq!(
            describe(&EngineEvent::PeerLeft(id), &snapshot(Vec::new())),
            format!("👋 {id} left")
        );
    }
}
