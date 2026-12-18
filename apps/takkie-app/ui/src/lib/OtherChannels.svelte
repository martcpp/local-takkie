<script lang="ts">
  import { tick } from 'svelte'

  import type { Snapshot } from './engine'
  import { type Call, ordered, twoDigits } from './state'
  import { addPeer, dismissCall, switchChannel } from './store.svelte'

  let { snapshot, calls }: { snapshot: Snapshot; calls: Call[] } = $props()

  const elsewhere = $derived(
    ordered(snapshot.peers, snapshot.channel).filter((peer) => peer.channel !== snapshot.channel),
  )

  let adding = $state(false)
  let typed = $state('')
  let problem: string | null = $state(null)
  let field: HTMLInputElement | undefined = $state()

  async function open() {
    adding = true
    await tick()
    field?.focus()
  }

  function close() {
    adding = false
    typed = ''
    problem = null
  }

  function escape(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      close()
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    problem = await addPeer(typed)
    if (problem === null) {
      close()
    }
  }
</script>

{#if elsewhere.length > 0}
  <section aria-labelledby="others-title">
    <h2 id="others-title">Other channels</h2>
    <ul>
      {#each elsewhere as peer (peer.id)}
        <li>
          <span class="name">{peer.name || peer.id}</span>
          <button
            class="key mono"
            aria-label={`Go to channel ${peer.channel}`}
            onclick={() => switchChannel(peer.channel)}
          >
            CH {twoDigits(peer.channel)}
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<div class="missing">
  {#if adding}
    <form onsubmit={submit}>
      <label for="peer-address">Their address, from the top of their Takkie</label>
      <div class="row">
        <input
          id="peer-address"
          bind:this={field}
          bind:value={typed}
          onkeydown={escape}
          placeholder="192.168.1.24:50211"
          inputmode="url"
          autocomplete="off"
          spellcheck="false"
          aria-invalid={problem !== null}
          aria-describedby={problem ? 'peer-address-problem' : undefined}
        />
        <button type="submit">Add</button>
        <button type="button" onclick={close}>Cancel</button>
      </div>
      {#if problem}
        <p id="peer-address-problem" class="problem">{problem}</p>
      {/if}
    </form>
  {:else}
    <p class="hint">
      Someone missing? Guest Wi-Fi often blocks discovery.
      <button class="link" onclick={open}>Add them by address</button>.
    </p>
  {/if}

  <div class="calls" role="status">
    {#each calls as call (call.addr)}
      <p class="call" class:late={call.late}>
        {#if call.late}
          <span>
            Nobody answered at <span class="mono">{call.addr}</span> yet. Check the address, and that
            Takkie is open there. It keeps calling.
          </span>
          <button class="close" aria-label={`Stop showing ${call.addr}`} onclick={() => dismissCall(call.addr)}>
            ×
          </button>
        {:else}
          <span>Calling <span class="mono">{call.addr}</span>…</span>
        {/if}
      </p>
    {/each}
  </div>
</div>

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding: 0.5rem 0.375rem 0.5rem 0.75rem;
    border-top: 1px solid var(--edge);
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .key {
    flex: none;
    padding: 0.25rem 0.625rem;
    font-size: 0.875rem;
    font-weight: 700;
  }

  .missing {
    display: grid;
    gap: 0.5rem;
    padding-top: 0.75rem;
    border-top: 1px solid var(--edge);
    color: var(--muted);
  }

  .hint,
  .call,
  .problem {
    margin: 0;
  }

  .link {
    padding: 0;
    border: none;
    background: none;
    color: var(--receive);
    text-decoration: underline;
    text-underline-offset: 0.15em;
  }

  form {
    display: grid;
    gap: 0.375rem;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  input {
    flex: 1;
    min-width: 0;
    padding: 0.375rem 0.625rem;
    font: inherit;
    font-family: var(--font-mono);
    color: var(--text);
    background: var(--graphite-900);
    border: 1px solid var(--field-edge);
    border-radius: 0.5rem;
  }

  .problem,
  .late {
    color: var(--caution);
  }

  .calls {
    display: grid;
    gap: 0.375rem;
  }

  .call {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .close {
    flex: none;
    padding: 0 0.5rem;
    background: transparent;
    border-color: transparent;
    color: inherit;
  }
</style>
