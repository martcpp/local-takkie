import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import type { Snapshot } from './engine'
import { snapshot } from './fixtures'
import PttButton from './PttButton.svelte'
import { NO_MIC, OFFLINE } from './state'

const store = vi.hoisted(() => ({
  setTransmitting: vi.fn(async (_on: boolean) => {}),
  talking: { code: 'Space' },
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  store.setTransmitting.mockClear()
  store.talking.code = 'Space'
})

afterEach(() => {
  if (shown) {
    unmount(shown)
  }
  document.body.innerHTML = ''
})

function render(state: Snapshot) {
  const target = document.body.appendChild(document.createElement('div'))
  shown = mount(PttButton, { target, props: { snapshot: state } })
  flushSync()
  const button = target.querySelector<HTMLButtonElement>('.ptt')!
  const read = () => ({
    label: button.querySelector('.label')?.textContent?.trim(),
    hint: button.querySelector('.hint')?.textContent?.trim(),
    pressed: button.getAttribute('aria-pressed'),
    disabled: button.disabled,
    note: target.querySelector('.note')?.textContent?.trim() ?? null,
  })
  return { button, read }
}

const key = (code: string, type: 'keydown' | 'keyup') => {
  window.dispatchEvent(new KeyboardEvent(type, { code, bubbles: true }))
  flushSync()
}

suite('the talk key', () => {
  test('rests with the keyboard hint and the half-duplex note', () => {
    expect(render(snapshot()).read()).toEqual({
      label: 'Hold to talk',
      hint: 'Press and hold here, or hold Space',
      pressed: 'false',
      disabled: false,
      note: 'Half-duplex is on: your speaker is muted while you talk, like a real walkie-talkie.',
    })
  })

  test('has no note while half-duplex is off', () => {
    expect(render({ ...snapshot(), halfDuplex: false }).read().note).toBeNull()
  })

  test('transmits while held with the pointer', () => {
    const { button, read } = render(snapshot())
    button.dispatchEvent(new PointerEvent('pointerdown', { button: 0, pointerId: 1, bubbles: true }))
    flushSync()
    expect(store.setTransmitting).toHaveBeenLastCalledWith(true)
    expect(button.classList.contains('held')).toBe(true)
    expect(read()).toMatchObject({
      label: 'Transmitting',
      hint: 'Speaker muted while you talk',
      pressed: 'true',
    })
    button.dispatchEvent(new PointerEvent('pointerup', { pointerId: 1, bubbles: true }))
    flushSync()
    expect(store.setTransmitting).toHaveBeenLastCalledWith(false)
    expect(read().label).toBe('Hold to talk')
  })

  test('transmits while Space is held', () => {
    const { read } = render(snapshot())
    key('Space', 'keydown')
    expect(store.setTransmitting).toHaveBeenLastCalledWith(true)
    expect(read().label).toBe('Transmitting')
    key('Space', 'keyup')
    expect(store.setTransmitting).toHaveBeenLastCalledWith(false)
  })

  test('follows the key picked in Settings', () => {
    store.talking.code = 'F8'
    const { read } = render(snapshot())
    expect(read().hint).toBe('Press and hold here, or hold F8')
    key('Space', 'keydown')
    expect(store.setTransmitting).not.toHaveBeenCalled()
    key('F8', 'keydown')
    expect(store.setTransmitting).toHaveBeenLastCalledWith(true)
    key('F8', 'keyup')
    expect(store.setTransmitting).toHaveBeenLastCalledWith(false)
  })

  test('is on air while the headset button keeps us talking', () => {
    const { button, read } = render({ ...snapshot(), transmitting: true, latched: true })
    expect(button.classList.contains('latched')).toBe(true)
    expect(read()).toMatchObject({
      label: 'On air',
      hint: 'Click the headset button to stop',
      pressed: 'true',
      disabled: false,
    })
  })

  test('is blocked with the reason, and Space does nothing', () => {
    const { button, read } = render({ ...snapshot(), inputDevice: null })
    expect(button.classList.contains('blocked')).toBe(true)
    expect(read()).toMatchObject({ label: 'Hold to talk', hint: NO_MIC, disabled: true })
    key('Space', 'keydown')
    expect(store.setTransmitting).not.toHaveBeenCalled()
    expect(read().label).toBe('Hold to talk')
  })

  test('is blocked without a network', () => {
    expect(render({ ...snapshot(), network: false }).read()).toMatchObject({
      hint: OFFLINE,
      disabled: true,
    })
  })
})
