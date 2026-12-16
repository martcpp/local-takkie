import { expect, test } from 'vitest'

import {
  BACKGROUND_KEYS,
  channelKey,
  forRadio,
  keyName,
  stepChannel,
  talkKeyProblem,
  worksInBackground,
} from './keys'

const element = (tagName: string, inDialog = false) => ({
  tagName,
  closest: (selector: string) => (inDialog && selector === 'dialog[open]' ? {} : null),
})

test('keys are for the radio on the page, not while typing or in a dialog', () => {
  expect(forRadio(null)).toBe(true)
  expect(forRadio(element('BUTTON'))).toBe(true)
  expect(forRadio(element('INPUT'))).toBe(false)
  expect(forRadio({ tagName: 'DIV', isContentEditable: true })).toBe(false)
  expect(forRadio(element('BUTTON', true))).toBe(false)
})

test('digits pick channels 1 to 9, and 0 is 10', () => {
  expect(channelKey('1')).toBe(1)
  expect(channelKey('9')).toBe(9)
  expect(channelKey('0')).toBe(10)
  expect(channelKey('a')).toBeNull()
  expect(channelKey('10')).toBeNull()
  expect(channelKey('F1')).toBeNull()
})

test('arrows step through the channels and go round', () => {
  expect(stepChannel(4, 'ArrowRight')).toBe(5)
  expect(stepChannel(4, 'ArrowDown')).toBe(5)
  expect(stepChannel(4, 'ArrowLeft')).toBe(3)
  expect(stepChannel(4, 'ArrowUp')).toBe(3)
  expect(stepChannel(10, 'ArrowRight')).toBe(1)
  expect(stepChannel(1, 'ArrowLeft')).toBe(10)
  expect(stepChannel(6, 'Home')).toBe(1)
  expect(stepChannel(6, 'End')).toBe(10)
  expect(stepChannel(6, 'Enter')).toBeNull()
})

test('a key is named the way people say it', () => {
  expect(keyName('Space')).toBe('Space')
  expect(keyName('KeyT')).toBe('T')
  expect(keyName('F8')).toBe('F8')
  expect(keyName('ScrollLock')).toBe('Scroll Lock')
  expect(keyName('Numpad5')).toBe('Numpad 5')
  expect(keyName('ShiftLeft')).toBe('Shift Left')
})

test('most keys can be the talk key in the window', () => {
  for (const code of ['Space', 'KeyT', 'F8', 'F12', 'Backquote', 'Numpad0', 'PageDown']) {
    expect(talkKeyProblem(code, false), code).toBeNull()
  }
})

test('keys the app or the system needs are refused, with the reason', () => {
  expect(talkKeyProblem('ControlLeft', false)).toBe(
    'Control Left changes other keys, so it can’t be the talk key.',
  )
  expect(talkKeyProblem('CapsLock', false)).toContain('changes other keys')
  expect(talkKeyProblem('Escape', false)).toContain('move around the app')
  expect(talkKeyProblem('Tab', false)).toContain('move around the app')
  expect(talkKeyProblem('NumpadEnter', false)).toContain('move around the app')
  expect(talkKeyProblem('Digit4', false)).toBe('The number keys switch channels.')
  expect(talkKeyProblem('ArrowUp', false)).toContain('moves between channels')
  expect(talkKeyProblem('Home', false)).toContain('moves between channels')
  expect(talkKeyProblem('PrintScreen', false)).toContain('belongs to the system')
  expect(talkKeyProblem('', false)).toContain('can’t be told apart')
  expect(talkKeyProblem('Unidentified', false)).toContain('can’t be told apart')
})

test('in the background only keys nobody types with will do', () => {
  for (const code of ['F1', 'F8', 'F11', 'F13', 'F19', 'F24', 'Insert', 'Pause', 'ScrollLock']) {
    expect(worksInBackground(code), code).toBe(true)
    expect(talkKeyProblem(code, true), code).toBeNull()
  }
  for (const code of ['Space', 'KeyT', 'F12', 'F25', 'F0', 'Backspace', 'Numpad1']) {
    expect(worksInBackground(code), code).toBe(false)
    expect(talkKeyProblem(code, true), code).toBe(BACKGROUND_KEYS)
  }
  expect(talkKeyProblem('Escape', true)).toContain('move around the app')
})
