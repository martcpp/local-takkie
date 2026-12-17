// The one place screens read engine state from and change it through. It
// follows the engine by itself, so no screen has to poll.

import { SvelteMap } from 'svelte/reactivity'

import * as engine from './engine'
import { DEFAULT_TALK_KEY, keyName, talkKeyProblem } from './keys'
import {
  SAVED,
  asStrength,
  initial,
  isShortPassphrase,
  micGate,
  peersFrom,
  savedFrom,
  withAccess,
  withEvent,
  withNote,
  withCall,
  withProblem,
  withSnapshot,
  withoutCall,
  type AppState,
} from './state'

let state = $state<AppState>(initial())

// This session's passphrases, by channel. Kept in memory only.
const secrets = new SvelteMap<number, string>()

/** Whether a passphrase was set for `channel` in this session. */
export const hasPassphrase = (channel: number) => secrets.has(channel)

export const app = {
  get snapshot() {
    return state.snapshot
  },
  get problem() {
    return state.problem
  },
  get access() {
    return state.access
  },
  get log() {
    return state.log
  },
  get calls() {
    return state.calls
  },
}

function note(text: string) {
  state = withNote(state, text, Date.now())
}

async function ask(action: Promise<void>) {
  try {
    await action
  } catch (problem) {
    note(String(problem))
  }
}

/** Starts following the engine. Call the result to stop. */
export async function connect(): Promise<() => void> {
  const stops = await Promise.all([
    engine.onSnapshot((snapshot) => {
      state = withSnapshot(state, snapshot, Date.now())
    }),
    engine.onEvent((event) => {
      state = withEvent(state, event, Date.now())
    }),
    engine.onStopped((why) => {
      state = withProblem(state, why)
    }),
  ])
  if (keepsScreenOn) {
    await ask(engine.setKeepScreenOn(true))
  }
  if (!headsetTalks) {
    await ask(engine.setHeadsetButton(false))
  }
  if (!onPhone) {
    await followTalkKey()
  }
  await begin(engine.permissions())
  return () => stops.forEach((stop) => stop())
}

// Starts the radio if the microphone is allowed. Snapshots only flow while
// the engine runs, so one is asked for here to learn why it doesn't.
async function begin(asked: Promise<engine.Access>) {
  try {
    state = withAccess(state, await asked)
    if (state.access && micGate(state.access) === 'ready') {
      await engine.startRadio(savedFrom(localStorage))
      await restoreVoice()
      const started = await engine.snapshot()
      state = withSnapshot(state, started, Date.now())
      // A restarted radio starts open, so put back the passphrase set earlier.
      const secret = secrets.get(started.channel)
      if (secret && !started.private) {
        await ask(engine.setChannel(started.channel, secret))
      }
    }
  } catch (problem) {
    state = withProblem(state, String(problem))
  }
}

/** Shows the system's permission prompt, and starts the radio if allowed. */
export const allowMicrophone = () => begin(engine.requestPermissions())

/**
 * Tells the app whether the window is on screen. Coming back, it shows the
 * current state at once: a fresh snapshot, the reason the radio stopped
 * meanwhile, or the radio starting because the microphone is now allowed.
 */
export async function shown(visible: boolean) {
  await ask(engine.setOnScreen(visible))
  if (!visible) {
    return
  }
  if (state.access && micGate(state.access) !== 'ready') {
    await begin(engine.permissions())
  } else if (state.snapshot) {
    try {
      state = withSnapshot(state, await engine.snapshot(), Date.now())
    } catch (problem) {
      state = withProblem(state, String(problem))
    }
  }
}

export const openAppSettings = () => ask(engine.openAppSettings())

const KEEP_SCREEN_ON = 'keep-screen-on'

/** Phone-only options are shown when this is true. */
export const onPhone = /Android/i.test(navigator.userAgent)

let keepsScreenOn = $state(localStorage.getItem(KEEP_SCREEN_ON) === 'yes')

export const screen = {
  get keptOn() {
    return keepsScreenOn
  },
}

const HEADSET_BUTTON = 'headset-button'

// On unless turned off: it is what most people with a headset want.
let headsetTalks = $state(localStorage.getItem(HEADSET_BUTTON) !== 'no')

export const headset = {
  get talks() {
    return headsetTalks
  },
}

/**
 * Lets the headset button talk (a click starts, the next click stops), or
 * gives it back to whatever plays music. Remembered.
 */
export async function setHeadsetButton(on: boolean) {
  headsetTalks = on
  localStorage.setItem(HEADSET_BUTTON, on ? 'yes' : 'no')
  await ask(engine.setHeadsetButton(on))
}

/** Keeps the screen from sleeping while the app is in front, and remembers it. */
export async function setKeepScreenOn(on: boolean) {
  keepsScreenOn = on
  localStorage.setItem(KEEP_SCREEN_ON, on ? 'yes' : 'no')
  await ask(engine.setKeepScreenOn(on))
}

