<script lang="ts">
  import { onMount } from 'svelte'

  import type { Devices, Direction, Snapshot } from './engine'
  import EventLog from './EventLog.svelte'
  import { keyName } from './keys'
  import LevelMeter from './LevelMeter.svelte'
  import Levels from './Levels.svelte'
  import PassphraseEditor from './PassphraseEditor.svelte'
  import {
    choices,
    micWarning,
    outputLabel,
    systemDefault,
    twoDigits,
    type LogLine,
  } from './state'
  import {
    chosen,
    closeSettings,
    defaultName,
    forgetPeer,
    hasPassphrase,
    listDevices,
    network,
    onPhone,
    playTestSound,
    rememberPeer,
    setDevice,
    setDisplayName,
    setHalfDuplex,
    setPassphrase,
    setTalkInBackground,
    setTalkKey,
    talking,
  } from './store.svelte'

  const CHANNELS = Array.from({ length: 10 }, (_, index) => index + 1)

  let { snapshot, log }: { snapshot: Snapshot | null; log: LogLine[] } = $props()

  let heading = $state<HTMLElement>()
  let devices = $state<Devices | null>(null)
  let unlisted = $state<string | null>(null)
  let ownName = $state('')
  // Waiting for the next key press to become the talk key.
  let listening = $state(false)
  let refused = $state<string | null>(null)
  let editing = $state<number | null>(null)
  let typedPeer = $state('')
  let peerProblem = $state<string | null>(null)

  const warning = $derived(snapshot && micWarning(snapshot.micAdvice))
  const route = $derived(snapshot && outputLabel(snapshot))
  const pickers = $derived([
    {
      direction: 'input' as Direction,
      label: 'Microphone',
      devices: devices?.inputs ?? [],
      chosen: chosen.input,
    },
    {
      direction: 'output' as Direction,
      label: 'Speaker',
      devices: devices?.outputs ?? [],
      chosen: chosen.output,
    },
  ])

  onMount(() => {
    window.scrollTo(0, 0)
    heading?.focus({ preventScroll: true })
    void defaultName().then((name) => (ownName = name))
    if (!onPhone) {
      void listDevices().then((listed) => {
        if (typeof listed === 'string') {
          unlisted = listed
        } else {
          devices = listed
        }
      })
    }
  })

  function pick(direction: Direction, value: string) {
    void setDevice(direction, value || null)
  }

  function listen(on: boolean) {
    refused = null
    listening = on
  }

  function edit(channel: number) {
    listen(false)
    editing = channel
  }

  // Typing in a field means the next key isn't meant to be the talk key.
  function stopListeningInFields(event: FocusEvent) {
    const target = event.target
    if (listening && target instanceof HTMLInputElement && target.type !== 'checkbox') {
      listen(false)
    }
  }

  async function addPeer(event: SubmitEvent) {
    event.preventDefault()
    peerProblem = await rememberPeer(typedPeer)
    if (peerProblem === null) {
      typedPeer = ''
    }
  }

  async function capture(event: KeyboardEvent) {
    if (!listening) {
      return
    }
    event.preventDefault()
    if (event.repeat) {
      return
    }
    if (event.code === 'Escape') {
      listening = false
      return
    }
    const modifier = /^(Shift|Control|Alt|Meta|OS)/.test(event.code)
    if (!modifier && (event.shiftKey || event.ctrlKey || event.altKey || event.metaKey)) {
      refused = 'Press one key on its own, without Shift, Ctrl, Alt or the Windows key.'
      return
    }
    listening = false
    refused = await setTalkKey(event.code)
  }
</script>

<svelte:window onkeydown={capture} onfocusin={stopListeningInFields} />

<header class="top">
  <button class="back" aria-label="Back to the radio" onclick={closeSettings}>
    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3 5 8l5 5" /></svg>
  </button>
  <h1 tabindex="-1" bind:this={heading}>
    <span class="wordmark label">Takkie</span>
    <span class="label">Settings</span>
  </h1>
  <p class="saved">Changes are saved as you make them</p>
</header>

