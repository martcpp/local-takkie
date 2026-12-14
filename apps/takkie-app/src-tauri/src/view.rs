//! What the frontend is sent: plain data it can read as JSON.

use std::net::Ipv4Addr;
use std::time::Instant;

use serde::Serialize;

use crate::mobile::Route;
use takkie_core::PeerId;
use takkie_core::dsp::Level;
use takkie_engine::{DeviceInfo, DeviceList, Direction, EngineEvent, EngineSnapshot, PeerInfo};

/// Loudness of the latest frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LevelView {
    rms: f32,
    peak: f32,
}

impl From<Level> for LevelView {
    fn from(level: Level) -> Self {
        Self {
            rms: level.rms,
            peak: level.peak,
        }
    }
}

/// Another takkie on the network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerView {
    // Hex text: a 64-bit id doesn't fit a JavaScript number.
    id: String,
    name: String,
    channel: u8,
    addr: String,
    talking: bool,
    seen_ms: u64,
    mismatch: bool,
    muted: bool,
    nearby: bool,
}

impl PeerView {
    fn at(peer: &PeerInfo, now: Instant) -> Self {
        let seen = now.saturating_duration_since(peer.last_seen);
        Self {
            id: peer.id.to_string(),
            name: peer.name.clone(),
            channel: peer.channel.get(),
            addr: peer.addr.to_string(),
            talking: peer.talking,
            seen_ms: u64::try_from(seen.as_millis()).unwrap_or(u64::MAX),
            mismatch: peer.mismatch,
            muted: peer.muted,
            nearby: peer.nearby,
        }
    }
}

/// Which microphone and speaker are running, learnt from the engine's
/// events. `None` means that side isn't running.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    input: Option<String>,
    output: Option<String>,
    // The opposite of what is shown, so that nothing known yet reads as
    // "on a network".
    offline: bool,
    route: Option<Route>,
    name: String,
    port: u16,
    ip: Option<Ipv4Addr>,
    headset: bool,
}

impl Running {
    /// Records the name others see and the port we listen on.
    pub fn note_station(&mut self, name: &str, port: u16) {
        name.clone_into(&mut self.name);
        self.port = port;
    }

    /// Records our address on the local network, if we have one.
    pub fn note_ip(&mut self, ip: Option<Ipv4Addr>) {
        self.ip = ip;
    }

    /// Records whether this device is on a network other takkies can be on.
    pub fn note_network(&mut self, on_network: bool) {
        self.offline = !on_network;
    }

    /// Records whether a click on the headset button is what keeps us talking.
    pub fn note_headset(&mut self, talking: bool) {
        self.headset = talking;
    }

    /// Records where a phone's sound comes out.
    pub fn note_route(&mut self, route: Option<Route>) {
        self.route = route;
    }

    /// Follows a device starting or going away; other events change nothing.
    pub fn note(&mut self, event: &EngineEvent) {
        let (direction, now) = match event {
            EngineEvent::DeviceStarted {
                direction,
                description,
            } => (direction, Some(description.clone())),
            EngineEvent::DeviceLost(direction) => (direction, None),
            _ => return,
        };
        match direction {
            Direction::Input => self.input = now,
            Direction::Output => self.output = now,
        }
    }
}

/// Everything the main screen draws.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotView {
    id: String,
    name: String,
    /// What others type to add us by hand, `None` without a network.
    address: Option<String>,
    channel: u8,
    private: bool,
    transmitting: bool,
    /// Talking was started by the headset button and stays on until the next click.
    latched: bool,
    muted: bool,
    half_duplex: bool,
    beeps: bool,
    noise_suppression: &'static str,
    auto_level: bool,
    clarity: &'static str,
    mic_advice: &'static str,
    mute_nearby: bool,
    volume: f32,
    mic: LevelView,
    speaker: LevelView,
    buffer_ms: u32,
    input_device: Option<String>,
    output_device: Option<String>,
    network: bool,
    route: Option<Route>,
    peers: Vec<PeerView>,
}

