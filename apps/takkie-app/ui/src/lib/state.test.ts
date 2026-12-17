import { describe as suite, expect, test } from 'vitest'

import type { Access, Peer, Snapshot } from './engine'
import { peer, snapshot } from './fixtures'
import {
  ANSWER_WITHIN,
  MAX_LOG,
  METER_SEGMENTS,
  NO_MIC,
  NO_NETWORK,
  PEER_LINES,
  SAVED,
  SHORT_PASSPHRASE,
  asStrength,
  choices,
  describe,
  display,
  initial,
  label,
  lamps,
  meter,
  micGate,
  micWarning,
  nextStrength,
  onChannel,
  ordered,
  inputLabel,
  isShortPassphrase,
  outputLabel,
  peerState,
  peersFrom,
  savedFrom,
  systemDefault,
  twoDigits,
  withAccess,
  withCall,
  withEvent,
  withNote,
  withProblem,
  withSnapshot,
  withoutCall,
} from './state'

const running = (peers: Peer[] = []) => withSnapshot(initial(), snapshot(peers))

suite('snapshots and problems', () => {
  test('nothing is known at the start', () => {
    expect(initial()).toEqual({ snapshot: null, problem: null, access: null, log: [], calls: [] })
  })

  test('a snapshot replaces the last one and clears a problem', () => {
    const broken = withProblem(initial(), 'the port is taken')
    expect(broken.problem).toBe('the port is taken')
    const fixed = withSnapshot(broken, snapshot([peer('01', 'Kitchen')]))
    expect(fixed.problem).toBeNull()
    expect(fixed.snapshot?.peers).toHaveLength(1)
  })

  test('a problem hides the stale snapshot and keeps the log', () => {
    const state = withEvent(running(), { type: 'warning', text: 'careful' }, 5)
    const broken = withProblem(state, 'stopped')
    expect(broken.snapshot).toBeNull()
    expect(broken.log).toEqual([{ at: 5, text: 'careful' }])
  })
})

suite('the network coming and going', () => {
  const offline = { ...snapshot(), network: false }

  test('losing it is logged once, not on every snapshot', () => {
    let state = withSnapshot(running(), offline, 5)
    expect(state.log).toEqual([{ at: 5, text: NO_NETWORK }])
    state = withSnapshot(state, offline, 6)
    expect(state.log).toHaveLength(1)
  })

  test('getting it back is logged too', () => {
    const state = withSnapshot(withSnapshot(running(), offline, 5), snapshot(), 9)
    expect(state.log.map((line) => line.text)).toEqual([NO_NETWORK, 'Back on the network'])
    expect(state.log[1].at).toBe(9)
  })

  test('starting without a network says so, starting with one says nothing', () => {
    expect(withSnapshot(initial(), offline, 1).log).toHaveLength(1)
    expect(withSnapshot(initial(), snapshot(), 1).log).toEqual([])
  })
})

suite('events change the peer list at once', () => {
  test('a peer joins, talks, stops and leaves', () => {
    const kitchen = peer('02', 'Kitchen')
    let state = withEvent(running([peer('03', 'Attic')]), { type: 'peerJoined', peer: kitchen }, 1)
    expect(state.snapshot?.peers.map((p) => p.id)).toEqual(['02', '03'])

    state = withEvent(state, { type: 'talkStarted', id: '02' }, 2)
    expect(state.snapshot?.peers[0].talking).toBe(true)
    expect(state.snapshot?.peers[1].talking).toBe(false)

    state = withEvent(state, { type: 'talkStopped', id: '02' }, 3)
    expect(state.snapshot?.peers[0].talking).toBe(false)

    state = withEvent(state, { type: 'peerLeft', id: '02' }, 4)
    expect(state.snapshot?.peers.map((p) => p.id)).toEqual(['03'])
    expect(state.log.map((line) => line.text)).toEqual(['Kitchen joined (channel 2)', 'Kitchen left'])
  })

  test('an update replaces the peer instead of adding a second one', () => {
    const state = withEvent(
      running([peer('02', 'Kitchen', 2)]),
      { type: 'peerUpdated', peer: peer('02', 'Kitchen', 5) },
      1,
    )
    expect(state.snapshot?.peers).toHaveLength(1)
    expect(state.snapshot?.peers[0].channel).toBe(5)
    expect(state.log[0].text).toBe('Kitchen is on channel 5')
  })

  test('a wrong passphrase marks the peer and explains', () => {
    const state = withEvent(running([peer('02', 'Garage')]), { type: 'wrongPassphrase', id: '02' }, 1)
    expect(state.snapshot?.peers[0].mismatch).toBe(true)
    expect(state.log[0].text).toContain('Garage uses another passphrase')
  })

  test('events before the first snapshot are logged and nothing breaks', () => {
    const state = withEvent(initial(), { type: 'peerLeft', id: '09' }, 1)
    expect(state.snapshot).toBeNull()
    expect(state.log).toEqual([{ at: 1, text: '09 left' }])
  })

  test('the earlier state is not changed', () => {
    const before = running([peer('02', 'Kitchen')])
    withEvent(before, { type: 'talkStarted', id: '02' }, 1)
    expect(before.snapshot?.peers[0].talking).toBe(false)
    expect(before.log).toEqual([])
  })
})

