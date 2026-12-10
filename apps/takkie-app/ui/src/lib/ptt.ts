// When the SPACE key means "talk". Kept apart from the button so it can be
// tested without a browser.

import { forRadio, type KeyTarget } from './keys'
import { NO_MIC } from './state'

/**
 * SPACE talks anywhere in the window, except while typing or with a dialog
 * open. That includes when a button has focus: Enter still presses it.
 */
export function spaceTalks(code: string, target: KeyTarget | null): boolean {
  return code === 'Space' && forRadio(target)
}

/** How long the phone buzzes when talking starts and stops, in ms. */
export function buzz(talking: boolean): number {
  return talking ? 30 : 15
}

/** Why talking isn't possible right now, or `null` when it is. */
export function blocked(inputDevice: string | null): string | null {
  return inputDevice === null ? NO_MIC : null
}
