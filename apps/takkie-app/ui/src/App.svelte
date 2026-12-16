<script lang="ts">
  import { getVersion } from '@tauri-apps/api/app'
  import { onMount, tick } from 'svelte'

  import ChannelKeys from './lib/ChannelKeys.svelte'
  import Display from './lib/Display.svelte'
  import EventLog from './lib/EventLog.svelte'
  import Footer from './lib/Footer.svelte'
  import Header from './lib/Header.svelte'
  import OtherChannels from './lib/OtherChannels.svelte'
  import PassphraseDialog from './lib/PassphraseDialog.svelte'
  import PeerList from './lib/PeerList.svelte'
  import PermissionGate from './lib/PermissionGate.svelte'
  import PttButton from './lib/PttButton.svelte'
  import Settings from './lib/Settings.svelte'
  import { micGate } from './lib/state'
  import { app, connect, openSettings, page, shown, turnOn } from './lib/store.svelte'

  const version = getVersion()
  let passphrase: PassphraseDialog | undefined = $state()
  let wasSettings = page.settings

  // Back from Settings, keyboard focus goes where it left from.
  $effect(() => {
    const settings = page.settings
    if (wasSettings && !settings) {
      void tick().then(() => document.querySelector<HTMLElement>('header .settings')?.focus())
    }
    wasSettings = settings
  })

  onMount(() => {
    const connected = connect()
    return () => {
      void connected.then((stop) => stop())
    }
  })
</script>

<svelte:document
  onvisibilitychange={() => {
    void shown(!document.hidden)
  }}
/>

{#if page.settings}
  <Settings snapshot={app.snapshot} log={app.log} />
{:else}
  <Header snapshot={app.snapshot} onSettings={openSettings} />

  <main>
    {#if app.problem}
      <section class="problem" role="alert">
        <h2>The radio isn't running</h2>
        <p>{app.problem}</p>
        <button onclick={() => turnOn()}>Turn it on</button>
      </section>
    {:else if app.snapshot}
      <Display snapshot={app.snapshot} onLock={() => passphrase?.open()} />
      <ChannelKeys snapshot={app.snapshot} />
      <PeerList snapshot={app.snapshot} />
      <OtherChannels snapshot={app.snapshot} calls={app.calls} />
      <PassphraseDialog
        bind:this={passphrase}
        channel={app.snapshot.channel}
        isPrivate={app.snapshot.private}
      />
    {:else if app.access && micGate(app.access) !== 'ready'}
      <PermissionGate access={app.access} />
    {:else}
      <p class="starting">Starting…</p>
    {/if}

    <EventLog log={app.log} />

    <footer>
      {#await version then number}version {number}{/await}
    </footer>

    {#if app.snapshot && !app.problem}
      <div class="talk">
        <PttButton snapshot={app.snapshot} />
      </div>
    {/if}
  </main>

  {#if app.snapshot && !app.problem}
    <Footer snapshot={app.snapshot} />
  {/if}
{/if}

<style>
  main {
    --gutter: 0.75rem;
    flex: 1;
    width: 100%;
    max-width: 34rem;
    margin: 0 auto;
    padding: var(--gutter) max(var(--gutter), env(safe-area-inset-right)) 0
      max(var(--gutter), env(safe-area-inset-left));
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  @media (min-width: 48rem) {
    main {
      --gutter: 1.875rem;
      max-width: 60rem;
    }
  }

  /* Stays at the bottom, in thumb reach, while the rest scrolls above it. */
  .talk {
    position: sticky;
    bottom: 0;
    margin: 0 calc(-1 * var(--gutter));
    padding: 0.5rem var(--gutter) max(var(--gutter), env(safe-area-inset-bottom));
    background: var(--graphite-900);
    border-top: 1px solid var(--line);
  }

  .problem {
    padding: 0.75rem;
    border: 1px solid var(--caution);
    border-radius: 0.75rem;
  }

  .problem h2 {
    color: var(--caution);
  }

  .problem p,
  .starting {
    margin: 0;
  }

  .problem button {
    margin-top: 0.75rem;
    min-height: 2.75rem;
  }

  footer {
    margin-top: auto;
    padding-bottom: var(--gutter);
    text-align: center;
    color: var(--muted);
    font-size: 0.75rem;
  }
</style>
