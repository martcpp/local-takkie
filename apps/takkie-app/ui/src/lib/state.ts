// What the screens show, and how engine messages change it. Plain functions
// with no Svelte or Tauri in them, so they can be tested by themselves.

import type {
  Access,
  Device,
  EngineEvent,
  MicAdvice,
  Peer,
  Route,
  Saved,
  Snapshot,
  Strength,
} from './engine'

export type LogLine = { at: number; text: string }

export type AppState = {
  /** The latest engine state, or `null` before the first one arrives. */
  snapshot: Snapshot | null
  /** Why the engine isn't running, if it isn't. */
  problem: string | null
  /** What the user has allowed, or `null` before we have asked the system. */
  access: Access | null
  /** Newest last. */
  log: LogLine[]
  /** Addresses added by hand that nobody has answered from yet. */
  calls: Call[]
}

/** An address added by hand: when, and whether it has waited too long for an answer. */
export type Call = { addr: string; at: number; late: boolean }

/** How long an added address has to answer before the screen says nobody did. */
export const ANSWER_WITHIN = 10_000

export const MAX_LOG = 100

export const initial = (): AppState => ({
  snapshot: null,
  problem: null,
  access: null,
  log: [],
  calls: [],
})

/** Takes the newest snapshot, and logs it when the network comes or goes. */
export function withSnapshot(state: AppState, snapshot: Snapshot, at = 0): AppState {
  const next = { ...state, snapshot, problem: null, calls: followCalls(state.calls, snapshot.peers, at) }
  const was = state.snapshot?.network ?? true
  if (was === snapshot.network) {
    return next
  }
  return withNote(next, snapshot.network ? 'Back on the network' : NO_NETWORK, at)
}

/** What to show while there is no network for other takkies to be on. */
export const OFFLINE = 'No Wi-Fi or local network'
export const NO_NETWORK = `${OFFLINE}. Others can’t be found until it is back.`

// A stopped engine forgets the addresses it was calling.
export function withProblem(state: AppState, problem: string): AppState {
  return { ...state, snapshot: null, problem, calls: [] }
}

/** Starts waiting for an answer from `addr`, unless we are already. */
export function withCall(state: AppState, addr: string, at: number): AppState {
  if (state.calls.some((call) => call.addr === addr)) {
    return state
  }
  return withNote({ ...state, calls: [...state.calls, { addr, at, late: false }] }, `Calling ${addr}`, at)
}

/** Stops showing the call to `addr`. The engine keeps calling it. */
export function withoutCall(state: AppState, addr: string): AppState {
  return { ...state, calls: state.calls.filter((call) => call.addr !== addr) }
}

/** Drops the calls someone answered from and marks the ones that waited too long. */
export function followCalls(calls: Call[], peers: Peer[], now: number): Call[] {
  const next = calls
    .filter((call) => !peers.some((peer) => peer.addr === call.addr))
    .map((call) => ({ ...call, late: now - call.at >= ANSWER_WITHIN }))
  const same = next.length === calls.length && next.every((call, at) => call.late === calls[at].late)
  return same ? calls : next
}

export function withAccess(state: AppState, access: Access): AppState {
  return { ...state, access }
}

/**
 * What to do about the microphone: nothing, show the system prompt, or send
 * the user to the settings because the system won't prompt again.
 */
export function micGate(access: Access): 'ready' | 'ask' | 'settings' {
  switch (access.microphone) {
    case 'granted':
      return 'ready'
    case 'denied':
      return 'settings'
    default:
      return 'ask'
  }
}

/** A line of our own in the log, such as a command that failed. */
export function withNote(state: AppState, text: string, at: number): AppState {
  return { ...state, log: [...state.log, { at, text }].slice(-MAX_LOG) }
}

/** The peer's name, or its id while it has none. */
export function label(peers: Peer[], id: string): string {
  return peers.find((peer) => peer.id === id)?.name || id
}

/** One line for the event log, or `null` for events that aren't worth one. */
export function describe(event: EngineEvent, peers: Peer[]): string | null {
  switch (event.type) {
    case 'peerJoined':
      return `${event.peer.name || event.peer.id} joined (channel ${event.peer.channel})`
    case 'peerUpdated':
      return `${event.peer.name || event.peer.id} is on channel ${event.peer.channel}`
    case 'peerLeft':
      return `${label(peers, event.id)} left`
    case 'talkStarted':
    case 'talkStopped':
      return null
    case 'wrongPassphrase':
      return `${label(peers, event.id)} uses another passphrase. You can't hear each other.`
    case 'deviceStarted':
      return `${event.direction === 'input' ? 'Microphone' : 'Speaker'}: ${event.description}`
    case 'deviceLost':
      return `${event.direction === 'input' ? 'Microphone' : 'Speaker'} lost, retrying`
    case 'warning':
      return event.text
  }
}