/** Starts the radio again after it was turned off or failed to start. */
export const turnOn = () => begin(engine.permissions())

/** Joins `channel`, with the passphrase it had earlier in this session. */
export async function switchChannel(channel: number) {
  if (channel === state.snapshot?.channel) {
    return
  }
  const secret = secrets.get(channel)
  note(`Channel ${channel}${secret ? ' (private)' : ''}`)
  await ask(engine.setChannel(channel, secret))
}

/** Makes `channel` private, or open again with an empty passphrase; it takes effect once tuned in. */
export async function setPassphrase(channel: number, passphrase: string) {
  if (passphrase) {
    secrets.set(channel, passphrase)
    if (isShortPassphrase(passphrase)) {
      note('That passphrase is short and easy to guess, a few words are safer')
    }
    note(`Channel ${channel} is now private`)
  } else {
    secrets.delete(channel)
    note(`Channel ${channel} is open again`)
  }
  if (channel === state.snapshot?.channel) {
    await ask(engine.setChannel(channel, passphrase))
  }
}

/** Calls a peer at `address`. Returns why it can't be called, or `null`. */
export async function addPeer(address: string): Promise<string | null> {
  try {
    state = withCall(state, await engine.addPeer(address), Date.now())
    return null
  } catch (problem) {
    return String(problem)
  }
}

export const dismissCall = (addr: string) => {
  state = withoutCall(state, addr)
}

let manualPeers = $state(peersFrom(localStorage.getItem(SAVED.peers)))

/** The addresses kept in Settings, called whenever the radio runs. */
export const network = {
  get peers() {
    return manualPeers
  },
}

function keepPeers(peers: string[]) {
  manualPeers = peers
  localStorage.setItem(SAVED.peers, JSON.stringify(peers))
}

/** Keeps a typed address and calls it now if the radio is on. Returns why it was refused, or `null`. */
export async function rememberPeer(typed: string): Promise<string | null> {
  let addr: string
  try {
    addr = await engine.checkPeer(typed)
  } catch (problem) {
    return String(problem)
  }
  if (manualPeers.includes(addr)) {
    return `${addr} is on the list already.`
  }
  keepPeers([...manualPeers, addr])
  // A stopped radio calls it when it starts.
  if (state.snapshot) {
    await addPeer(addr)
  }
  return null
}

/** Takes an address off the list and stops calling it. */
export async function forgetPeer(addr: string) {
  keepPeers(manualPeers.filter((one) => one !== addr))
  state = withoutCall(state, addr)
  if (state.snapshot) {
    await ask(engine.removePeer(addr))
  }
}

export const setTransmitting = (on: boolean) => ask(engine.setTransmitting(on))
export const setPeerMuted = (peer: string, muted: boolean) => ask(engine.setPeerMuted(peer, muted))
export const setMuted = (muted: boolean) => ask(engine.setMuted(muted))
export const setVolume = (volume: number) => ask(engine.setVolume(volume))

const SETTINGS = '#settings'

let settingsOpen = $state(location.hash === SETTINGS)
// Whether going back in history leads to the radio.
let fromRadio = false

window.addEventListener('hashchange', () => {
  settingsOpen = location.hash === SETTINGS
  if (!settingsOpen) {
    fromRadio = false
  }
})

export const page = {
  get settings() {
    return settingsOpen
  },
}

/** Shows Settings as a history entry, so the phone's back gesture leaves it. */
export function openSettings() {
  fromRadio = true
  location.hash = SETTINGS
}

export function closeSettings() {
  if (fromRadio) {
    history.back()
    return
  }
  history.replaceState(null, '', location.pathname + location.search)
  settingsOpen = false
}

function remember(key: string, value: string | null) {
  if (value === null) {
    localStorage.removeItem(key)
  } else {
    localStorage.setItem(key, value)
  }
}

const yesNo = (on: boolean) => (on ? 'yes' : 'no')

let chosenInput = $state(localStorage.getItem(SAVED.inputDevice))
let chosenOutput = $state(localStorage.getItem(SAVED.outputDevice))

/** The microphone and speaker picked in Settings; `null` follows the system. */
export const chosen = {
  get input() {
    return chosenInput
  },
  get output() {
    return chosenOutput
  },
}

/** Renames us at once. Empty goes back to the device's own name. Remembered. */
export async function setDisplayName(name: string) {
  const typed = name.trim()
  remember(SAVED.name, typed || null)
  // A stopped radio picks it up when it starts.
  if (state.snapshot) {
    await ask(engine.setDisplayName(typed))
  }
}

/** Picks a microphone or speaker, or `null` for the system default. Remembered. */
export async function setDevice(direction: engine.Direction, name: string | null) {
  if (direction === 'input') {
    chosenInput = name
  } else {
    chosenOutput = name
  }
  remember(direction === 'input' ? SAVED.inputDevice : SAVED.outputDevice, name)
  if (state.snapshot) {
    await ask(engine.setDevice(direction, name))
  }
}