suite('the event log', () => {
  test('each kind of event reads naturally', () => {
    const peers = [peer('02', 'Kitchen'), peer('03', '')]
    expect(describe({ type: 'peerJoined', peer: peers[1] }, peers)).toBe('03 joined (channel 2)')
    expect(describe({ type: 'talkStarted', id: '02' }, peers)).toBeNull()
    expect(describe({ type: 'talkStopped', id: '02' }, peers)).toBeNull()
    expect(
      describe({ type: 'deviceStarted', direction: 'input', description: 'Headset (48000 Hz)' }, peers),
    ).toBe('Microphone: Headset (48000 Hz)')
    expect(describe({ type: 'deviceLost', direction: 'output' }, peers)).toBe('Speaker lost, retrying')
    expect(describe({ type: 'warning', text: 'no such microphone' }, peers)).toBe('no such microphone')
  })

  test('a peer is called by name, or by id while it has none', () => {
    const peers = [peer('02', 'Kitchen'), peer('03', '')]
    expect(label(peers, '02')).toBe('Kitchen')
    expect(label(peers, '03')).toBe('03')
    expect(label(peers, '99')).toBe('99')
  })

  test('only the newest lines are kept', () => {
    let state = running()
    for (let n = 0; n < MAX_LOG + 5; n += 1) {
      state = withEvent(state, { type: 'warning', text: `line ${n}` }, n)
    }
    expect(state.log).toHaveLength(MAX_LOG)
    expect(state.log[0].text).toBe('line 5')
    expect(state.log.at(-1)?.text).toBe(`line ${MAX_LOG + 4}`)
  })
})

suite('microphone permission', () => {
  const access = (microphone: Access['microphone']): Access => ({
    microphone,
    notifications: 'granted',
  })

  test('granted is ready, whatever notifications say', () => {
    expect(micGate(access('granted'))).toBe('ready')
    expect(micGate({ microphone: 'granted', notifications: 'denied' })).toBe('ready')
  })

  test('not asked yet, or refused once, can be asked', () => {
    expect(micGate(access('prompt'))).toBe('ask')
    expect(micGate(access('prompt-with-rationale'))).toBe('ask')
  })

  test('refused for good needs the settings', () => {
    expect(micGate(access('denied'))).toBe('settings')
  })

  test('what is allowed is remembered next to everything else', () => {
    const state = withAccess(running([peer('01', 'Kitchen')]), access('prompt'))
    expect(state.access?.microphone).toBe('prompt')
    expect(state.snapshot?.peers).toHaveLength(1)
  })
})