function peersAfter(peers: Peer[], event: EngineEvent): Peer[] {
  const patch = (id: string, change: Partial<Peer>) =>
    peers.map((peer) => (peer.id === id ? { ...peer, ...change } : peer))
  switch (event.type) {
    case 'peerJoined':
    case 'peerUpdated':
      return [...peers.filter((peer) => peer.id !== event.peer.id), event.peer].sort((a, b) =>
        a.id.localeCompare(b.id),
      )
    case 'peerLeft':
      return peers.filter((peer) => peer.id !== event.id)
    case 'talkStarted':
      return patch(event.id, { talking: true })
    case 'talkStopped':
      return patch(event.id, { talking: false })
    case 'wrongPassphrase':
      return patch(event.id, { mismatch: true })
    default:
      return peers
  }
}

/**
 * Applies an event right away, so the screen doesn't wait for the next
 * snapshot, and adds its line to the log.
 */
export function withEvent(state: AppState, event: EngineEvent, at: number): AppState {
  const before = state.snapshot?.peers ?? []
  const text = describe(event, before)
  const log = text === null ? state.log : [...state.log, { at, text }].slice(-MAX_LOG)
  const snapshot = state.snapshot && { ...state.snapshot, peers: peersAfter(before, event) }
  return { ...state, snapshot, log }
}

/** How many others are on `channel`. */
export function onChannel(peers: Peer[], channel: number): number {
  return peers.filter((peer) => peer.channel === channel).length
}

/** The TX and RX lamps: we transmit; someone on our channel talks. */
export function lamps(snapshot: Snapshot): { tx: boolean; rx: boolean } {
  return {
    tx: snapshot.transmitting,
    rx: snapshot.peers.some((peer) => peer.talking && peer.channel === snapshot.channel),
  }
}

export type DisplayState = 'standby' | 'receiving' | 'transmitting'

export type Display = {
  state: DisplayState
  /** Others on our channel. */
  here: number
  /** What is happening, in one line. */
  line: string
  /** The line asks for something to be fixed. */
  warning: boolean
  /** Lit segments of the microphone meter. */
  lit: number
}

export const METER_SEGMENTS = 24

export const NO_MIC = 'The microphone isn’t running'

/** What the display shows: one state, and the most useful line for it. */
export function display(snapshot: Snapshot): Display {
  const mine = ordered(snapshot.peers, snapshot.channel).filter(
    (peer) => peer.channel === snapshot.channel,
  )
  const talkers = mine.filter((peer) => peer.talking).map((peer) => peer.name || peer.id)
  const others = talkers.length === 1 ? talkers[0] : `${talkers[0]} and ${talkers.length - 1} more`
  const base = { here: mine.length, lit: Math.round(meter(snapshot.mic.peak) * METER_SEGMENTS) }
  const mic = micWarning(snapshot.micAdvice)
  const show = (state: DisplayState, line: string, warning = false): Display => ({
    ...base,
    state,
    line,
    warning,
  })

  if (snapshot.transmitting) {
    if (mic) {
      return show('transmitting', mic, true)
    }
    return show(
      'transmitting',
      talkers.length > 0
        ? `You and ${others} are talking`
        : `You are talking on channel ${snapshot.channel}`,
    )
  }
  if (talkers.length > 0) {
    return show('receiving', `${others} ${talkers.length === 1 ? 'is' : 'are'} talking`)
  }
  const mismatch = mine.find((peer) => peer.mismatch)
  const problem = !snapshot.network
    ? OFFLINE
    : snapshot.inputDevice === null
      ? NO_MIC
      : (mic ?? (mismatch && `${mismatch.name || mismatch.id} uses a different passphrase`))
  if (problem) {
    return show('standby', problem, true)
  }
  return show(
    'standby',
    mine.length === 0 ? 'Nobody else here yet' : `Channel ${snapshot.channel} is free`,
  )
}

/** A peak level as a meter position from 0 to 1, on a 60 dB scale. */
export function meter(peak: number): number {
  if (!(peak > 0.001)) {
    return 0
  }
  return Math.min(1, Math.max(0, (20 * Math.log10(peak) + 60) / 60))
}

const ROUTES: Record<Route, string> = {
  speaker: 'Phone speaker',
  wired: 'Wired headset',
  bluetooth: 'Bluetooth',
}

/**
 * Where sound comes out, in words. A phone reports its route; a computer
 * names the device it opened, without the stream settings in brackets.
 */
const STRENGTHS: Strength[] = ['off', 'normal', 'strong']

/** The strength after `now`, for a button that steps through them. */
export function nextStrength(now: Strength): Strength {
  return STRENGTHS[(STRENGTHS.indexOf(now) + 1) % STRENGTHS.length]
}

