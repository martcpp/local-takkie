import { flushSync, mount, tick, unmount } from 'svelte'
import { afterEach, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import type { Snapshot } from './engine'
import { peer, snapshot } from './fixtures'
import OtherChannels from './OtherChannels.svelte'
import type { Call } from './state'

const store = vi.hoisted(() => ({
  addPeer: vi.fn(async (_address: string): Promise<string | null> => null),
  dismissCall: vi.fn((_addr: string) => {}),
  switchChannel: vi.fn(async (_channel: number) => {}),
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  store.addPeer.mockReset()
  store.addPeer.mockImplementation(async () => null)
  store.dismissCall.mockClear()
  store.switchChannel.mockClear()
})

afterEach(() => {
  if (shown) {
    unmount(shown)
  }
  document.body.innerHTML = ''
})

function render(state: Snapshot, calls: Call[] = []) {
  const target = document.body.appendChild(document.createElement('div'))
  shown = mount(OtherChannels, { target, props: { snapshot: state, calls } })
  flushSync()
  const text = (element: Element | null) => element?.textContent?.replace(/\s+/g, ' ').trim()
  return {
    target,
    rows: () => [...target.querySelectorAll('li')].map((row) => text(row)),
    keys: () => [...target.querySelectorAll<HTMLButtonElement>('li .key')],
    hint: () => text(target.querySelector('.hint')),
    field: () => target.querySelector<HTMLInputElement>('#peer-address'),
    problem: () => text(target.querySelector('.problem')),
    calls: () => [...target.querySelectorAll('.call')].map((call) => text(call)),
  }
}

async function type(view: ReturnType<typeof render>, address: string) {
  view.target.querySelector<HTMLButtonElement>('.link')!.click()
  await tick()
  const field = view.field()!
  field.value = address
  field.dispatchEvent(new Event('input', { bubbles: true }))
  view.target.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  await vi.waitFor(() => expect(store.addPeer).toHaveBeenCalled())
  await tick()
}

suite('other channels', () => {
  test('lists people elsewhere, and a key goes to their channel', () => {
    const view = render(
      snapshot([peer('a1', 'mira', 2), peer('d4', 'kitchen-mac', 1), peer('e5', 'field-phone', 7)]),
    )
    expect(view.rows()).toEqual(['field-phone CH 07', 'kitchen-mac CH 01'])
    expect(view.keys()[1].getAttribute('aria-label')).toBe('Go to channel 1')
    view.keys()[1].click()
    expect(store.switchChannel).toHaveBeenCalledWith(1)
  })

  test('has no list while everyone is here', () => {
    const view = render(snapshot([peer('a1', 'mira', 2)]))
    expect(view.target.querySelector('#others-title')).toBeNull()
    expect(view.hint()).toBe('Someone missing? Guest Wi-Fi often blocks discovery. Add them by address.')
  })
})

suite('add by address', () => {
  test('the link opens a field with focus', async () => {
    const view = render(snapshot())
    view.target.querySelector<HTMLButtonElement>('.link')!.click()
    await vi.waitFor(() => expect(document.activeElement).toBe(view.field()))
    expect(view.hint()).toBeUndefined()
  })

  test('an address that works closes the field', async () => {
    const view = render(snapshot())
    await type(view, '192.168.1.30:50211')
    expect(store.addPeer).toHaveBeenCalledWith('192.168.1.30:50211')
    expect(view.field()).toBeNull()
  })

  test('one that does not stays open with the reason', async () => {
    store.addPeer.mockImplementation(async () => 'Add the port after a colon, like 192.168.1.24:50211.')
    const view = render(snapshot())
    await type(view, '192.168.1.30')
    expect(view.problem()).toBe('Add the port after a colon, like 192.168.1.24:50211.')
    expect(view.field()?.getAttribute('aria-invalid')).toBe('true')
    expect(view.field()?.getAttribute('aria-describedby')).toBe('peer-address-problem')
  })

  test('Escape closes the field', async () => {
    const view = render(snapshot())
    view.target.querySelector<HTMLButtonElement>('.link')!.click()
    await tick()
    view.field()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    flushSync()
    expect(view.field()).toBeNull()
  })

  test('says it is calling, then that nobody answered', () => {
    const view = render(snapshot(), [
      { addr: '192.168.1.30:50211', at: 0, late: false },
      { addr: '10.0.0.2:40000', at: 0, late: true },
    ])
    expect(view.calls()).toEqual([
      'Calling 192.168.1.30:50211…',
      'Nobody answered at 10.0.0.2:40000 yet. Check the address, and that Takkie is open there. It keeps calling. ×',
    ])
    view.target.querySelector<HTMLButtonElement>('.call .close')!.click()
    expect(store.dismissCall).toHaveBeenCalledWith('10.0.0.2:40000')
  })
})