/** The microphones and speakers to pick from, or why they can't be listed. */
export async function listDevices(): Promise<engine.Devices | string> {
  try {
    return await engine.listDevices()
  } catch (problem) {
    return String(problem)
  }
}

/** The name used when none is typed, or `''` if it can't be found. */
export const defaultName = () => engine.defaultName().catch(() => '')

export const playTestSound = () => ask(engine.playTestSound())

/** Quiets the speaker while we talk, or not. Remembered. */
export async function setHalfDuplex(on: boolean) {
  localStorage.setItem(SAVED.halfDuplex, yesNo(on))
  await ask(engine.setHalfDuplex(on))
}

/** Beeps on or off. Remembered. */
export async function setBeeps(on: boolean) {
  localStorage.setItem(SAVED.beeps, yesNo(on))
  await ask(engine.setBeeps(on))
}

const NOISE = 'noise-suppression'
const AUTO_LEVEL = 'auto-level'
const CLARITY = 'clarity'
const MUTE_NEARBY = 'mute-nearby'

// The radio starts with its defaults, so what was chosen is set again.
async function restoreVoice() {
  const noise = asStrength(localStorage.getItem(NOISE))
  if (noise) {
    await ask(engine.setNoiseSuppression(noise))
  }
  const level = localStorage.getItem(AUTO_LEVEL)
  if (level) {
    await ask(engine.setAutoLevel(level === 'yes'))
  }
  const clarity = asStrength(localStorage.getItem(CLARITY))
  if (clarity) {
    await ask(engine.setClarity(clarity))
  }
  if (localStorage.getItem(MUTE_NEARBY) === 'no') {
    await ask(engine.setMuteNearby(false))
  }
}

/** Leaves people in the same room unplayed, or plays everyone. Remembered. */
export async function setMuteNearby(on: boolean) {
  localStorage.setItem(MUTE_NEARBY, on ? 'yes' : 'no')
  await ask(engine.setMuteNearby(on))
}

/** How hard background noise is removed from the microphone. Remembered. */
export async function setNoiseSuppression(level: engine.Strength) {
  localStorage.setItem(NOISE, level)
  await ask(engine.setNoiseSuppression(level))
}

/** Brings quiet and loud talkers to the same level, or not. Remembered. */
export async function setAutoLevel(on: boolean) {
  localStorage.setItem(AUTO_LEVEL, on ? 'yes' : 'no')
  await ask(engine.setAutoLevel(on))
}

/** How much the part of the voice that carries words is lifted. Remembered. */
export async function setClarity(level: engine.Strength) {
  localStorage.setItem(CLARITY, level)
  await ask(engine.setClarity(level))
}

const TALK_KEY = 'talk-key'
const TALK_IN_BACKGROUND = 'talk-in-background'

let talkKeyCode = $state(localStorage.getItem(TALK_KEY) ?? DEFAULT_TALK_KEY)
let inBackground = $state(localStorage.getItem(TALK_IN_BACKGROUND) === 'yes')
let backgroundLimit = $state<string | null>(null)
let backgroundProblem = $state<string | null>(null)

/** The talk key, and whether it also works while another app is in front. */
export const talking = {
  /** A `KeyboardEvent.code`. */
  get code() {
    return talkKeyCode
  },
  get inBackground() {
    return inBackground
  },
  /** Why this system can't have it in the background at all. */
  get limit() {
    return backgroundLimit
  },
  /** Why it isn't working in the background right now. */
  get problem() {
    return backgroundProblem
  },
}

async function followTalkKey() {
  try {
    backgroundLimit = await engine.talkShortcutLimit()
  } catch (problem) {
    backgroundLimit = String(problem)
  }
  await applyShortcut()
}

// The choice is kept even when the key can't be had, so picking another fixes it.
async function applyShortcut() {
  const wanted = inBackground && !backgroundLimit
  const problem = wanted ? talkKeyProblem(talkKeyCode, true) : null
  try {
    await engine.setTalkShortcut(wanted && !problem ? talkKeyCode : null)
    backgroundProblem = problem
  } catch (failed) {
    backgroundProblem = `${keyName(talkKeyCode)} can’t be used in the background: ${failed}`
  }
}

/** Makes `code` the talk key, or says why it can't be. Remembered. */
export async function setTalkKey(code: string): Promise<string | null> {
  const problem = talkKeyProblem(code, inBackground && !backgroundLimit)
  if (problem) {
    return problem
  }
  talkKeyCode = code
  localStorage.setItem(TALK_KEY, code)
  await applyShortcut()
  return null
}

/** Lets the talk key work while another app is in front, or not. Remembered. */
export async function setTalkInBackground(on: boolean) {
  inBackground = on
  localStorage.setItem(TALK_IN_BACKGROUND, yesNo(on))
  await applyShortcut()
}