/** A remembered strength, or `null` for anything else that was stored. */
export function asStrength(stored: string | null): Strength | null {
  return STRENGTHS.find((strength) => strength === stored) ?? null
}

/** What to tell the person about their microphone, if anything. */
export function micWarning(advice: MicAdvice): string | null {
  switch (advice) {
    case 'clipping':
      return 'Microphone too loud: move back a little'
    case 'quiet':
      return 'Microphone too quiet: move closer'
    default:
      return null
  }
}

export function outputLabel(snapshot: Snapshot): string | null {
  if (snapshot.route) {
    return ROUTES[snapshot.route]
  }
  return withoutStream(snapshot.outputDevice)
}

/** The microphone in use, without the stream settings in brackets. */
export const inputLabel = (snapshot: Snapshot) => withoutStream(snapshot.inputDevice)

const withoutStream = (description: string | null) =>
  description?.replace(/\s*\([^()]*\)\s*$/, '') || null

/** Passphrases shorter than this get a warning. */
export const SHORT_PASSPHRASE = 12

/** Whether a passphrase is short enough to warn about, counting characters, not bytes. */
export const isShortPassphrase = (passphrase: string) =>
  passphrase.length > 0 && [...passphrase].length < SHORT_PASSPHRASE

/** A channel as the radio writes it: 04, 10. */
export const twoDigits = (channel: number) => String(channel).padStart(2, '0')

export type PeerState = 'mismatch' | 'muted' | 'nearby' | 'talking' | 'idle'

/** The one thing a row in the people list says about `peer`, most important first. */
export function peerState(peer: Peer, muteNearby: boolean): PeerState {
  if (peer.mismatch) {
    return 'mismatch'
  }
  if (peer.muted) {
    return 'muted'
  }
  // Only worth saying when the room echo guard is what keeps them quiet.
  if (peer.nearby && muteNearby) {
    return 'nearby'
  }
  return peer.talking ? 'talking' : 'idle'
}

/** The words for each row state, with a shorter form for a phone where it needs one. */
export const PEER_LINES: Record<PeerState, { line: string; short?: string }> = {
  mismatch: {
    line: 'Different passphrase. You can’t hear each other.',
    short: 'Wrong passphrase',
  },
  muted: { line: 'Muted' },
  nearby: { line: 'In the room' },
  talking: { line: 'Talking' },
  idle: { line: 'Idle' },
}

/** Your channel first, then by name, nameless ones last. */
export function ordered(peers: Peer[], channel: number): Peer[] {
  const rank = (peer: Peer) => [peer.channel === channel ? 0 : 1, peer.name ? 0 : 1] as const
  return [...peers].sort((a, b) => {
    const [aChannel, aNamed] = rank(a)
    const [bChannel, bNamed] = rank(b)
    return (
      aChannel - bChannel ||
      aNamed - bNamed ||
      a.name.toLowerCase().localeCompare(b.name.toLowerCase()) ||
      a.id.localeCompare(b.id)
    )
  })
}

/** Where Settings keeps each choice in local storage. */
export const SAVED = {
  name: 'display-name',
  inputDevice: 'input-device',
  outputDevice: 'output-device',
  halfDuplex: 'half-duplex',
  beeps: 'beeps',
  peers: 'manual-peers',
} as const

const readYesNo = (stored: string | null) => (stored === null ? null : stored === 'yes')

/** What the radio starts with: the choices Settings kept. */
export function savedFrom(storage: Pick<Storage, 'getItem'>): Saved {
  return {
    name: storage.getItem(SAVED.name),
    inputDevice: storage.getItem(SAVED.inputDevice),
    outputDevice: storage.getItem(SAVED.outputDevice),
    halfDuplex: readYesNo(storage.getItem(SAVED.halfDuplex)),
    beeps: readYesNo(storage.getItem(SAVED.beeps)),
    peers: peersFrom(storage.getItem(SAVED.peers)),
  }
}

/** The manual peers kept in storage. Anything unreadable counts as none. */
export function peersFrom(stored: string | null): string[] {
  try {
    const kept: unknown = JSON.parse(stored ?? '[]')
    return Array.isArray(kept) ? kept.filter((one): one is string => typeof one === 'string') : []
  } catch {
    return []
  }
}

/** The first choice in a device picker. */
export function systemDefault(devices: Device[]): string {
  const named = devices.find((device) => device.isDefault)
  return named ? `System default (${named.name})` : 'System default'
}

export type Choice = { name: string; missing: boolean }

/** A picker's devices. A chosen one that is unplugged stays, marked as such. */
export function choices(devices: Device[], chosen: string | null): Choice[] {
  const listed = devices.map(({ name }) => ({ name, missing: false }))
  const gone = chosen !== null && !devices.some(({ name }) => name === chosen)
  return gone ? [...listed, { name: chosen, missing: true }] : listed
}