suite('the display', () => {
  const talking = (id: string, name: string, channel = 2) => peer(id, name, channel, { talking: true })

  test('standby: nobody here, or a free channel', () => {
    expect(display(snapshot())).toMatchObject({
      state: 'standby',
      here: 0,
      line: 'Nobody else here yet',
      warning: false,
    })
    const quiet = snapshot([peer('01', 'Bedroom'), talking('02', 'Office', 5)])
    expect(display(quiet)).toMatchObject({ here: 1, line: 'Channel 2 is free', warning: false })
  })

  test('receiving names who is talking on our channel', () => {
    expect(display(snapshot([talking('01', 'Bedroom')]))).toMatchObject({
      state: 'receiving',
      line: 'Bedroom is talking',
    })
    const crowd = snapshot([talking('01', 'Bedroom'), talking('03', 'Attic'), talking('04', '')])
    expect(display(crowd)).toMatchObject({ here: 3, line: 'Attic and 2 more are talking' })
  })

  test('transmitting says so, and who else talks', () => {
    expect(display({ ...snapshot(), transmitting: true })).toMatchObject({
      state: 'transmitting',
      line: 'You are talking on channel 2',
    })
    const both = { ...snapshot([talking('01', 'Bedroom')]), transmitting: true }
    expect(display(both).line).toBe('You and Bedroom are talking')
  })

  test('a microphone problem while transmitting comes first', () => {
    const loud: Snapshot = {
      ...snapshot([talking('01', 'Bedroom')]),
      transmitting: true,
      micAdvice: 'clipping',
    }
    expect(display(loud)).toMatchObject({ state: 'transmitting', warning: true })
    expect(display(loud).line).toContain('too loud')
  })

  test('standby shows the most important problem', () => {
    const odd = peer('01', 'Bedroom', 2, { mismatch: true })
    const all: Snapshot = {
      ...snapshot([odd]),
      network: false,
      inputDevice: null,
      micAdvice: 'quiet',
    }
    expect(display(all)).toMatchObject({ line: 'No Wi-Fi or local network', warning: true })
    expect(display({ ...all, network: true }).line).toBe(NO_MIC)
    expect(display({ ...all, network: true, inputDevice: 'Mic' }).line).toContain('too quiet')
    expect(display({ ...all, network: true, inputDevice: 'Mic', micAdvice: 'fine' })).toMatchObject({
      line: 'Bedroom uses a different passphrase',
      warning: true,
    })
  })

  test('someone talking hides a problem nobody needs to act on now', () => {
    const odd = peer('01', 'Bedroom', 2, { mismatch: true })
    expect(display(snapshot([odd, talking('02', 'Attic')]))).toMatchObject({
      state: 'receiving',
      warning: false,
    })
  })

  test('the meter lights segments on the decibel scale', () => {
    const level = (peak: number) => display({ ...snapshot(), mic: { rms: 0, peak } }).lit
    expect(level(0)).toBe(0)
    expect(level(1)).toBe(METER_SEGMENTS)
    expect(level(0.1)).toBe(Math.round(METER_SEGMENTS * (2 / 3)))
  })
})

suite('channel keys', () => {
  test('each key counts the others on its channel', () => {
    const peers = [peer('01', 'a', 1), peer('02', 'b', 7), peer('03', 'c', 7)]
    expect(onChannel(peers, 1)).toBe(1)
    expect(onChannel(peers, 7)).toBe(2)
    expect(onChannel(peers, 3)).toBe(0)
  })
})

suite('the lamps', () => {
  test('TX is ours, RX is someone talking on our channel', () => {
    const talker = peer('01', 'mira', 2, { talking: true })
    expect(lamps(snapshot())).toEqual({ tx: false, rx: false })
    expect(lamps({ ...snapshot([talker]), transmitting: true })).toEqual({ tx: true, rx: true })
    expect(lamps(snapshot([{ ...talker, channel: 3 }])).rx).toBe(false)
  })
})

suite('meters and notes', () => {
  test('meters use a decibel scale', () => {
    expect(meter(0)).toBe(0)
    expect(meter(0.0005)).toBe(0)
    expect(meter(Number.NaN)).toBe(0)
    expect(meter(1)).toBe(1)
    expect(meter(4)).toBe(1)
    expect(meter(0.1)).toBeCloseTo(40 / 60)
    expect(meter(0.01)).toBeCloseTo(20 / 60)
  })

  test('a note is added to the log like an event line', () => {
    const state = withNote(running(), 'Channel 3', 7)
    expect(state.log).toEqual([{ at: 7, text: 'Channel 3' }])
    expect(state.snapshot).not.toBeNull()
  })
})