impl SnapshotView {
    /// The snapshot as the frontend sees it at `now`.
    pub fn at(snapshot: &EngineSnapshot, running: &Running, now: Instant) -> Self {
        Self {
            id: snapshot.id.to_string(),
            name: running.name.clone(),
            address: running
                .ip
                .filter(|_| !running.offline)
                .map(|ip| format!("{ip}:{}", running.port)),
            channel: snapshot.channel.get(),
            private: snapshot.private,
            transmitting: snapshot.transmitting,
            latched: running.headset && snapshot.transmitting,
            muted: snapshot.muted,
            half_duplex: snapshot.half_duplex,
            beeps: snapshot.beeps,
            noise_suppression: snapshot.noise_suppression.name(),
            auto_level: snapshot.auto_level,
            clarity: snapshot.clarity.name(),
            mic_advice: snapshot.mic_advice.name(),
            mute_nearby: snapshot.mute_nearby,
            volume: snapshot.volume,
            mic: snapshot.mic.into(),
            speaker: snapshot.speaker.into(),
            buffer_ms: snapshot.buffer_ms,
            input_device: running.input.clone(),
            output_device: running.output.clone(),
            network: !running.offline,
            route: running.route,
            peers: snapshot
                .peers
                .iter()
                .map(|peer| PeerView::at(peer, now))
                .collect(),
        }
    }
}

/// Something that just happened, for the frontend to react to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum EventView {
    /// A peer appeared.
    PeerJoined { peer: PeerView },
    /// A peer's name, channel or address changed.
    PeerUpdated { peer: PeerView },
    /// A peer left or went quiet.
    PeerLeft { id: String },
    /// A peer's voice started playing.
    TalkStarted { id: String },
    /// A peer's voice stopped.
    TalkStopped { id: String },
    /// A peer on our channel uses another passphrase.
    WrongPassphrase { id: String },
    /// A microphone or speaker is running.
    DeviceStarted {
        direction: String,
        description: String,
    },
    /// A microphone or speaker went away.
    DeviceLost { direction: String },
    /// Worth showing to the user.
    Warning { text: String },
}

impl EventView {
    /// The event as the frontend sees it, or `None` for one this app
    /// doesn't know yet.
    pub fn at(event: &EngineEvent, now: Instant) -> Option<Self> {
        let id = |id: &PeerId| id.to_string();
        Some(match event {
            EngineEvent::PeerJoined(peer) => Self::PeerJoined {
                peer: PeerView::at(peer, now),
            },
            EngineEvent::PeerUpdated(peer) => Self::PeerUpdated {
                peer: PeerView::at(peer, now),
            },
            EngineEvent::PeerLeft(peer) => Self::PeerLeft { id: id(peer) },
            EngineEvent::TalkStarted(peer) => Self::TalkStarted { id: id(peer) },
            EngineEvent::TalkStopped(peer) => Self::TalkStopped { id: id(peer) },
            EngineEvent::WrongPassphrase(peer) => Self::WrongPassphrase { id: id(peer) },
            EngineEvent::DeviceStarted {
                direction,
                description,
            } => Self::DeviceStarted {
                direction: direction.to_string(),
                description: description.clone(),
            },
            EngineEvent::DeviceLost(direction) => Self::DeviceLost {
                direction: direction.to_string(),
            },
            EngineEvent::Warning(text) => Self::Warning { text: text.clone() },
            _ => return None,
        })
    }
}

/// A microphone or speaker to choose from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    name: String,
    is_default: bool,
}

impl From<&DeviceInfo> for DeviceView {
    fn from(device: &DeviceInfo) -> Self {
        Self {
            name: device.name.clone(),
            is_default: device.is_default,
        }
    }
}

/// The microphones and speakers on this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DevicesView {
    inputs: Vec<DeviceView>,
    outputs: Vec<DeviceView>,
}

impl From<&DeviceList> for DevicesView {
    fn from(devices: &DeviceList) -> Self {
        Self {
            inputs: devices.inputs.iter().map(DeviceView::from).collect(),
            outputs: devices.outputs.iter().map(DeviceView::from).collect(),
        }
    }
}

