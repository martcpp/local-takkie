import { flushSync, mount, unmount } from 'svelte'
import { afterEach, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import type { Snapshot } from './engine'
import { snapshot } from './fixtures'
import Footer from './Footer.svelte'

const store = vi.hoisted(() => ({
  setMuted: vi.fn(async (_muted: boolean) => {}),
  setVolume: vi.fn(async (_volume: number) => {}),
}))

vi.mock('./store.svelte', () => store)

let shown: ReturnType<typeof mount> | undefined

beforeEach(() => {
  store.setMuted.mockClear()
  store.setVolume.mockClear()
})

afterEach(() => {
  if (shown) {
    unmount(shown)
  }
  document.body.innerHTML = ''
})

function render(state: Snapshot) {
  const target = document.body.appendChild(document.createElement('div'))
  shown = mount(Footer, { target, props: { snapshot: state } })
  flushSync()
  const text = (selector: string) => target.querySelector(selector)?.textContent?.trim()
  return {
    target,
    mic: text('.mic dd'),
    speaker: text('.speaker dd'),
    volume: target.querySelector<HTMLInputElement>('input[type="range"]')!,
    percent: text('output'),
    mute: target.querySelector<HTMLButtonElement>('.mute')!,
  }
}

suite('the footer', () => {
  test('names the microphone and speaker in use', () => {
    const view = render({
      ...snapshot(),
      inputDevice: 'Headset Mic (48000 Hz, 1 ch, f32)',
      outputDevice: 'Speakers (Realtek) (44100 Hz, 2 ch, i16)',
    })
    expect(view.mic).toBe('Headset Mic')
    expect(view.speaker).toBe('Speakers (Realtek)')
  })

  test('says when a side is not running', () => {
    const view = render({ ...snapshot(), inputDevice: null, outputDevice: null })
    expect(view.mic).toBe('Not running')
    expect(view.target.querySelector('.mic dd')?.classList.contains('off')).toBe(true)
  })

  test('a phone shows where sound comes out', () => {
    expect(render({ ...snapshot(), route: 'bluetooth' }).speaker).toBe('Bluetooth')
  })

  test('the volume slider goes up to 200%', () => {
    const view = render({ ...snapshot(), volume: 0.8 })
    expect(view.volume.value).toBe('80')
    expect(view.volume.max).toBe('200')
    expect(view.percent).toBe('80%')
    view.volume.value = '150'
    view.volume.dispatchEvent(new Event('input', { bubbles: true }))
    expect(store.setVolume).toHaveBeenCalledWith(1.5)
  })

  test('Mute keeps its label and says whether it is on', () => {
    const quiet = render({ ...snapshot(), muted: true })
    expect(quiet.mute.textContent?.trim()).toBe('Mute')
    expect(quiet.mute.getAttribute('aria-pressed')).toBe('true')
    quiet.mute.click()
    expect(store.setMuted).toHaveBeenCalledWith(false)
  })
})