suite('where sound comes out', () => {
  test('a phone names its route', () => {
    expect(outputLabel({ ...snapshot(), route: 'speaker' })).toBe('Phone speaker')
    expect(outputLabel({ ...snapshot(), route: 'wired' })).toBe('Wired headset')
    expect(outputLabel({ ...snapshot(), route: 'bluetooth' })).toBe('Bluetooth')
  })

  test('a computer names its device, without the stream settings', () => {
    const device = { ...snapshot(), outputDevice: 'Headphones (48000 Hz, 2 ch, f32)' }
    expect(outputLabel(device)).toBe('Headphones')
    const brackets = { ...snapshot(), outputDevice: 'Speakers (Realtek) (44100 Hz, 2 ch, i16)' }
    expect(outputLabel(brackets)).toBe('Speakers (Realtek)')
  })

  test('nothing is shown while no speaker runs', () => {
    expect(outputLabel({ ...snapshot(), outputDevice: null })).toBeNull()
  })

  test('the microphone is named the same way', () => {
    expect(inputLabel({ ...snapshot(), inputDevice: 'Headset Mic (Jabra) (48000 Hz, 1 ch, f32)' })).toBe(
      'Headset Mic (Jabra)',
    )
    expect(inputLabel({ ...snapshot(), inputDevice: null })).toBeNull()
  })
})

suite('peer order', () => {
  test('your channel first, then names, nameless last', () => {
    const peers = [
      peer('01', 'zed', 2),
      peer('02', 'Amy', 5),
      peer('04', '', 2),
      peer('03', 'bob', 2),
    ]
    expect(ordered(peers, 2).map((p) => p.name)).toEqual(['bob', 'zed', '', 'Amy'])
    expect(peers[0].name).toBe('zed')
  })
})

suite('calling an address by hand', () => {
  const ADDR = '192.168.1.30:50211'

  test('a call is logged once, however often it is added', () => {
    const once = withCall(running(), ADDR, 10)
    expect(once.calls).toEqual([{ addr: ADDR, at: 10, late: false }])
    expect(once.log.map((line) => line.text)).toEqual([`Calling ${ADDR}`])
    expect(withCall(once, ADDR, 20)).toBe(once)
  })

  test('goes late when nobody answers in time', () => {
    const calling = withCall(running(), ADDR, 1_000)
    const early = withSnapshot(calling, snapshot(), 1_000 + ANSWER_WITHIN - 1)
    expect(early.calls).toBe(calling.calls)
    const late = withSnapshot(calling, snapshot(), 1_000 + ANSWER_WITHIN)
    expect(late.calls).toEqual([{ addr: ADDR, at: 1_000, late: true }])
  })

  test('ends when someone answers from the address', () => {
    const calling = withCall(running(), ADDR, 1_000)
    const answered = withSnapshot(calling, snapshot([peer('a1', 'mira', 4, { addr: ADDR })]), 2_000)
    expect(answered.calls).toEqual([])
  })

  test('can be hidden, and a stopped engine drops every call', () => {
    const calling = withCall(withCall(running(), ADDR, 1), '10.0.0.2:40000', 1)
    expect(withoutCall(calling, ADDR).calls.map((call) => call.addr)).toEqual(['10.0.0.2:40000'])
    expect(withProblem(calling, 'the port is taken').calls).toEqual([])
  })
})

suite('a row in the people list', () => {
  test('talking or idle', () => {
    expect(peerState(peer('a', 'mira', 2, { talking: true }), true)).toBe('talking')
    expect(peerState(peer('a', 'mira'), true)).toBe('idle')
  })

  test('a different passphrase outranks everything', () => {
    const all = { mismatch: true, muted: true, nearby: true, talking: true }
    expect(peerState(peer('a', 'mira', 2, all), true)).toBe('mismatch')
  })

  test('muted by you outranks the room and talking', () => {
    const muted = { muted: true, nearby: true, talking: true }
    expect(peerState(peer('a', 'mira', 2, muted), true)).toBe('muted')
  })

  test('in the room only while the room echo guard is on', () => {
    const nearby = peer('a', 'mira', 2, { nearby: true, talking: true })
    expect(peerState(nearby, true)).toBe('nearby')
    expect(peerState(nearby, false)).toBe('talking')
  })

  test('only the passphrase line is shortened for a phone', () => {
    expect(PEER_LINES.mismatch).toEqual({
      line: 'Different passphrase. You can’t hear each other.',
      short: 'Wrong passphrase',
    })
    expect(Object.values(PEER_LINES).filter((words) => words.short)).toHaveLength(1)
  })

  test('channels are written with two digits', () => {
    expect([1, 4, 10].map(twoDigits)).toEqual(['01', '04', '10'])
  })
})

