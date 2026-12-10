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
