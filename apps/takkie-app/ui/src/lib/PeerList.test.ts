import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import type { Snapshot } from './engine'
import { peer, snapshot } from './fixtures'
import PeerList from './PeerList.svelte'
import { NO_NETWORK } from './state'

const store = vi.hoisted(() => ({
  setPeerMuted: vi.fn(async (_peer: string, _muted: boolean) => {}),
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  store.setPeerMuted.mockClear()
})

afterEach(() => {
  if (shown) {
    unmount(shown)
  }
  document.body.innerHTML = ''
})

function render(state: Snapshot) {
  const target = document.body.appendChild(document.createElement('div'))
  shown = mount(PeerList, { target, props: { snapshot: state } })
  flushSync()
  const text = (element: Element | null) => element?.textContent?.replace(/\s+/g, ' ').trim()
  const rows = [...target.querySelectorAll('.here li')]
  return {
    target,
    title: text(target.querySelector('#peers-title')),
    empty: text(target.querySelector('.empty:not(.offline)')),
    offline: text(target.querySelector('.offline')),
    rows: rows.map((row) => ({
      state: row.className.split(' ').find((name) => !name.startsWith('svelte-')),
      name: text(row.querySelector('.name')),
      line: text(row.querySelector('.wide') ?? row.querySelector('.line')),
      short: text(row.querySelector('.narrow')),
    })),
    mute: (index: number) => rows[index].querySelector<HTMLButtonElement>('.mute')!,
    others: [...target.querySelectorAll('.others li')].map((row) => text(row)),
  }
}

suite('people on this channel', () => {
  test('a row per person here, with what each is doing', () => {
    const view = render({
      ...snapshot([
        peer('a1', 'mira-laptop', 2, { talking: true }),
        peer('b2', 'pixel-7a', 2),
        peer('c3', 'dock-tablet', 2, { mismatch: true }),
        peer('d4', 'den-pc', 2, { nearby: true }),
        peer('e5', 'attic', 2, { muted: true }),
      ]),
      muteNearby: true,
    })
    expect(view.title).toBe('On channel 02 5 people')
    expect(view.rows).toEqual([
      { state: 'muted', name: 'attic', line: 'Muted', short: undefined },
      { state: 'nearby', name: 'den-pc', line: 'In the room', short: undefined },
      {
        state: 'mismatch',
        name: 'dock-tablet',
        line: 'Different passphrase. You can’t hear each other.',
        short: 'Wrong passphrase',
      },
      { state: 'talking', name: 'mira-laptop', line: 'Talking', short: undefined },
      { state: 'idle', name: 'pixel-7a', line: 'Idle', short: undefined },
    ])
  })

  test('a nameless peer shows its id', () => {
    expect(render(snapshot([peer('ab12', '')])).rows[0].name).toBe('ab12')
  })

  test('muting keeps its place on every row', () => {
    const view = render(snapshot([peer('a1', 'mira'), peer('b2', 'pixel', 2, { muted: true })]))
    expect(view.mute(0).getAttribute('aria-label')).toBe('Mute mira')
    expect(view.mute(0).getAttribute('aria-pressed')).toBe('false')
    expect(view.mute(1).getAttribute('aria-pressed')).toBe('true')
    view.mute(0).click()
    view.mute(1).click()
    expect(store.setPeerMuted.mock.calls).toEqual([
      ['a1', true],
      ['b2', false],
    ])
  })

  test('an empty network says so', () => {
    const view = render(snapshot())
    expect(view.title).toBe('On channel 02 0 people')
    expect(view.empty).toBe('Nobody else yet. Others on this network appear here by themselves.')
    expect(view.others).toEqual([])
  })

  test('an empty channel says so and lists the others', () => {
    const view = render(snapshot([peer('d4', 'kitchen-mac', 1), peer('e5', 'field-phone', 7)]))
    expect(view.rows).toEqual([])
    expect(view.empty).toBe('Nobody else is on channel 2 yet.')
    expect(view.others).toEqual(['field-phone CH 07', 'kitchen-mac CH 01'])
  })

  test('without a network it says why nobody is here', () => {
    const view = render({ ...snapshot(), network: false })
    expect(view.offline).toBe(NO_NETWORK)
    expect(view.empty).toBeUndefined()
  })
})
