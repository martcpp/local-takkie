//! What the frontend can ask the engine to do.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use takkie_core::{ChannelId, Passphrase};
use takkie_engine::{Direction, Engine, EngineConfig, EngineEvent, EngineStats, Strength};
use tauri::{AppHandle, State};

use crate::address::peer_address;
use crate::mobile::{self, Access, Route};
use crate::view::{DevicesView, Running, SnapshotView, peer_id};

/// The running engine, or why there isn't one.
pub struct Radio {
    engine: Mutex<Result<Engine, String>>,
    running: Arc<Mutex<Running>>,
    // Three things can ask to talk. The radio transmits while any does.
    screen_talks: AtomicBool,
    headset_talks: AtomicBool,
    shortcut_talks: AtomicBool,
}

impl Radio {
    /// A radio that is off until [`start`](Self::start).
    pub fn new() -> Self {
        Self {
            engine: Mutex::new(Err("it hasn't been started yet".to_owned())),
            running: Arc::default(),
            screen_talks: AtomicBool::new(false),
            headset_talks: AtomicBool::new(false),
            shortcut_talks: AtomicBool::new(false),
        }
    }

    /// The on-screen button, or the keyboard, was pressed or let go.
    pub fn talk_from_screen(&self, on: bool) -> Result<(), String> {
        self.screen_talks.store(on, Relaxed);
        self.talk()
    }

    /// The headset button now means talk, or no longer does.
    pub fn talk_from_headset(&self, on: bool) -> Result<(), String> {
        self.headset_talks.store(on, Relaxed);
        self.talk()
    }

    /// The talk key was pressed or let go while another app was in front.
    pub fn talk_from_shortcut(&self, on: bool) -> Result<(), String> {
        self.shortcut_talks.store(on, Relaxed);
        self.talk()
    }

    /// Whether the headset button is what keeps us talking.
    pub fn headset_talks(&self) -> bool {
        self.headset_talks.load(Relaxed)
    }

    /// How loud the microphone is right now, if the engine runs.
    pub fn mic_level(&self) -> Option<f32> {
        self.with(|engine| engine.snapshot().mic.rms).ok()
    }

    fn talk(&self) -> Result<(), String> {
        let on = self.screen_talks.load(Relaxed)
            || self.headset_talks.load(Relaxed)
            || self.shortcut_talks.load(Relaxed);
        self.with(|engine| engine.set_transmitting(on))
    }

    /// Starts the engine and hands each of its events to `on_event`.
    /// Returns `false` if it was running already. A failure is kept, so the
    /// window can show it, and starting can be tried again.
    pub fn start(
        &self,
        config: EngineConfig,
        on_event: impl Fn(EngineEvent) + Send + 'static,
    ) -> Result<bool, String> {
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| "the engine stopped unexpectedly".to_owned())?;
        if engine.is_ok() {
            return Ok(false);
        }
        let noting = Arc::clone(&self.running);
        let started = match Engine::start(config) {
            Ok((engine, events)) => {
                if let Ok(mut running) = self.running.lock() {
                    running.note_port(engine.port());
                }
                let forwarding = std::thread::Builder::new()
                    .name("takkie-app-events".into())
                    .spawn(move || {
                        for event in events {
                            if let Ok(mut running) = noting.lock() {
                                running.note(&event);
                            }
                            on_event(event);
                        }
                    });
                if let Err(error) = forwarding {
                    tracing::warn!("engine events won't be read: {error}");
                }
                Ok(engine)
            }
            Err(error) => {
                tracing::error!("the engine didn't start: {error}");
                Err(error.to_string())
            }
        };
        let outcome = started.as_ref().map(|_| true).map_err(Clone::clone);
        *engine = started;
        outcome
    }

    /// Stops the engine: threads joined, Bye sent, mDNS unregistered.
    /// `why` is what the window shows until it is started again.
    pub fn stop(&self, why: &str) {
        self.screen_talks.store(false, Relaxed);
        self.headset_talks.store(false, Relaxed);
        self.shortcut_talks.store(false, Relaxed);
        if let Ok(mut engine) = self.engine.lock() {
            *engine = Err(why.to_owned());
        }
    }

    /// Reopens the microphone and speaker where the system now sends sound.
    pub fn reopen_audio(&self) {
        let _ = self.with(Engine::reopen_audio);
    }

    /// The engine's running totals, for the log.
    pub fn stats(&self) -> Option<EngineStats> {
        self.with(|engine| engine.snapshot().stats).ok()
    }

    /// Whether the engine is running.
    pub fn is_running(&self) -> bool {
        self.engine.lock().is_ok_and(|engine| engine.is_ok())
    }

    /// Records whether this device is on a network other takkies can be on.
    pub fn note_network(&self, on_network: bool) {
        if let Ok(mut running) = self.running.lock() {
            running.note_network(on_network);
        }
    }

    /// Records where a phone's sound comes out.
    pub fn note_route(&self, route: Option<Route>) {
        if let Ok(mut running) = self.running.lock() {
            running.note_route(route);
        }
    }

    /// Records our address on the local network.
    pub fn note_ip(&self, ip: Option<Ipv4Addr>) {
        if let Ok(mut running) = self.running.lock() {
            running.note_ip(ip);
        }
    }

    /// What the main screen draws right now.
    pub fn view(&self) -> Result<SnapshotView, String> {
        let mut running = self
            .running
            .lock()
            .map(|running| running.clone())
            .unwrap_or_default();
        running.note_headset(self.headset_talks());
        self.with(|engine| SnapshotView::at(&engine.snapshot(), &running, Instant::now()))
    }

    fn with<T>(&self, action: impl FnOnce(&Engine) -> T) -> Result<T, String> {
        let engine: MutexGuard<'_, _> = self
            .engine
            .lock()
            .map_err(|_| "the engine stopped unexpectedly".to_owned())?;
        match &*engine {
            Ok(engine) => Ok(action(engine)),
            Err(why) => Err(format!("The engine isn't running: {why}")),
        }
    }
}

