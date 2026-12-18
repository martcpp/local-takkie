<script lang="ts">
  import { onMount, type Snippet } from 'svelte'

  import { isShortPassphrase } from './state'
  import { setPassphrase } from './store.svelte'

  let {
    channel,
    onDone,
    actions,
  }: { channel: number; onDone: () => void; actions?: Snippet } = $props()

  let passphrase = $state('')
  let visible = $state(false)
  let field = $state<HTMLInputElement>()
  const short = $derived(isShortPassphrase(passphrase))

  onMount(() => field?.focus())

  async function save(event: SubmitEvent) {
    event.preventDefault()
    if (!passphrase) {
      return
    }
    const secret = passphrase
    passphrase = ''
    await setPassphrase(channel, secret)
    onDone()
  }

  function cancel() {
    passphrase = ''
    onDone()
  }
</script>

<form class="editor" onsubmit={save}>
  <label class="field" for="passphrase-{channel}">New passphrase</label>
  <div class="entry">
    <input
      id="passphrase-{channel}"
      type={visible ? 'text' : 'password'}
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      maxlength="128"
      placeholder="A few random words"
      bind:this={field}
      bind:value={passphrase}
      onkeydown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault()
          cancel()
        }
      }}
    />
    <button type="button" aria-pressed={visible} onclick={() => (visible = !visible)}>
      {visible ? 'Hide' : 'Show'}
    </button>
    <button type="submit" class="save" disabled={!passphrase}>Save</button>
  </div>
  {#if short}
    <p class="short" role="status">
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <path d="M8 1.75 15 14.25H1Z" />
        <path d="M8 6.5v3.5M8 12v.25" />
      </svg>
      This passphrase is short. Someone who records the traffic could guess it offline. A few random
      words are much stronger.
    </p>
  {/if}
  <div class="actions">
    {@render actions?.()}
    <button type="button" onclick={cancel}>Cancel</button>
  </div>
</form>

<style>
  .field {
    display: block;
    margin-bottom: 0.5rem;
    font-weight: 600;
    font-size: 0.9375rem;
  }

  .editor {
    container-type: inline-size;
  }

  .entry {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  input {
    flex: 1 1 12rem;
    min-width: 0;
    min-height: 2.75rem;
    padding: 0 0.75rem;
    font: inherit;
    color: var(--text);
    background: var(--graphite-900);
    border: 1px solid var(--field-edge);
    border-radius: 0.375rem;
  }

  input:focus {
    border-color: var(--caution);
  }

  .entry button {
    min-height: 2.75rem;
    font-weight: 600;
  }

  .save {
    background: var(--lcd);
    border-color: var(--lcd);
    color: var(--lcd-ink);
  }

  .short {
    display: flex;
    gap: 0.5rem;
    margin: 0.75rem 0 0;
    color: var(--caution);
    font-size: 0.8125rem;
  }

  .short svg {
    flex: none;
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linejoin: round;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 0.5rem;
    margin-top: 0.75rem;
  }

  @container (max-width: 22rem) {
    input {
      flex-basis: 100%;
    }

    .entry button {
      flex: 1;
    }
  }
</style>
