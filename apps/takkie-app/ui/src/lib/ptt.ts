// When the talk key means "talk". Kept apart from the button so it can be
// tested without a browser.

import type { Snapshot } from './engine'
import { forRadio, type KeyTarget } from './keys'
import { NO_MIC, OFFLINE } from './state'

/**
 * The talk key talks anywhere in the window, except while typing or with a
 * dialog open. That includes when a button has focus: Enter still presses it.
 */
export function keyTalks(code: string, talkKey: string, target: KeyTarget | null): boolean {
  return code === talkKey && forRadio(target)
}

/** How long the phone buzzes when talking starts and stops, in ms. */
export function buzz(talking: boolean): number {
  return talking ? 30 : 15
}

/** Why talking isn't possible right now, or `null` when it is. */
export function blocked({ network, inputDevice }: Pick<Snapshot, 'network' | 'inputDevice'>): string | null {
  if (!network) {
    return OFFLINE
  }
  return inputDevice === null ? NO_MIC : null
}

export type KeyState = 'resting' | 'held' | 'latched' | 'blocked'

/** What the talk key shows. */
export interface TalkKey {
  state: KeyState
  label: string
  /** The line under the label. */
  hint: string
}

/** The talk key for `snapshot`. `held` is our own press, ahead of the next snapshot. */
export function talkKey(snapshot: Snapshot, held: boolean): TalkKey {
  if (held || (snapshot.transmitting && !snapshot.latched)) {
    const hint = snapshot.halfDuplex ? 'Speaker muted while you talk' : 'Release to stop'
    return { state: 'held', label: 'Transmitting', hint }
  }
  if (snapshot.transmitting) {
    return { state: 'latched', label: 'On air', hint: 'Click the headset button to stop' }
  }
  const reason = blocked(snapshot)
  if (reason) {
    return { state: 'blocked', label: 'Hold to talk', hint: reason }
  }
  return { state: 'resting', label: 'Hold to talk', hint: 'Press and hold' }
}