/// A channel and optional passphrase, as the frontend sends them.
fn join(
    channel: u8,
    passphrase: Option<String>,
) -> Result<(ChannelId, Option<Passphrase>), String> {
    let channel = ChannelId::try_from(channel).map_err(|error| error.to_string())?;
    // An empty passphrase means an open channel.
    let passphrase = passphrase.and_then(|secret| Passphrase::new(secret).ok());
    Ok((channel, passphrase))
}

// Async, like every command that reaches Kotlin: it answers on the main
// thread, which a plain command would be blocking.
#[tauri::command]
pub async fn permissions(app: AppHandle) -> Result<Access, String> {
    mobile::access(&app)
}

#[tauri::command]
pub async fn request_permissions(app: AppHandle) -> Result<Access, String> {
    mobile::ask(&app)
}

#[tauri::command]
pub async fn open_app_settings(app: AppHandle) -> Result<(), String> {
    mobile::open_settings(&app)
}

#[tauri::command]
pub async fn set_headset_button(
    app: AppHandle,
    radio: State<'_, Radio>,
    on: bool,
) -> Result<(), String> {
    if !on {
        // Don't leave it talking with no button left to stop it.
        let _ = radio.talk_from_headset(false);
    }
    mobile::set_headset_button(&app, on)
}

#[tauri::command]
pub async fn set_keep_screen_on(app: AppHandle, on: bool) -> Result<(), String> {
    mobile::keep_screen_on(&app, on)
}

#[tauri::command]
pub fn snapshot(radio: State<'_, Radio>) -> Result<SnapshotView, String> {
    radio.view()
}

#[tauri::command]
pub fn set_transmitting(radio: State<'_, Radio>, on: bool) -> Result<(), String> {
    radio.talk_from_screen(on)
}

#[tauri::command]
pub fn set_channel(
    radio: State<'_, Radio>,
    channel: u8,
    passphrase: Option<String>,
) -> Result<(), String> {
    let (channel, passphrase) = join(channel, passphrase)?;
    radio.with(|engine| engine.set_channel(channel, passphrase))
}

#[tauri::command]
pub fn set_muted(radio: State<'_, Radio>, muted: bool) -> Result<(), String> {
    radio.with(|engine| engine.set_muted(muted))
}

#[tauri::command]
pub fn set_volume(radio: State<'_, Radio>, volume: f32) -> Result<(), String> {
    radio.with(|engine| engine.set_volume(volume))
}

#[tauri::command]
pub fn set_peer_muted(radio: State<'_, Radio>, peer: &str, muted: bool) -> Result<(), String> {
    let peer = peer_id(peer).ok_or_else(|| format!("{peer:?} isn't a peer id"))?;
    radio.with(|engine| engine.set_peer_muted(peer, muted))
}

/// Calls a peer at the address typed in. Gives it back as the engine writes it.
#[tauri::command]
pub fn add_peer(radio: State<'_, Radio>, address: &str) -> Result<String, String> {
    let addr = peer_address(address)?;
    radio.with(|engine| engine.add_peer(addr))?;
    Ok(addr.to_string())
}

/// Checks a typed address, radio on or off. Gives it back as the engine writes it.
#[tauri::command]
pub fn check_peer(address: &str) -> Result<String, String> {
    peer_address(address).map(|addr| addr.to_string())
}

/// Stops calling a peer that was added by address.
#[tauri::command]
pub fn remove_peer(radio: State<'_, Radio>, address: &str) -> Result<(), String> {
    let addr = peer_address(address)?;
    radio.with(|engine| engine.remove_peer(addr)).map(drop)
}

#[tauri::command]
pub fn set_beeps(radio: State<'_, Radio>, on: bool) -> Result<(), String> {
    radio.with(|engine| engine.set_beeps(on))
}

fn strength(name: &str) -> Result<Strength, String> {
    Strength::from_name(name).ok_or_else(|| format!("{name:?} isn't off, normal or strong"))
}

#[tauri::command]
pub fn set_noise_suppression(radio: State<'_, Radio>, level: &str) -> Result<(), String> {
    let level = strength(level)?;
    radio.with(|engine| engine.set_noise_suppression(level))
}