suite('voice processing', () => {
  test('a strength button steps off, normal, strong and round again', () => {
    expect(nextStrength('off')).toBe('normal')
    expect(nextStrength('normal')).toBe('strong')
    expect(nextStrength('strong')).toBe('off')
  })

  test('only a real strength is taken from storage', () => {
    expect(asStrength('strong')).toBe('strong')
    expect(asStrength('loud')).toBeNull()
    expect(asStrength(null)).toBeNull()
  })

  test('the microphone warning says what to do', () => {
    expect(micWarning('fine')).toBeNull()
    expect(micWarning('clipping')).toContain('move back')
    expect(micWarning('quiet')).toContain('move closer')
  })
})

suite('settings', () => {
  const storage = (kept: Record<string, string>) => ({
    getItem: (key: string) => kept[key] ?? null,
  })

  test('nothing kept starts the radio with its defaults', () => {
    expect(savedFrom(storage({}))).toEqual({
      name: null,
      inputDevice: null,
      outputDevice: null,
      halfDuplex: null,
      beeps: null,
      peers: [],
    })
  })

  test('what was kept is read back', () => {
    const saved = savedFrom(
      storage({
        [SAVED.name]: 'studio-pc',
        [SAVED.inputDevice]: 'Headset Mic',
        [SAVED.outputDevice]: 'Speakers',
        [SAVED.halfDuplex]: 'no',
        [SAVED.beeps]: 'yes',
        [SAVED.peers]: '["192.168.1.90:50211"]',
      }),
    )
    expect(saved).toEqual({
      name: 'studio-pc',
      inputDevice: 'Headset Mic',
      outputDevice: 'Speakers',
      halfDuplex: false,
      beeps: true,
      peers: ['192.168.1.90:50211'],
    })
  })

  test('unreadable manual peers count as none', () => {
    expect(peersFrom(null)).toEqual([])
    expect(peersFrom('not json')).toEqual([])
    expect(peersFrom('{"a":1}')).toEqual([])
    expect(peersFrom('["10.0.0.7:4000", 7, null]')).toEqual(['10.0.0.7:4000'])
  })

  test('the default device is named in the first choice', () => {
    expect(systemDefault([])).toBe('System default')
    expect(
      systemDefault([
        { name: 'Webcam', isDefault: false },
        { name: 'Built-in Microphone', isDefault: true },
      ]),
    ).toBe('System default (Built-in Microphone)')
  })

  test('a chosen device that is gone stays in the picker, marked', () => {
    const devices = [{ name: 'Built-in Microphone', isDefault: true }]
    expect(choices(devices, null)).toEqual([{ name: 'Built-in Microphone', missing: false }])
    expect(choices(devices, 'Built-in Microphone')).toEqual([
      { name: 'Built-in Microphone', missing: false },
    ])
    expect(choices(devices, 'Headset Mic')).toEqual([
      { name: 'Built-in Microphone', missing: false },
      { name: 'Headset Mic', missing: true },
    ])
  })
})

suite('passphrases', () => {
  test('a short passphrase gets a warning and an empty one does not', () => {
    expect(isShortPassphrase('')).toBe(false)
    expect(isShortPassphrase('hunter2')).toBe(true)
    expect(isShortPassphrase('a'.repeat(SHORT_PASSPHRASE - 1))).toBe(true)
    expect(isShortPassphrase('a'.repeat(SHORT_PASSPHRASE))).toBe(false)
  })

  test('length counts characters, not code units', () => {
    expect(isShortPassphrase('\u{1F99C}'.repeat(SHORT_PASSPHRASE - 1))).toBe(true)
    expect(isShortPassphrase('\u{1F99C}'.repeat(SHORT_PASSPHRASE))).toBe(false)
  })
})
