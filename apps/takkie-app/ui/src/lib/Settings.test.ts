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
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  vi.clearAllMocks()
  store.onPhone = false
  store.chosen = { input: null, output: null }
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
  })
})
