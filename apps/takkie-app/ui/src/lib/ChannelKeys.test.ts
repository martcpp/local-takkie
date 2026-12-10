import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import ChannelKeys from './ChannelKeys.svelte'
import type { Snapshot } from './engine'
import { peer, snapshot } from './fixtures'

const store = vi.hoisted(() => ({
  switchChannel: vi.fn(async (_channel: number) => {}),
  hasPassphrase: vi.fn((_channel: number) => false),
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  store.switchChannel.mockClear()
  store.hasPassphrase.mockImplementation(() => false)
})

afterEach(() => {
  if (shown) {
    unmount(shown)
  }
  document.body.innerHTML = ''
})

function render(state: Snapshot) {
  const target = document.body.appendChild(document.createElement('div'))
  shown = mount(ChannelKeys, { target, props: { snapshot: state } })
  flushSync()
  const keys = [...target.querySelectorAll<HTMLButtonElement>('.key')]
  return {
    keys,
    key: (channel: number) => keys[channel - 1],
    dashes: (channel: number) => keys[channel - 1].querySelectorAll('.dash').length,
  }
}

const busy = (channel: number, count: number) =>
  Array.from({ length: count }, (_, index) => peer(`${channel}${index}`, `p${index}`, channel))

suite('channel keys', () => {
  test('ten keys, 01 to 10, with the current one selected', () => {
    const view = render({ ...snapshot(), channel: 4 })
    expect(view.keys.map((key) => key.querySelector('.number')?.textContent)).toEqual([
      '01', '02', '03', '04', '05', '06', '07', '08', '09', '10',
    ])
    expect(view.key(4).getAttribute('aria-checked')).toBe('true')
    expect(view.key(4).classList.contains('selected')).toBe(true)
    expect(view.keys.filter((key) => key.tabIndex === 0)).toEqual([view.key(4)])
  })

  test('a dash per person, and the count from five on', () => {
    const view = render(snapshot([...busy(1, 1), ...busy(7, 2), ...busy(9, 6)]))
    expect(view.dashes(1)).toBe(1)
    expect(view.dashes(7)).toBe(2)
    expect(view.dashes(3)).toBe(0)
    expect(view.dashes(9)).toBe(0)
    expect(view.key(9).querySelector('.marks')?.textContent?.trim()).toBe('6')
    expect(view.key(7).getAttribute('aria-label')).toBe('Channel 7, 2 people')
  })

  test('a lock on the current private channel and on others with a passphrase', () => {
    store.hasPassphrase.mockImplementation((channel) => channel === 6)
    const view = render({ ...snapshot(), channel: 4, private: true })
    expect(view.key(4).querySelector('.lock')).not.toBeNull()
    expect(view.key(6).querySelector('.lock')).not.toBeNull()
    expect(view.key(5).querySelector('.lock')).toBeNull()
    expect(view.key(6).getAttribute('aria-label')).toBe('Channel 6, nobody, passphrase set')
  })

  test('a click, a digit or an arrow switches channel', () => {
    const view = render({ ...snapshot(), channel: 4 })
    view.key(2).click()
    expect(store.switchChannel).toHaveBeenLastCalledWith(2)

    window.dispatchEvent(new KeyboardEvent('keydown', { key: '0' }))
    expect(store.switchChannel).toHaveBeenLastCalledWith(10)
    window.dispatchEvent(new KeyboardEvent('keydown', { key: '7', ctrlKey: true }))
    expect(store.switchChannel).toHaveBeenLastCalledWith(10)

    view.key(4).dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))
    expect(store.switchChannel).toHaveBeenLastCalledWith(5)
    expect(document.activeElement).toBe(view.key(5))
  })

  test('digits typed into a field stay there', () => {
    render(snapshot())
    const field = document.body.appendChild(document.createElement('input'))
    field.dispatchEvent(new KeyboardEvent('keydown', { key: '3', bubbles: true }))
    expect(store.switchChannel).not.toHaveBeenCalled()
  })
})
