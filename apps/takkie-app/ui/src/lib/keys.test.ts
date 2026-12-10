import { expect, test } from 'vitest'

import { channelKey, forRadio, stepChannel } from './keys'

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
