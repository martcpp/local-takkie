<script lang="ts">
  import PassphraseEditor from './PassphraseEditor.svelte'
  import { setPassphrase } from './store.svelte'

  let { channel, isPrivate }: { channel: number; isPrivate: boolean } = $props()

  let dialog: HTMLDialogElement
  // A fresh editor each time, so nothing typed before is still in it.
  let editing = $state(false)

  export function open() {
    editing = true
    dialog.showModal()
    // An entry for the system back gesture to undo, so it closes the dialog
    // and doesn't leave the app.
    history.pushState({ dialog: true }, '')
  }

  function closed() {
    editing = false
    if (history.state?.dialog) {
      history.back()
    }
  }

  async function makeOpen() {
    await setPassphrase(channel, '')
    dialog.close()
  }
</script>

<svelte:window
  onpopstate={() => {
    if (dialog.open) {
      dialog.close()
    }
  }}
/>

<dialog bind:this={dialog} aria-labelledby="passphrase-title" onclose={closed}>
  <h2 id="passphrase-title">Passphrase for channel {channel}</h2>
  <p>
    Everyone who should hear you sets the same passphrase on this channel. It is kept until Takkie
    closes, never on disk.
  </p>
  {#if editing}
    <PassphraseEditor {channel} onDone={() => dialog.close()}>
      {#snippet actions()}
        {#if isPrivate}
          <button type="button" onclick={makeOpen}>Make it open</button>
        {/if}
      {/snippet}
    </PassphraseEditor>
  {/if}
</dialog>

<style>
  dialog {
    width: min(26rem, calc(100vw - 2rem));
    padding: 1rem;
    border: 1px solid var(--line);
    border-radius: 0.75rem;
    background: var(--graphite-900);
    color: var(--text);
  }

  dialog::backdrop {
    background: color-mix(in srgb, var(--graphite-900) 75%, transparent);
  }

  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.0625rem;
    text-transform: none;
    letter-spacing: 0;
    color: var(--text);
  }

  p {
    margin: 0 0 0.75rem;
    color: var(--muted);
    font-size: 0.875rem;
  }
</style>
