import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import type { Devices, Snapshot } from './engine'
import { snapshot } from './fixtures'
import Settings from './Settings.svelte'

const store = vi.hoisted(() => ({
  onPhone: false,
  chosen: { input: null as string | null, output: null as string | null },
  headset: { talks: true },
  screen: { keptOn: false },
  closeSettings: vi.fn(),
  defaultName: vi.fn(async () => 'DESKTOP-1'),
  listDevices: vi.fn(async (): Promise<Devices | string> => ({
    inputs: [
      { name: 'Built-in Microphone', isDefault: true },
      { name: 'USB Headset Microphone', isDefault: false },
    ],
    outputs: [{ name: 'Built-in Speakers', isDefault: true }],
  })),
  playTestSound: vi.fn(async () => {}),
  setDevice: vi.fn(async (_direction: string, _name: string | null) => {}),
  setDisplayName: vi.fn(async (_name: string) => {}),
  setHalfDuplex: vi.fn(async (_on: boolean) => {}),
  setAutoLevel: vi.fn(),
  setBeeps: vi.fn(),
  setClarity: vi.fn(),
  setHeadsetButton: vi.fn(),
  setKeepScreenOn: vi.fn(),
  setMuteNearby: vi.fn(),
  setNoiseSuppression: vi.fn(),
  talking: {
    code: 'Space',
    inBackground: false,
    limit: null as string | null,
    problem: null as string | null,
  },
  setTalkKey: vi.fn(async (_code: string): Promise<string | null> => null),
  setTalkInBackground: vi.fn(async (_on: boolean) => {}),
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  vi.clearAllMocks()
  store.onPhone = false
  store.chosen = { input: null, output: null }
  store.talking = { code: 'Space', inBackground: false, limit: null, problem: null }
})

afterEach(() => {
  if (shown) {
    unmount(shown)
    shown = undefined
  }
  document.body.innerHTML = ''
})

async function render(state: Snapshot | null) {
  const target = document.body.appendChild(document.createElement('div'))
  shown = mount(Settings, { target, props: { snapshot: state, log: [] } })
  await new Promise((done) => setTimeout(done, 0))
  flushSync()
  return {
    target,
    name: target.querySelector<HTMLInputElement>('#display-name')!,
    mic: target.querySelector<HTMLSelectElement>('#input-device'),
    speaker: target.querySelector<HTMLSelectElement>('#output-device'),
    options: (select: HTMLSelectElement | null) =>
      [...(select?.options ?? [])].map((option) => option.textContent?.trim()),
    button: (text: string) =>
      [...target.querySelectorAll('button')].find((one) => one.textContent?.trim() === text),
  }
}

function choose(select: HTMLSelectElement, value: string) {
  select.value = value
  select.dispatchEvent(new Event('change', { bubbles: true }))
}

suite('settings', () => {
  test('show the name in use and rename on change', async () => {
    const view = await render(snapshot())
    expect(view.name.value).toBe('studio-pc')
    expect(view.name.placeholder).toBe('DESKTOP-1')
    view.name.value = 'kitchen'
    view.name.dispatchEvent(new Event('change', { bubbles: true }))
    expect(store.setDisplayName).toHaveBeenCalledWith('kitchen')
  })

  test('pick a microphone, or go back to the system default', async () => {
    const view = await render(snapshot())
    expect(view.options(view.mic)).toEqual([
      'System default (Built-in Microphone)',
      'Built-in Microphone',
      'USB Headset Microphone',
    ])
    expect(view.mic!.value).toBe('')
    choose(view.mic!, 'USB Headset Microphone')
    expect(store.setDevice).toHaveBeenCalledWith('input', 'USB Headset Microphone')
    choose(view.mic!, '')
    expect(store.setDevice).toHaveBeenLastCalledWith('input', null)
    expect(view.options(view.speaker)).toEqual([
      'System default (Built-in Speakers)',
      'Built-in Speakers',
    ])
  })

  test('keep showing a chosen device that is unplugged', async () => {
    store.chosen = { input: null, output: 'USB Headset' }
    const view = await render(snapshot())
    expect(view.speaker!.value).toBe('USB Headset')
    expect(view.options(view.speaker)).toContain('USB Headset (not connected)')
  })

  test('say why the devices are missing when they cannot be listed', async () => {
    store.listDevices.mockResolvedValueOnce('no audio host')
    const view = await render(snapshot())
    expect(view.target.textContent).toContain('can’t be listed: no audio host')
    expect(view.mic!.disabled).toBe(true)
  })

  test('play the test sound and switch half-duplex', async () => {
    const view = await render({ ...snapshot(), halfDuplex: true })
    view.button('Play test sound')!.click()
    expect(store.playTestSound).toHaveBeenCalled()
    const box = view.target.querySelector<HTMLInputElement>('input[type="checkbox"]')!
    expect(box.checked).toBe(true)
    box.click()
    expect(store.setHalfDuplex).toHaveBeenCalledWith(false)
  })

  test('warn about the microphone under its level', async () => {
    const view = await render({ ...snapshot(), micAdvice: 'clipping' })
    expect(view.target.querySelector('.input .hint')?.textContent).toContain('too loud')
  })

  test('go back to the radio', async () => {
    const view = await render(snapshot())
    view.target.querySelector<HTMLButtonElement>('.back')!.click()
    expect(store.closeSettings).toHaveBeenCalled()
  })

  test('offer only the name while the radio is off', async () => {
    const view = await render(null)
    expect(view.name.value).toBe('')
    expect(view.mic).toBeNull()
    expect(view.button('Play test sound')).toBeUndefined()
    expect(view.target.textContent).toContain('Turn the radio on')
  })

  test('leave the devices to the phone', async () => {
    store.onPhone = true
    const view = await render({ ...snapshot(), route: 'bluetooth' })
    expect(store.listDevices).not.toHaveBeenCalled()
    expect(view.mic).toBeNull()
    expect(view.target.textContent).toContain('(now: Bluetooth)')
    expect(view.button('Play test sound')).toBeDefined()
    expect(view.target.querySelector('#ptt-title')).toBeNull()
  })
})

suite('the talk key in settings', () => {
  const press = async (code: string, extra: KeyboardEventInit = {}) => {
    window.dispatchEvent(new KeyboardEvent('keydown', { code, bubbles: true, cancelable: true, ...extra }))
    await new Promise((done) => setTimeout(done, 0))
    flushSync()
  }

  const panel = async (state: Snapshot | null = snapshot()) => {
    const view = await render(state)
    const change = view.target.querySelector<HTMLButtonElement>('.change')!
    return {
      ...view,
      change,
      key: () => view.target.querySelector('kbd')?.textContent?.trim(),
      alert: () => view.target.querySelector('.talk-key ~ [role="alert"]')?.textContent?.trim(),
      box: () =>
        [...view.target.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].at(-1)!,
    }
  }

  test('shows the key, and takes the next one pressed', async () => {
    const view = await panel()
    expect(view.key()).toBe('Space')
    await press('F8')
    expect(store.setTalkKey).not.toHaveBeenCalled()
    view.change.click()
    flushSync()
    expect(view.change.textContent?.trim()).toBe('Press a key…')
    await press('F8')
    expect(store.setTalkKey).toHaveBeenCalledWith('F8')
    expect(view.change.textContent?.trim()).toBe('Change key')
  })

  test('says why a key was refused', async () => {
    store.setTalkKey.mockResolvedValueOnce('The number keys switch channels.')
    const view = await panel()
    view.change.click()
    await press('Digit4')
    expect(view.alert()).toBe('The number keys switch channels.')
  })

  test('wants one key on its own, and Escape keeps the old one', async () => {
    const view = await panel()
    view.change.click()
    await press('KeyK', { ctrlKey: true })
    expect(store.setTalkKey).not.toHaveBeenCalled()
    expect(view.alert()).toContain('one key on its own')
    await press('Escape')
    expect(store.setTalkKey).not.toHaveBeenCalled()
    expect(view.change.textContent?.trim()).toBe('Change key')
  })

  test('is offered while the radio is off', async () => {
    const view = await panel(null)
    expect(view.key()).toBe('Space')
  })

  test('can work in the background', async () => {
    const view = await panel()
    view.box().click()
    expect(store.setTalkInBackground).toHaveBeenCalledWith(true)
  })

  test('says where the background is out of reach, or what went wrong', async () => {
    store.talking = { code: 'F8', inBackground: true, limit: 'Wayland says no.', problem: null }
    const limited = await panel()
    expect(limited.box().disabled).toBe(true)
    expect(limited.box().checked).toBe(false)
    expect(limited.target.textContent).toContain('Wayland says no.')
    unmount(shown!)
    shown = undefined
    document.body.innerHTML = ''

    store.talking = { code: 'F8', inBackground: true, limit: null, problem: 'F8 is taken.' }
    const taken = await panel()
    expect(taken.box().checked).toBe(true)
    expect(taken.target.textContent).toContain('F8 is taken.')
  })
})
