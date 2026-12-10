import { describe as suite, expect, test } from 'vitest'

import { peer, snapshot } from './fixtures'
import { blocked, buzz, spaceTalks, talkKey } from './ptt'
import { NO_MIC, OFFLINE } from './state'

const element = (tagName: string, inDialog = false, isContentEditable = false) => ({
  tagName,
  isContentEditable,
  closest: (selector: string) => (inDialog && selector === 'dialog[open]' ? {} : null),
})

test('space talks on the page and on buttons', () => {
  expect(spaceTalks('Space', null)).toBe(true)
  expect(spaceTalks('Space', element('BODY'))).toBe(true)
  expect(spaceTalks('Space', element('BUTTON'))).toBe(true)
  expect(spaceTalks('Space', element('SUMMARY'))).toBe(true)
  expect(spaceTalks('Space', {})).toBe(true)
})

test('other keys never talk', () => {
  expect(spaceTalks('Enter', element('BODY'))).toBe(false)
  expect(spaceTalks('KeyM', null)).toBe(false)
})

test('space types while typing', () => {
  expect(spaceTalks('Space', element('INPUT'))).toBe(false)
  expect(spaceTalks('Space', element('TEXTAREA'))).toBe(false)
  expect(spaceTalks('Space', element('SELECT'))).toBe(false)
  expect(spaceTalks('Space', element('DIV', false, true))).toBe(false)
})

test('space does nothing to the radio while a dialog is open', () => {
  expect(spaceTalks('Space', element('BUTTON', true))).toBe(false)
  expect(spaceTalks('Space', element('INPUT', true))).toBe(false)
})

test('starting buzzes longer than stopping, so they feel different', () => {
  expect(buzz(true)).toBeGreaterThan(buzz(false))
  expect(buzz(false)).toBeGreaterThan(0)
})

test('talking is blocked without a microphone or a network', () => {
  expect(blocked({ network: true, inputDevice: null })).toBe(NO_MIC)
  expect(blocked({ network: false, inputDevice: 'Headset' })).toBe(OFFLINE)
  expect(blocked({ network: false, inputDevice: null })).toBe(OFFLINE)
  expect(blocked({ network: true, inputDevice: 'Headset' })).toBeNull()
})

suite('the talk key', () => {
  test('rests until pressed', () => {
    expect(talkKey(snapshot(), false)).toEqual({
      state: 'resting',
      label: 'Hold to talk',
      hint: 'Press and hold',
    })
  })

  test('says the speaker is muted while held, only in half-duplex', () => {
    expect(talkKey(snapshot(), true)).toMatchObject({
      state: 'held',
      label: 'Transmitting',
      hint: 'Speaker muted while you talk',
    })
    expect(talkKey({ ...snapshot(), halfDuplex: false }, true).hint).toBe('Release to stop')
  })

  test('stays held until the engine stops, so a release shows no flicker', () => {
    expect(talkKey({ ...snapshot(), transmitting: true }, false).state).toBe('held')
  })

  test('is on air while the headset button keeps us talking', () => {
    const latched = { ...snapshot(), transmitting: true, latched: true }
    expect(talkKey(latched, false)).toEqual({
      state: 'latched',
      label: 'On air',
      hint: 'Click the headset button to stop',
    })
    expect(talkKey(latched, true).state).toBe('held')
  })

  test('gives the reason when blocked', () => {
    expect(talkKey({ ...snapshot(), inputDevice: null }, false)).toEqual({
      state: 'blocked',
      label: 'Hold to talk',
      hint: NO_MIC,
    })
    expect(talkKey({ ...snapshot(), network: false }, false).hint).toBe(OFFLINE)
  })

  test('a busy channel does not block it', () => {
    const busy = snapshot([peer('a1', 'mira', 2, { talking: true })])
    expect(talkKey(busy, false).state).toBe('resting')
  })
})