#[tauri::command]
pub fn set_auto_level(radio: State<'_, Radio>, on: bool) -> Result<(), String> {
    radio.with(|engine| engine.set_auto_level(on))
}

#[tauri::command]
pub fn set_clarity(radio: State<'_, Radio>, level: &str) -> Result<(), String> {
    let level = strength(level)?;
    radio.with(|engine| engine.set_clarity(level))
}

#[tauri::command]
pub fn set_mute_nearby(radio: State<'_, Radio>, on: bool) -> Result<(), String> {
    radio.with(|engine| engine.set_mute_nearby(on))
}

#[tauri::command]
pub fn set_half_duplex(radio: State<'_, Radio>, on: bool) -> Result<(), String> {
    radio.with(|engine| engine.set_half_duplex(on))
}

#[tauri::command]
pub fn play_test_sound(radio: State<'_, Radio>) -> Result<(), String> {
    radio.with(Engine::play_test_sound)
}

/// Renames us at once. A blank name goes back to this device's own.
#[tauri::command]
pub fn set_display_name(radio: State<'_, Radio>, name: &str) -> Result<(), String> {
    let name = crate::station_name(Some(name));
    radio.with(|engine| engine.set_display_name(&name))?;
    Ok(())
}

/// The name we go by when none is typed.
#[tauri::command(async)]
pub fn default_name() -> String {
    crate::device_name()
}

fn direction(name: &str) -> Result<Direction, String> {
    match name {
        "input" => Ok(Direction::Input),
        "output" => Ok(Direction::Output),
        _ => Err(format!("{name:?} isn't input or output")),
    }
}

/// Moves the microphone or speaker to `name`, or to the system default with `None`.
#[tauri::command]
pub fn set_device(
    radio: State<'_, Radio>,
    direction: &str,
    name: Option<String>,
) -> Result<(), String> {
    let direction = self::direction(direction)?;
    radio.with(|engine| engine.set_device(direction, name.as_deref()))
}

/// Talks while `key` is held in any app, or only in our window with `None`.
#[tauri::command(async)]
pub fn set_talk_shortcut(app: AppHandle, key: Option<String>) -> Result<(), String> {
    crate::shortcut::set(&app, key.as_deref())
}

/// Why the talk key can't work while another app is in front, if it can't.
#[tauri::command]
pub fn talk_shortcut_limit() -> Option<&'static str> {
    crate::shortcut::limit()
}

#[tauri::command(async)]
pub fn list_devices() -> Result<DevicesView, String> {
    let devices = Engine::list_devices().map_err(|error| error.to_string())?;
    Ok(DevicesView::from(&devices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_and_passphrase_from_the_frontend_are_checked() {
        let (channel, passphrase) = join(7, Some("correct horse".into())).unwrap();
        assert_eq!(channel.get(), 7);
        assert_eq!(passphrase.unwrap().expose_secret(), "correct horse");

        let (_, open) = join(1, None).unwrap();
        assert!(open.is_none());
        let (_, empty) = join(10, Some(String::new())).unwrap();
        assert!(empty.is_none());

        assert!(join(0, None).is_err());
        assert!(join(11, None).is_err());
    }

    #[test]
    fn a_direction_is_input_or_output() {
        assert_eq!(direction("input"), Ok(Direction::Input));
        assert_eq!(direction("output"), Ok(Direction::Output));
        assert!(direction("Input").is_err());
        assert!(direction("").is_err());
    }

    #[test]
    fn a_typed_peer_is_checked_without_the_radio() {
        assert_eq!(
            check_peer(" 192.168.1.90:50211 "),
            Ok("192.168.1.90:50211".to_owned())
        );
        assert!(check_peer("192.168.1.90").is_err());
        assert!(check_peer("").is_err());
    }

    #[test]
    fn a_stopped_radio_says_why_instead_of_acting() {
        let radio = Radio::new();
        assert_eq!(
            radio.view().err(),
            Some("The engine isn't running: it hasn't been started yet".to_owned())
        );
        if let Ok(mut engine) = radio.engine.lock() {
            *engine = Err("the port is taken".to_owned());
        }
        let asked = radio.with(|engine| engine.set_muted(true));
        assert_eq!(
            asked,
            Err("The engine isn't running: the port is taken".to_owned())
        );
        assert_eq!(radio.view().err(), asked.err());
        assert!(!radio.is_running());
        assert!(radio.talk_from_headset(true).is_err());
        assert!(radio.headset_talks.load(Relaxed));
        assert!(radio.talk_from_shortcut(true).is_err());
        assert!(radio.shortcut_talks.load(Relaxed));
        radio.stop("the app is closing");
        assert!(
            !radio.headset_talks.load(Relaxed),
            "stopping lets go of the button"
        );
        assert!(!radio.shortcut_talks.load(Relaxed), "and of the key");
        let asked = radio.with(|engine| engine.set_muted(true));
        assert_eq!(
            asked,
            Err("The engine isn't running: the app is closing".to_owned())
        );
    }
}