/// Reads a peer id as [`PeerView`] writes it.
pub fn peer_id(text: &str) -> Option<PeerId> {
    let hex = text.bytes().all(|byte| byte.is_ascii_hexdigit());
    if text.is_empty() || text.len() > 16 || !hex {
        return None;
    }
    u64::from_str_radix(text, 16).ok().map(PeerId::new)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Duration;

    use takkie_core::ChannelId;
    use takkie_engine::{EngineStats, MicAdvice, Strength};

    use super::*;

    fn peer(id: u64, seen: Instant) -> PeerInfo {
        PeerInfo {
            id: PeerId::new(id),
            name: "Kitchen".into(),
            channel: ChannelId::try_from(4).unwrap(),
            addr: SocketAddr::from(([192, 168, 1, 5], 40_000)),
            talking: true,
            last_seen: seen,
            mismatch: false,
            muted: true,
            nearby: true,
        }
    }

    fn snapshot(peers: Vec<PeerInfo>) -> EngineSnapshot {
        EngineSnapshot {
            id: PeerId::new(0xAB),
            name: "studio-pc".into(),
            channel: ChannelId::try_from(4).unwrap(),
            private: true,
            transmitting: false,
            muted: false,
            half_duplex: true,
            beeps: true,
            noise_suppression: Strength::Strong,
            auto_level: true,
            clarity: Strength::Off,
            mic_advice: MicAdvice::Clipping,
            mute_nearby: true,
            volume: 0.5,
            mic: Level {
                rms: 0.1,
                peak: 0.2,
            },
            speaker: Level::default(),
            buffer_ms: 60,
            peers,
            stats: EngineStats::default(),
        }
    }

    #[test]
    fn a_snapshot_becomes_camel_case_json_with_hex_ids() {
        let now = Instant::now();
        let seen = now - Duration::from_millis(1_500);
        let mut running = Running::default();
        running.note(&EngineEvent::DeviceStarted {
            direction: Direction::Input,
            description: "Headset (48000 Hz)".into(),
        });
        let view = SnapshotView::at(&snapshot(vec![peer(u64::MAX, seen)]), &running, now);
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["inputDevice"], "Headset (48000 Hz)");
        assert!(json["outputDevice"].is_null());
        assert_eq!(json["network"], true);
        assert!(json["route"].is_null());
        assert_eq!(json["name"], "");
        assert!(json["address"].is_null());
        running.note_station("studio-pc", 50_211);
        running.note_ip(Some(Ipv4Addr::new(192, 168, 1, 24)));
        let named =
            serde_json::to_value(SnapshotView::at(&snapshot(Vec::new()), &running, now)).unwrap();
        assert_eq!(named["name"], "studio-pc");
        assert_eq!(named["address"], "192.168.1.24:50211");
        running.note_route(Some(Route::Bluetooth));
        let routed = SnapshotView::at(&snapshot(Vec::new()), &running, now);
        assert_eq!(serde_json::to_value(&routed).unwrap()["route"], "bluetooth");
        running.note_network(false);
        let offline =
            serde_json::to_value(SnapshotView::at(&snapshot(Vec::new()), &running, now)).unwrap();
        assert_eq!(offline["network"], false);
        assert!(
            offline["address"].is_null(),
            "no address to give without a network"
        );
        running.note_headset(true);
        let idle = SnapshotView::at(&snapshot(Vec::new()), &running, now);
        assert!(!idle.latched, "not latched once the engine stopped talking");
        let talking = EngineSnapshot {
            transmitting: true,
            ..snapshot(Vec::new())
        };
        assert!(SnapshotView::at(&talking, &running, now).latched);
        assert_eq!(json["id"], "00000000000000ab");
        assert_eq!(json["channel"], 4);
        assert_eq!(json["private"], true);
        assert_eq!(json["halfDuplex"], true);
        assert_eq!(json["latched"], false);
        assert_eq!(json["beeps"], true);
        assert_eq!(json["noiseSuppression"], "strong");
        assert_eq!(json["autoLevel"], true);
        assert_eq!(json["clarity"], "off");
        assert_eq!(json["micAdvice"], "clipping");
        assert_eq!(json["muteNearby"], true);
        assert_eq!(json["bufferMs"], 60);
        assert_eq!(json["mic"]["peak"], 0.2_f32);
        let peer = &json["peers"][0];
        assert_eq!(peer["id"], "ffffffffffffffff");
        assert_eq!(peer["name"], "Kitchen");
        assert_eq!(peer["addr"], "192.168.1.5:40000");
        assert_eq!(peer["seenMs"], 1_500);
        assert_eq!(peer["talking"], true);
        assert_eq!(peer["muted"], true);
        assert_eq!(peer["nearby"], true);
        assert_eq!(peer["mismatch"], false);
    }

    fn event(event: &EngineEvent) -> serde_json::Value {
        serde_json::to_value(EventView::at(event, Instant::now())).unwrap()
    }

    #[test]
    fn every_event_is_tagged_with_its_type() {
        let now = Instant::now();
        let id = PeerId::new(0xAB);
        let joined = event(&EngineEvent::PeerJoined(peer(0xAB, now)));
        assert_eq!(joined["type"], "peerJoined");
        assert_eq!(joined["peer"]["id"], "00000000000000ab");
        assert_eq!(joined["peer"]["name"], "Kitchen");
        let updated = event(&EngineEvent::PeerUpdated(peer(0xAB, now)));
        assert_eq!(updated["type"], "peerUpdated");
        assert_eq!(updated["peer"]["channel"], 4);

        for (sent, kind) in [
            (EngineEvent::PeerLeft(id), "peerLeft"),
            (EngineEvent::TalkStarted(id), "talkStarted"),
            (EngineEvent::TalkStopped(id), "talkStopped"),
            (EngineEvent::WrongPassphrase(id), "wrongPassphrase"),
        ] {
            let json = event(&sent);
            assert_eq!(json["type"], kind);
            assert_eq!(json["id"], "00000000000000ab");
        }

        let started = event(&EngineEvent::DeviceStarted {
            direction: Direction::Input,
            description: "Headset (48000 Hz)".into(),
        });
        assert_eq!(started["type"], "deviceStarted");
        assert_eq!(started["direction"], "input");
        assert_eq!(started["description"], "Headset (48000 Hz)");
        let lost = event(&EngineEvent::DeviceLost(Direction::Output));
        assert_eq!(lost["type"], "deviceLost");
        assert_eq!(lost["direction"], "output");
        let warning = event(&EngineEvent::Warning("no such microphone".into()));
        assert_eq!(warning["type"], "warning");
        assert_eq!(warning["text"], "no such microphone");
    }

    #[test]
    fn running_devices_follow_started_and_lost_events() {
        let started = |direction, name: &str| EngineEvent::DeviceStarted {
            direction,
            description: name.into(),
        };
        let mut running = Running::default();
        assert_eq!(running.input, None);
        running.note(&started(Direction::Input, "Headset"));
        running.note(&started(Direction::Output, "Speakers"));
        running.note(&EngineEvent::Warning("unrelated".into()));
        assert_eq!(running.input.as_deref(), Some("Headset"));
        assert_eq!(running.output.as_deref(), Some("Speakers"));
        running.note(&EngineEvent::DeviceLost(Direction::Input));
        assert_eq!(running.input, None);
        assert_eq!(running.output.as_deref(), Some("Speakers"));
        running.note(&started(Direction::Input, "Webcam"));
        assert_eq!(running.input.as_deref(), Some("Webcam"));
    }

    #[test]
    fn a_peer_seen_in_the_future_was_seen_just_now() {
        let now = Instant::now();
        let view = PeerView::at(&peer(1, now + Duration::from_secs(1)), now);
        assert_eq!(view.seen_ms, 0);
    }

    #[test]
    fn a_peer_id_survives_the_trip_to_the_frontend_and_back() {
        for raw in [0, 1, 0xAB, u64::MAX] {
            let id = PeerId::new(raw);
            assert_eq!(peer_id(&id.to_string()), Some(id));
        }
        assert_eq!(peer_id("AB"), Some(PeerId::new(0xAB)));
    }

    #[test]
    fn text_that_is_not_a_peer_id_is_refused() {
        for text in ["", "xyz", "12345678901234567", "-1", "+1", " 1"] {
            assert_eq!(peer_id(text), None, "{text:?}");
        }
    }

    #[test]
    fn devices_keep_their_name_and_default_mark() {
        let device = |name: &str, is_default| DeviceInfo {
            name: name.into(),
            is_default,
            rates: None,
            max_channels: 2,
            formats: Vec::new(),
        };
        let list = DeviceList {
            inputs: vec![device("Headset", true), device("Webcam", false)],
            outputs: vec![device("Speakers", true)],
        };
        let json = serde_json::to_value(DevicesView::from(&list)).unwrap();
        assert_eq!(json["inputs"][0]["name"], "Headset");
        assert_eq!(json["inputs"][0]["isDefault"], true);
        assert_eq!(json["inputs"][1]["isDefault"], false);
        assert_eq!(json["outputs"][0]["name"], "Speakers");
    }
}
