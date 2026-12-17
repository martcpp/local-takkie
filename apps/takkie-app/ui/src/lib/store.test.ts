import { beforeAll, beforeEach, describe as suite, expect, test, vi } from 'vitest'

import { snapshot } from './fixtures'
import { SAVED } from './state'

vi.mock('./engine')

async function load(kept: string[] = []) {
  vi.resetModules()
  localStorage.setItem(SAVED.peers, JSON.stringify(kept))
  const engine = vi.mocked(await import('./engine'))
  engine.checkPeer.mockImplementation(async (typed) => {
    if (!typed.includes(':')) {
      throw 'Add the port after a colon, like 192.168.1.24:50211.'
    }
    return typed.trim()
  })
  engine.addPeer.mockImplementation(async (addr) => addr)
  engine.permissions.mockResolvedValue({ microphone: 'granted', notifications: 'granted' })
  engine.snapshot.mockResolvedValue(snapshot())
  const store = await import('./store.svelte')
  return { engine, store }
}

const kept = () => JSON.parse(localStorage.getItem(SAVED.peers) ?? 'null')

beforeAll(async () => {
  await import('./store.svelte')
}, 60_000)

beforeEach(() => {
  localStorage.clear()
})

suite('manual peers', () => {
  test('are kept with the radio off and called when it starts', async () => {
    const { engine, store } = await load()
    expect(await store.rememberPeer(' 192.168.1.50:50211 ')).toBeNull()
    expect(store.network.peers).toEqual(['192.168.1.50:50211'])
    expect(kept()).toEqual(['192.168.1.50:50211'])
    expect(engine.addPeer).not.toHaveBeenCalled()

    await store.turnOn()
    expect(engine.startRadio).toHaveBeenCalledWith(
      expect.objectContaining({ peers: ['192.168.1.50:50211'] }),
    )
  })

  test('are refused with a reason, and only once each', async () => {
    const { store } = await load(['10.0.0.7:4000'])
    expect(await store.rememberPeer('192.168.1.50')).toBe(
      'Add the port after a colon, like 192.168.1.24:50211.',
    )
    expect(await store.rememberPeer('10.0.0.7:4000')).toBe('10.0.0.7:4000 is on the list already.')
    expect(store.network.peers).toEqual(['10.0.0.7:4000'])
  })

  test('are called at once while the radio runs, and removed the same way', async () => {
    const { engine, store } = await load()
    await store.turnOn()
    expect(await store.rememberPeer('192.168.1.50:50211')).toBeNull()
    expect(engine.addPeer).toHaveBeenCalledWith('192.168.1.50:50211')
    expect(store.app.calls.map((call) => call.addr)).toEqual(['192.168.1.50:50211'])

    await store.forgetPeer('192.168.1.50:50211')
    expect(engine.removePeer).toHaveBeenCalledWith('192.168.1.50:50211')
    expect(store.network.peers).toEqual([])
    expect(store.app.calls).toEqual([])
    expect(kept()).toEqual([])
  })
})
