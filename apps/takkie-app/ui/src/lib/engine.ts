// The app's Rust side, as the frontend sees it. The shapes mirror
// `src-tauri/src/view.rs` and the commands mirror `commands.rs`.

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export type Level = { rms: number; peak: number }

export type Peer = {
  /** Hex text: a 64-bit id doesn't fit a JavaScript number. */
  id: string
  name: string
  channel: number
  addr: string
  talking: boolean
  seenMs: number
  mismatch: boolean
  /** Their voice reaches our microphone through the air. */
  nearby: boolean
  muted: boolean
}

export type Snapshot = {
  id: string
  /** Ours, as others see it. */
  name: string
  /** What others type to add us by hand; `null` without a network. */
  address: string | null
  channel: number
  private: boolean
  transmitting: boolean
  /** Talking was started by the headset button and stays on until its next click. */
  latched: boolean
  muted: boolean
  /** The speaker goes quiet while we talk. */
  halfDuplex: boolean
  beeps: boolean
  noiseSuppression: Strength
  /** Quiet and loud talkers are brought to the same level. */
  autoLevel: boolean
  clarity: Strength
  micAdvice: MicAdvice
  /** People in the same room aren't played. */
  muteNearby: boolean
  volume: number
  mic: Level
  speaker: Level
  bufferMs: number
  /** What is running, or `null` when that side isn't. */
  inputDevice: string | null
  outputDevice: string | null
  /** On a network other takkies can be on. On a phone: Wi-Fi, not mobile data. */
  network: boolean
  /** Where a phone's sound comes out; `null` on a computer. */
  route: Route | null
  peers: Peer[]
}

export type Direction = 'input' | 'output'
/** How hard a stage of the voice processing works. */
export type Strength = 'off' | 'normal' | 'strong'
export type MicAdvice = 'fine' | 'quiet' | 'clipping'
export type Route = 'speaker' | 'wired' | 'bluetooth'

export type EngineEvent =
  | { type: 'peerJoined'; peer: Peer }
  | { type: 'peerUpdated'; peer: Peer }
  | { type: 'peerLeft'; id: string }
  | { type: 'talkStarted'; id: string }
  | { type: 'talkStopped'; id: string }
  | { type: 'wrongPassphrase'; id: string }
  | { type: 'deviceStarted'; direction: Direction; description: string }
  | { type: 'deviceLost'; direction: Direction }
  | { type: 'warning'; text: string }

export type Device = { name: string; isDefault: boolean }
export type Devices = { inputs: Device[]; outputs: Device[] }

/** What Settings keeps between runs; `null` is the default. */
export type Saved = {
  name: string | null
  inputDevice: string | null
  outputDevice: string | null
  halfDuplex: boolean | null
  beeps: boolean | null
  /** Addresses from Settings to call from the start. */
  peers: string[]
}

export type Grant = 'granted' | 'denied' | 'prompt' | 'prompt-with-rationale'

/** Runtime permissions. On a computer both are always granted. */
export type Access = { microphone: Grant; notifications: Grant }

export const permissions = () => invoke<Access>('permissions')
export const requestPermissions = () => invoke<Access>('request_permissions')
export const openAppSettings = () => invoke<void>('open_app_settings')
/** Only does something on a phone. */
export const setKeepScreenOn = (on: boolean) => invoke<void>('set_keep_screen_on', { on })
/** Only does something on a phone. */
export const setHeadsetButton = (on: boolean) => invoke<void>('set_headset_button', { on })
/** Does nothing if the engine already runs. */
export const startRadio = (saved: Saved) => invoke<void>('start_radio', { saved })
export const stopRadio = () => invoke<void>('stop_radio')
/** Talks while `key`, a `KeyboardEvent.code`, is held in any app; `null` stops it. Desktop only. */
export const setTalkShortcut = (key: string | null) => invoke<void>('set_talk_shortcut', { key })
/** Why the talk key can't work while another app is in front, or `null` if it can. */
export const talkShortcutLimit = () => invoke<string | null>('talk_shortcut_limit')
/** Snapshots only flow while the window is on screen. */
export const setOnScreen = (on: boolean) => invoke<void>('set_on_screen', { on })

export const snapshot = () => invoke<Snapshot>('snapshot')
export const listDevices = () => invoke<Devices>('list_devices')
export const setTransmitting = (on: boolean) => invoke<void>('set_transmitting', { on })
export const setMuted = (muted: boolean) => invoke<void>('set_muted', { muted })
export const setVolume = (volume: number) => invoke<void>('set_volume', { volume })
export const setBeeps = (on: boolean) => invoke<void>('set_beeps', { on })
export const setHalfDuplex = (on: boolean) => invoke<void>('set_half_duplex', { on })
/** A short tone on our own speaker. */
export const playTestSound = () => invoke<void>('play_test_sound')
/** A blank name goes back to the device's own. */
export const setDisplayName = (name: string) => invoke<void>('set_display_name', { name })
/** The name used when none is typed: the computer's, or the phone's. */
export const defaultName = () => invoke<string>('default_name')
/** `null` follows the system default. */
export const setDevice = (direction: Direction, name: string | null) =>
  invoke<void>('set_device', { direction, name })
export const setNoiseSuppression = (level: Strength) =>
  invoke<void>('set_noise_suppression', { level })
export const setAutoLevel = (on: boolean) => invoke<void>('set_auto_level', { on })
export const setClarity = (level: Strength) => invoke<void>('set_clarity', { level })
export const setMuteNearby = (on: boolean) => invoke<void>('set_mute_nearby', { on })
export const setPeerMuted = (peer: string, muted: boolean) =>
  invoke<void>('set_peer_muted', { peer, muted })
/** Calls a peer at a typed address; resolves to the address as the engine writes it. */
export const addPeer = (address: string) => invoke<string>('add_peer', { address })
/** Checks a typed address with the radio on or off; resolves to it as the engine writes it. */
export const checkPeer = (address: string) => invoke<string>('check_peer', { address })
export const removePeer = (address: string) => invoke<void>('remove_peer', { address })

/** An empty or missing passphrase makes the channel open. */
export const setChannel = (channel: number, passphrase?: string) =>
  invoke<void>('set_channel', { channel, passphrase: passphrase || null })

export const onSnapshot = (handler: (snapshot: Snapshot) => void): Promise<UnlistenFn> =>
  listen<Snapshot>('engine-snapshot', (message) => handler(message.payload))

/** Fires once, with the reason, when the engine stops while the app runs. */
export const onStopped = (handler: (why: string) => void): Promise<UnlistenFn> =>
  listen<string>('engine-stopped', (message) => handler(message.payload))

export const onEvent = (handler: (event: EngineEvent) => void): Promise<UnlistenFn> =>
  listen<EngineEvent>('engine-event', (message) => handler(message.payload))
