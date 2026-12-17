// Dev only: `npm run dev`, then /preview.html?scene=rx, with #settings for
// Settings. The real screens on a pretend engine, to look at them without
// Rust, a microphone or a network.

import { emit } from '@tauri-apps/api/event'
import { mockIPC } from '@tauri-apps/api/mocks'

import type { Peer, Snapshot, Strength } from './lib/engine'

const peer = (id: string, name: string, channel: number, change: Partial<Peer> = {}): Peer => ({
  id,
  name,
  channel,
  addr: `192.168.1.${parseInt(id, 16) % 200}:50211`,
  talking: false,
  seenMs: 400,
  mismatch: false,
  nearby: false,
  muted: false,
  ...change,
})

const everyone = [
  peer('a1', 'mira-laptop', 4, { talking: true }),
  peer('b2', 'pixel-7a', 4),
  peer('c3', 'dock-tablet', 4, { mismatch: true }),
  peer('d4', 'kitchen-mac', 1),
  peer('e5', 'field-phone', 7),
  peer('f6', 'warehouse-2', 7),
]

const base: Snapshot = {
  id: '00ff',
  name: 'studio-pc',
  address: '192.168.1.24:50211',
  channel: 4,
  private: true,
  transmitting: false,
  latched: false,
  muted: false,
  halfDuplex: true,
  beeps: false,
  noiseSuppression: 'normal',
  autoLevel: true,
  clarity: 'normal',
  micAdvice: 'fine',
  muteNearby: true,
  volume: 0.8,
  mic: { rms: 0, peak: 0 },
  speaker: { rms: 0, peak: 0 },
  bufferMs: 60,
  inputDevice: 'Built-in Microphone',
  outputDevice: 'Built-in Speakers',
  network: true,
  route: null,
  peers: everyone,
}

const scenes: Record<string, Partial<Snapshot>> = {
  rx: {},
  tx: { transmitting: true, peers: everyone.map((one) => ({ ...one, talking: false })) },
  latched: { transmitting: true, latched: true, peers: everyone.map((one) => ({ ...one, talking: false })) },
  duplex: { halfDuplex: false },
  standby: { channel: 2, private: false },
  alone: { channel: 2, private: false, peers: [] },
  offline: { network: false, address: null, peers: [] },
  nomic: { inputDevice: null },
  loud: { micAdvice: 'clipping' },
  room: { peers: everyone.map((one) => (one.id === 'b2' ? { ...one, nearby: true } : one)) },
  muted: { peers: everyone.map((one) => (one.id === 'b2' ? { ...one, muted: true } : one)) },
  empty: { channel: 3, private: false },
  wayland: {},
}

const scene = new URLSearchParams(location.search).get('scene') ?? 'rx'
// The microphone question, before any snapshot: ?scene=ask or ?scene=refused.
const microphone = scene === 'ask' ? 'prompt' : scene === 'refused' ? 'denied' : 'granted'
let live = microphone === 'granted'
let now: Snapshot = { ...base, ...scenes[scene] }
let testTone = 0

function change(next: Partial<Snapshot>) {
  now = { ...now, ...next }
}

type Args = Record<string, unknown>

const commands: Record<string, (args: Args) => unknown> = {
  'plugin:app|version': () => '0.2.0-preview',
  start_radio: () => {
    live = true
  },
  permissions: () => ({ microphone, notifications: 'granted' }),
  request_permissions: () => ({ microphone: 'granted', notifications: 'granted' }),
  snapshot: () => now,
  list_devices: () => ({
    inputs: [
      { name: 'Built-in Microphone', isDefault: true },
      { name: 'USB Headset Microphone', isDefault: false },
    ],
    outputs: [
      { name: 'Built-in Speakers', isDefault: true },
      { name: 'USB Headset', isDefault: false },
    ],
  }),
  default_name: () => 'studio-pc',
  set_display_name: ({ name }) => change({ name: String(name).trim() || 'studio-pc' }),
  set_device: ({ direction, name }) =>
    change(
      direction === 'input'
        ? { inputDevice: String(name ?? 'Built-in Microphone') }
        : { outputDevice: String(name ?? 'Built-in Speakers') },
    ),
  set_half_duplex: ({ on }) => change({ halfDuplex: Boolean(on) }),
  play_test_sound: () => {
    testTone = 4
  },
  set_transmitting: ({ on }) => change({ transmitting: Boolean(on) }),
  set_channel: ({ channel, passphrase }) =>
    change({ channel: Number(channel), private: Boolean(passphrase) }),
  set_muted: ({ muted }) => change({ muted: Boolean(muted) }),
  set_volume: ({ volume }) => change({ volume: Number(volume) }),
  set_beeps: ({ on }) => change({ beeps: Boolean(on) }),
  set_noise_suppression: ({ level }) => change({ noiseSuppression: level as Strength }),
  set_auto_level: ({ on }) => change({ autoLevel: Boolean(on) }),
  set_clarity: ({ level }) => change({ clarity: level as Strength }),
  set_mute_nearby: ({ on }) => change({ muteNearby: Boolean(on) }),
  add_peer: ({ address }) => String(address).trim(),
  check_peer: ({ address }) => {
    const typed = String(address).trim()
    if (!/^\d{1,3}(\.\d{1,3}){3}:\d{1,5}$/.test(typed)) {
      throw 'That isn’t an address. Type it like 192.168.1.24:50211.'
    }
    return typed
  },
  remove_peer: () => {},
  set_peer_muted: ({ peer: id, muted }) =>
    change({ peers: now.peers.map((one) => (one.id === id ? { ...one, muted: Boolean(muted) } : one)) }),
  talk_shortcut_limit: () =>
    scene === 'wayland' ? 'Wayland doesn’t let apps listen for keys in the background.' : null,
  // Pause stands for a key another app already has.
  set_talk_shortcut: ({ key }) => {
    if (key === 'Pause') {
      throw 'HotKey already registered'
    }
  },
}

mockIPC(
  (command, payload) => {
    const handle = commands[command]
    return handle ? handle((payload ?? {}) as Args) : null
  },
  { shouldMockEvents: true },
)

let tick = 0
setInterval(() => {
  if (!live) {
    return
  }
  tick += 1
  const voice = now.transmitting ? 0.25 + 0.2 * Math.abs(Math.sin(tick / 3)) : 0.002
  const heard = now.peers.some((one) => one.talking && one.channel === now.channel)
  const played = testTone > 0 ? 0.5 : heard ? 0.15 + 0.1 * Math.abs(Math.cos(tick / 2)) : 0
  testTone = Math.max(0, testTone - 1)
  void emit('engine-snapshot', {
    ...now,
    mic: { rms: voice / 3, peak: voice },
    speaker: { rms: played / 3, peak: played },
  })
}, 100)

void import('./main')
