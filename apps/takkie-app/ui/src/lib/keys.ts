// Which keys work the radio. Kept apart from the screens so it can be tested
// without a browser.

export type KeyTarget = {
  tagName?: string
  isContentEditable?: boolean
  closest?: (selector: string) => unknown
}

const TYPING = new Set(['INPUT', 'TEXTAREA', 'SELECT'])

/** A key pressed here is for the radio, not for typing or an open dialog. */
export function forRadio(target: KeyTarget | null): boolean {
  if (!target) {
    return true
  }
  const typing = TYPING.has(target.tagName ?? '') || target.isContentEditable === true
  const inDialog = Boolean(target.closest?.('dialog[open]'))
  return !typing && !inDialog
}

/** The channel a digit key picks: 1 to 9, and 0 for 10. */
export function channelKey(key: string): number | null {
  if (!/^[0-9]$/.test(key)) {
    return null
  }
  return key === '0' ? 10 : Number(key)
}

/** Where an arrow, Home or End key moves from `channel`; round from 10 to 1. */
export function stepChannel(channel: number, key: string): number | null {
  switch (key) {
    case 'ArrowRight':
    case 'ArrowDown':
      return (channel % 10) + 1
    case 'ArrowLeft':
    case 'ArrowUp':
      return ((channel + 8) % 10) + 1
    case 'Home':
      return 1
    case 'End':
      return 10
    default:
      return null
  }
}

/** The talk key until another is picked. */
export const DEFAULT_TALK_KEY = 'Space'

const MODIFIER = /^(Shift|Control|Alt|Meta|OS)(Left|Right)$|^(CapsLock|NumLock|Fn|FnLock)$/
// Keys nobody types with. F12 is kept for debuggers on Windows.
const UNTYPED = /^(F([1-9]|1[013-9]|2[0-4])|Insert|Pause|ScrollLock)$/

/** Which keys can work in the background, and why only those. */
export const BACKGROUND_KEYS =
  'In the background the key is taken from every other app, so pick one you don’t type with: F1 to F24 (but not F12), Insert, Pause or Scroll Lock.'

/** A key code as people say it: KeyA is A, ScrollLock is Scroll Lock. */
export function keyName(code: string): string {
  return code.replace(/^(Key|Digit)/, '').replace(/([a-z])([A-Z0-9])/g, '$1 $2')
}

/** Whether `code` can be taken from every app without losing a key people type with. */
export const worksInBackground = (code: string) => UNTYPED.test(code)

/** Why `code` can't be the talk key, or `null` if it can. */
export function talkKeyProblem(code: string, background: boolean): string | null {
  const name = keyName(code)
  if (!code || code === 'Unidentified') {
    return 'That key can’t be told apart from others. Try another one.'
  }
  if (MODIFIER.test(code)) {
    return `${name} changes other keys, so it can’t be the talk key.`
  }
  if (code === 'Escape' || code === 'Tab' || code.endsWith('Enter')) {
    return `${name} is needed to move around the app.`
  }
  if (/^Digit[0-9]$/.test(code)) {
    return 'The number keys switch channels.'
  }
  if (/^Arrow/.test(code) || code === 'Home' || code === 'End') {
    return `${name} moves between channels.`
  }
  if (code === 'ContextMenu' || code === 'PrintScreen') {
    return `${name} belongs to the system.`
  }
  if (background && !worksInBackground(code)) {
    return BACKGROUND_KEYS
  }
  return null
}
