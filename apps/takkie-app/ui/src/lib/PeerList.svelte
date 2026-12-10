<script lang="ts">
  import type { Snapshot } from './engine'
  import { NO_NETWORK, PEER_LINES, type PeerState, ordered, peerState, twoDigits } from './state'
  import { setPeerMuted } from './store.svelte'

  let { snapshot }: { snapshot: Snapshot } = $props()

  const peers = $derived(ordered(snapshot.peers, snapshot.channel))
  const here = $derived(peers.filter((peer) => peer.channel === snapshot.channel))
  const elsewhere = $derived(peers.filter((peer) => peer.channel !== snapshot.channel))
</script>

{#snippet speaker(muted: boolean)}
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M2 6h2.5L8 3v10L4.5 10H2Z" />
    {#if muted}
      <path d="M10.5 6l4 4M14.5 6l-4 4" />
    {:else}
      <path d="M10.5 5.5a3.5 3.5 0 0 1 0 5M12.5 3.5a6 6 0 0 1 0 9" />
    {/if}
  </svg>
{/snippet}

{#snippet mark(state: PeerState)}
  {#if state === 'muted'}
    {@render speaker(true)}
  {:else if state === 'talking'}
    <svg class="filled" viewBox="0 0 16 16" aria-hidden="true">
      <rect x="1" y="8" width="2.5" height="6" />
      <rect x="5" y="3" width="2.5" height="11" />
      <rect x="9" y="6" width="2.5" height="8" />
      <rect x="13" y="10" width="2.5" height="4" />
    </svg>
  {:else if state === 'mismatch'}
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path d="M8 1.75 15 14.25H1Z" />
      <path d="M8 6.5v3.5M8 12v.25" />
    </svg>
  {:else if state === 'nearby'}
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path d="M2.5 7.5 8 2.5l5.5 5V14h-11Z" />
      <path d="M6.5 14v-4h3v4" />
    </svg>
  {:else}
    <svg class="filled" viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="3" />
    </svg>
  {/if}
{/snippet}

<section aria-labelledby="peers-title">
  <h2 id="peers-title">
    On channel {twoDigits(snapshot.channel)}
    <span class="count">{here.length}<span class="sr-only">{here.length === 1 ? ' person' : ' people'}</span></span>
  </h2>
  {#if !snapshot.network}
    <p class="empty offline">{NO_NETWORK}</p>
  {/if}
  {#if here.length > 0}
    <ul class="here">
      {#each here as peer (peer.id)}
        {@const state = peerState(peer, snapshot.muteNearby)}
        {@const words = PEER_LINES[state]}
        <li class={state}>
          <span class="mark">{@render mark(state)}</span>
          <span class="who">
            <span class="name">{peer.name || peer.id}</span>
            <span
              class="line"
              title={state === 'nearby' ? 'You hear them through the air, so they aren’t played' : undefined}
            >
              {#if words.short}
                <span class="wide">{words.line}</span><span class="narrow">{words.short}</span>
              {:else}
                {words.line}
              {/if}
            </span>
          </span>
          <button
            class="mute"
            class:on={peer.muted}
            aria-pressed={peer.muted}
            aria-label={`Mute ${peer.name || peer.id}`}
            title={peer.muted ? 'Muted for you. Click to hear them again.' : 'Mute for you only'}
            onclick={() => setPeerMuted(peer.id, !peer.muted)}
          >
            {@render speaker(peer.muted)}
          </button>
        </li>
      {/each}
    </ul>
  {:else if snapshot.network}
    <p class="empty">
      {peers.length === 0
        ? 'Nobody else yet. Others on this network appear here by themselves.'
        : `Nobody else is on channel ${snapshot.channel} yet.`}
    </p>
  {/if}
</section>

{#if elsewhere.length > 0}
  <section aria-labelledby="others-title">
    <h2 id="others-title">Other channels</h2>
    <ul class="others">
      {#each elsewhere as peer (peer.id)}
        <li>
          <span class="name">{peer.name || peer.id}</span>
          <span class="tag mono">CH {twoDigits(peer.channel)}</span>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  h2 {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }

  .count {
    font-family: var(--font-mono);
    letter-spacing: 0;
  }

  .empty {
    margin: 0;
    color: var(--muted);
  }

  .offline {
    color: var(--caution);
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 0.125rem;
  }

  .here li {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.5rem 0.375rem 0.5rem 0.75rem;
    border-radius: 0.5rem;
  }

  .here li.talking {
    background: color-mix(in srgb, var(--receive) 14%, var(--graphite-800));
  }

  .mark {
    flex: none;
    display: grid;
    place-items: center;
    width: 1.25rem;
    height: 1.25rem;
    color: var(--muted);
  }

  svg {
    width: 100%;
    height: 100%;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  svg.filled {
    fill: currentColor;
    stroke: none;
  }

  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }

  .line {
    flex: none;
    font-size: 0.9375rem;
    color: var(--muted);
  }

  .talking :is(.mark, .line) {
    color: var(--receive);
  }

  .mismatch :is(.mark, .line) {
    color: var(--caution);
  }

  .wide {
    display: none;
  }

  @media (min-width: 48rem) {
    .who {
      flex-direction: column;
      align-items: flex-start;
      gap: 0;
    }

    .line {
      flex: initial;
    }

    .wide {
      display: inline;
    }

    .narrow {
      display: none;
    }
  }

  .mute {
    flex: none;
    display: grid;
    place-items: center;
    width: 2.25rem;
    height: 2.25rem;
    padding: 0.5rem;
    background: transparent;
    border-color: transparent;
    color: var(--muted);
  }

  .mute:hover {
    color: var(--text);
  }

  .mute.on {
    border-color: var(--line);
    color: var(--text);
  }

  .others li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding: 0.5rem 0.375rem 0.5rem 0.75rem;
    border-top: 1px solid var(--edge);
  }

  .tag {
    flex: none;
    padding: 0.125rem 0.5rem;
    border: 1px solid var(--line);
    border-radius: 0.375rem;
    font-size: 0.875rem;
    font-weight: 700;
  }
</style>
