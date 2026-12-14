<script lang="ts">
  import type { Snapshot } from './engine'
  import { channelKey, forRadio, stepChannel } from './keys'
  import { onChannel, twoDigits } from './state'
  import { hasPassphrase, switchChannel } from './store.svelte'

  let { snapshot }: { snapshot: Snapshot } = $props()

  const CHANNELS = Array.from({ length: 10 }, (_, index) => index + 1)
  const MOST_DASHES = 4
  const keys: HTMLButtonElement[] = []

  const people = (count: number) =>
    count === 0 ? 'nobody' : count === 1 ? '1 person' : `${count} people`

  function digit(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey) {
      return
    }
    const channel = channelKey(event.key)
    if (channel !== null && forRadio(event.target as HTMLElement | null)) {
      event.preventDefault()
      void switchChannel(channel)
    }
  }

  function arrow(event: KeyboardEvent) {
    const next = stepChannel(snapshot.channel, event.key)
    if (next !== null) {
      event.preventDefault()
      void switchChannel(next)
      keys[next - 1]?.focus()
    }
  }
</script>

<svelte:window onkeydown={digit} />

<section aria-labelledby="channel-title">
  <header>
    <h2 id="channel-title">Channel</h2>
    <p class="hint">Keys 1–9, and 0 for 10 · marks show how many people are on each</p>
  </header>
  <div class="keys" role="radiogroup" aria-labelledby="channel-title">
    {#each CHANNELS as channel (channel)}
      {@const count = onChannel(snapshot.peers, channel)}
      {@const selected = channel === snapshot.channel}
      {@const locked = selected ? snapshot.private : hasPassphrase(channel)}
      <button
        bind:this={keys[channel - 1]}
        class="key"
        class:selected
        role="radio"
        aria-checked={selected}
        aria-label={`Channel ${channel}, ${people(count)}${locked ? ', passphrase set' : ''}`}
        tabindex={selected ? 0 : -1}
        onclick={() => switchChannel(channel)}
        onkeydown={arrow}
      >
        <span class="number">{twoDigits(channel)}</span>
        <span class="marks" aria-hidden="true">
          {#if count > MOST_DASHES}
            {count}
          {:else}
            {#each Array.from({ length: count }, (_, dash) => dash) as dash (dash)}
              <span class="dash"></span>
            {/each}
          {/if}
        </span>
        {#if locked}
          <svg class="lock" viewBox="0 0 12 12" aria-hidden="true">
            <rect x="2.5" y="5.5" width="7" height="5" rx="1" />
            <path d="M4 5.5V4a2 2 0 0 1 4 0v1.5" />
          </svg>
        {/if}
      </button>
    {/each}
  </div>
</section>

<style>
  header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 0.625rem;
  }

  h2 {
    margin: 0;
  }

  .hint {
    margin: 0;
    font-size: 0.875rem;
    color: var(--muted);
    text-align: right;
  }

  .keys {
    display: grid;
    grid-template-columns: repeat(10, 1fr);
    gap: 0.5625rem;
  }

  .key {
    position: relative;
    display: grid;
    justify-items: center;
    align-content: center;
    gap: 0.4375rem;
    min-width: 0;
    min-height: 4.375rem;
    padding: 0.5rem 0.25rem;
    background: var(--graphite-800);
    border: 1px solid var(--edge);
    border-radius: 0.375rem;
  }

  .number {
    font-family: var(--font-mono);
    font-size: 1.375rem;
    font-weight: 600;
    line-height: 1;
  }

  .marks {
    display: flex;
    align-items: center;
    gap: 3px;
    height: 0.75rem;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    font-weight: 700;
    color: var(--muted);
  }

  .dash {
    width: 0.5625rem;
    height: 0.1875rem;
    border-radius: 1px;
    background: currentColor;
  }

  .lock {
    position: absolute;
    top: 0.4375rem;
    right: 0.5rem;
    width: 0.75rem;
    height: 0.75rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
  }

  .selected {
    color: var(--lcd-ink);
    background: var(--lcd);
    border-color: var(--lcd);
  }

  .selected .marks {
    color: var(--lcd-ink);
  }

  /* A hint about keys is no use without a keyboard. */
  @media (pointer: coarse), (max-width: 47.99rem) {
    .hint {
      display: none;
    }
  }

  /* Two rows of five, or more rows with large text. The heading stays for screen readers. */
  @media (max-width: 47.99rem) {
    header {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }

    .keys {
      grid-template-columns: repeat(auto-fill, minmax(max(17%, 2.75rem), 1fr));
      gap: 0.625rem;
    }

    .key {
      min-height: 3.5rem;
      border-radius: 0.5rem;
    }
  }
</style>