<main>
  <section class="panel" aria-labelledby="station-title">
    <h2 id="station-title">Station</h2>
    <label class="field" for="display-name">Display name</label>
    <input
      id="display-name"
      class="name"
      maxlength="64"
      autocomplete="off"
      spellcheck="false"
      enterkeyhint="done"
      placeholder={ownName}
      value={snapshot?.name ?? ''}
      onchange={(event) => setDisplayName(event.currentTarget.value)}
    />
    <p class="hint">
      Everyone on the network sees this name. Leave it empty to use this {onPhone
        ? 'phone'
        : 'computer'}’s name.
    </p>
  </section>

  {#if snapshot}
    <section class="panel" aria-labelledby="audio-title">
      <h2 id="audio-title">Audio</h2>
      {#if onPhone}
        <p class="hint route">
          Sound goes where the phone sends it{route ? ` (now: ${route})` : ''}. Plug in a headset
          or connect Bluetooth to change it.
        </p>
      {:else if unlisted}
        <p class="hint caution">The microphones and speakers can’t be listed: {unlisted}</p>
      {/if}
      <div class="devices">
        {#each pickers as picker (picker.direction)}
          <div class="device {picker.direction}">
            {#if onPhone}
              <span class="field">{picker.label}</span>
            {:else}
              <label class="field" for="{picker.direction}-device">{picker.label}</label>
              <select
                id="{picker.direction}-device"
                value={picker.chosen ?? ''}
                disabled={!devices}
                onchange={(event) => pick(picker.direction, event.currentTarget.value)}
              >
                <option value="">{systemDefault(picker.devices)}</option>
                {#each choices(picker.devices, picker.chosen) as choice, index (index)}
                  <option value={choice.name}>
                    {choice.missing ? `${choice.name} (not connected)` : choice.name}
                  </option>
                {/each}
              </select>
            {/if}
            {#if picker.direction === 'input'}
              <LevelMeter label="Microphone level" peak={snapshot.mic.peak} />
              <p class="hint" class:caution={warning}>{warning ?? 'Speak to check the level.'}</p>
            {:else}
              <LevelMeter label="Speaker level" peak={snapshot.speaker.peak} />
              <button class="test" onclick={playTestSound}>Play test sound</button>
            {/if}
          </div>
        {/each}
      </div>
      <label class="check">
        <input
          type="checkbox"
          checked={snapshot.halfDuplex}
          onchange={(event) => setHalfDuplex(event.currentTarget.checked)}
        />
        <span>
          <span class="field">Mute my speaker while I talk (half-duplex)</span>
          <span class="hint">
            Keep this on unless everyone wears headphones. Takkie has no echo cancellation, so
            speakers would feed your voice back in.
          </span>
        </span>
      </label>
    </section>

    <div class="panel">
      <Levels {snapshot} />
    </div>
  {:else}
    <p class="hint off">Turn the radio on to change the sound.</p>
  {/if}

  {#if !onPhone}
    <section class="panel" aria-labelledby="ptt-title">
      <h2 id="ptt-title">Push to talk</h2>
      <div class="talk-key">
        <span class="field">Talk key</span>
        <kbd class="mono">{keyName(talking.code)}</kbd>
        <button class="change" aria-pressed={listening} onclick={() => listen(!listening)}>
          {listening ? 'Press a key…' : 'Change key'}
        </button>
      </div>
      {#if listening}
        <p class="hint" role="status">
          Press the key to hold while you talk. Escape keeps {keyName(talking.code)}.
        </p>
      {/if}
      {#if refused}<p class="hint caution" role="alert">{refused}</p>{/if}
      <label class="check">
        <input
          type="checkbox"
          checked={talking.inBackground && !talking.limit}
          disabled={Boolean(talking.limit)}
          onchange={(event) => setTalkInBackground(event.currentTarget.checked)}
        />
        <span>
          <span class="field">Also work when Takkie is in the background</span>
          <span class="hint">
            {talking.limit ??
              'Uses a global shortcut: while Takkie runs, other apps don’t get the key. Pick one you don’t type with, such as F8.'}
          </span>
        </span>
      </label>
      {#if talking.problem}<p class="hint caution" role="alert">{talking.problem}</p>{/if}
    </section>
  {/if}

  <section class="panel" aria-labelledby="passphrases-title">
    <h2 id="passphrases-title">Channel passphrases</h2>
    <p class="hint intro">
      A passphrase encrypts the audio on that channel. Only people with the same passphrase can hear
      you or talk to you there. Everyone on the network can still see names, channels and when
      someone is talking.
    </p>
    <ul class="channels">
      {#each CHANNELS as channel (channel)}
        {@const set = hasPassphrase(channel)}
        <li class:editing={editing === channel}>
          <span class="ch mono">CH {twoDigits(channel)}</span>
          {#if editing === channel}
            <PassphraseEditor {channel} onDone={() => (editing = null)} />
          {:else}
            <span class="state" class:set>
              {#if set}
                <svg viewBox="0 0 12 12" aria-hidden="true">
                  <rect x="2.5" y="5.5" width="7" height="5" rx="1" />
                  <path d="M4 5.5V4a2 2 0 0 1 4 0v1.5" />
                </svg>
                Passphrase set · until Takkie closes
              {:else}
                Open
              {/if}
            </span>
            <span class="row-actions">
              {#if set}
                <button
                  aria-label="Change the passphrase for channel {channel}"
                  onclick={() => edit(channel)}>Change</button
                >
                <button
                  aria-label="Remove the passphrase for channel {channel}"
                  onclick={() => setPassphrase(channel, '')}>Remove</button
                >
              {:else}
                <button
                  aria-label="Set passphrase for channel {channel}"
                  onclick={() => edit(channel)}>Set passphrase</button
                >
              {/if}
            </span>
          {/if}
        </li>
      {/each}
    </ul>
  </section>

  <section class="panel" aria-labelledby="network-title">
    <h2 id="network-title">Network</h2>
    <span class="field" id="peers-title">Manual peers</span>
    <p class="hint intro">
      For networks that block discovery, such as guest Wi-Fi. Ask the other person for their
      address, shown at the top of their Takkie window, or here on a phone.
    </p>
    {#if snapshot?.address}
      <p class="hint own">Your address: <span class="mono">{snapshot.address}</span></p>
    {/if}
    {#if network.peers.length > 0}
      <ul class="peers" aria-labelledby="peers-title">
        {#each network.peers as addr (addr)}
          <li>
            <span class="mono">{addr}</span>
            <button aria-label="Remove {addr}" onclick={() => forgetPeer(addr)}>Remove</button>
          </li>
        {/each}
      </ul>
    {/if}
    <form class="add-peer" onsubmit={addPeer}>
      <input
        aria-labelledby="peers-title"
        aria-invalid={peerProblem !== null}
        aria-describedby={peerProblem ? 'peer-problem' : undefined}
        placeholder="192.168.1.50:50211"
        inputmode="url"
        autocomplete="off"
        spellcheck="false"
        enterkeyhint="done"
        bind:value={typedPeer}
      />
      <button type="submit" disabled={!typedPeer.trim()}>Add peer</button>
    </form>
    {#if peerProblem}
      <p id="peer-problem" class="hint caution" role="alert">{peerProblem}</p>
    {/if}
  </section>

  <EventLog {log} />
</main>

<style>
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1rem;
    min-height: 4.5rem;
    padding: env(safe-area-inset-top) max(1.875rem, env(safe-area-inset-right)) 0
      max(1.875rem, env(safe-area-inset-left));
    background: var(--bar);
    border-bottom: 1px solid var(--edge);
  }

  .back {
    display: grid;
    place-items: center;
    width: 2.75rem;
    height: 2.75rem;
    padding: 0;
    background: transparent;
  }

  svg {
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  h1 {
    display: flex;
    align-items: baseline;
    gap: 1.125rem;
    margin: 0;
    font-size: 0.75rem;
    color: var(--muted);
  }

  h1:focus {
    outline: none;
  }

  .wordmark {
    font-size: 1.75rem;
    font-weight: 800;
    line-height: 1;
    letter-spacing: 0.01em;
    color: var(--text);
  }

  .saved {
    margin: 0 0 0 auto;
    color: var(--muted);
    font-size: 0.8125rem;
  }

  main {
    flex: 1;
    width: 100%;
    max-width: 50rem;
    margin: 0 auto;
    padding: 1.875rem max(1.875rem, env(safe-area-inset-right))
      max(1.875rem, env(safe-area-inset-bottom)) max(1.875rem, env(safe-area-inset-left));
    display: flex;
    flex-direction: column;
    gap: 1.75rem;
  }

  .panel {
    padding: 1.5rem;
    background: var(--bar);
    border: 1px solid var(--edge);
    border-radius: 0.75rem;
  }

  h2 {
    margin-bottom: 1rem;
  }

  .field {
    display: block;
    margin-bottom: 0.5rem;
    font-weight: 600;
    font-size: 0.9375rem;
  }

  .hint {
    display: block;
    margin: 0.5rem 0 0;
    color: var(--muted);
    font-size: 0.8125rem;
  }

  .caution {
    color: var(--caution);
  }

  input.name,
  select {
    width: 100%;
    min-height: 2.75rem;
    padding: 0 0.75rem;
    font: inherit;
    color: var(--text);
    background: var(--graphite-900);
    border: 1px solid var(--field-edge);
    border-radius: 0.375rem;
  }

  input.name {
    max-width: 25rem;
  }

  .route {
    margin: 0 0 1rem;
  }

  .devices {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 14rem), 1fr));
    gap: 1.25rem;
  }

  .device :global(.meter) {
    margin-top: 0.75rem;
  }

  .test {
    margin-top: 0.75rem;
    min-height: 2.5rem;
    font-weight: 600;
  }

  .check {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    margin-top: 1.25rem;
    padding-top: 1.25rem;
    border-top: 1px solid var(--edge);
    cursor: pointer;
  }

  .check input {
    flex: none;
    width: 1.25rem;
    height: 1.25rem;
    margin: 0.125rem 0 0;
    accent-color: var(--lcd);
  }

  .check .field {
    margin: 0;
  }

  .check .hint {
    margin-top: 0.25rem;
  }

  .off {
    margin: 0;
  }

  .talk-key {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem 1rem;
  }

  .talk-key .field {
    margin: 0;
  }

  kbd {
    min-width: 5.5rem;
    padding: 0.5rem 1rem;
    text-align: center;
    font-weight: 700;
    background: var(--graphite-700);
    border: 1px solid var(--line);
    border-bottom-width: 3px;
    border-radius: 0.375rem;
  }

  .change {
    min-height: 2.5rem;
    font-weight: 600;
  }

  .change[aria-pressed='true'] {
    border-color: var(--lcd);
    color: var(--lcd);
  }

  .intro {
    margin: 0 0 0.75rem;
  }

  .channels {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .channels li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1.25rem;
    min-height: 3.5rem;
    padding: 0.5rem 0;
    border-top: 1px solid var(--edge);
  }

  .channels li.editing {
    display: block;
    margin: 0.5rem 0;
    padding: 1rem;
    border: 1px solid var(--line);
    border-radius: 0.5rem;
  }

  .channels li.editing + li {
    border-top: none;
  }

  .ch {
    flex: none;
    width: 3.5rem;
    font-weight: 700;
  }

  .editing .ch {
    display: block;
    width: auto;
    margin-bottom: 0.75rem;
  }

  .state {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex: 1 1 auto;
    color: var(--muted);
    font-size: 0.875rem;
  }

  .state.set {
    color: var(--text);
  }

  .state svg {
    width: 0.875rem;
    height: 0.875rem;
  }

  .row-actions {
    display: flex;
    gap: 0.5rem;
    margin-left: auto;
  }

  .row-actions button {
    font-size: 0.875rem;
    font-weight: 600;
  }

  .own {
    margin: 0 0 0.75rem;
  }

  .peers {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .peers li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    min-height: 3.5rem;
    border-top: 1px solid var(--edge);
    overflow-wrap: anywhere;
  }

  .peers button {
    font-size: 0.875rem;
    font-weight: 600;
  }

  .add-peer {
    display: flex;
    gap: 0.5rem;
    padding-top: 1rem;
    border-top: 1px solid var(--edge);
  }

  .add-peer input {
    flex: 1;
    min-width: 0;
    min-height: 2.75rem;
    padding: 0 0.75rem;
    font: inherit;
    font-family: var(--font-mono);
    color: var(--text);
    background: var(--graphite-900);
    border: 1px solid var(--field-edge);
    border-radius: 0.375rem;
  }

  .add-peer input[aria-invalid='true'] {
    border-color: var(--caution);
  }

  .add-peer button {
    flex: none;
    min-height: 2.75rem;
    font-weight: 600;
  }

  /* The phone design. */
  @media (max-width: 47.99rem) {
    .top {
      padding-top: calc(1rem + env(safe-area-inset-top));
      padding-bottom: 0.75rem;
      padding-left: max(1rem, env(safe-area-inset-left));
      padding-right: max(1rem, env(safe-area-inset-right));
    }

    .back {
      width: 3rem;
      height: 3rem;
    }

    .saved {
      flex: 1 1 100%;
      margin: 0;
    }

    main {
      padding: 1rem max(0.75rem, env(safe-area-inset-right))
        max(1rem, env(safe-area-inset-bottom)) max(0.75rem, env(safe-area-inset-left));
      gap: 1rem;
    }

    .panel {
      padding: 1rem;
    }

    input.name {
      max-width: none;
    }
  }
</style>
