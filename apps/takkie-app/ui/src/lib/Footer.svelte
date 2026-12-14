<script lang="ts">
  import type { Snapshot } from './engine'
  import { inputLabel, outputLabel } from './state'
  import { setMuted, setVolume } from './store.svelte'

  let { snapshot }: { snapshot: Snapshot } = $props()

  const percent = $derived(Math.round(snapshot.volume * 100))
  const mic = $derived(inputLabel(snapshot))
  const speaker = $derived(outputLabel(snapshot))
</script>

{#snippet speakerIcon(muted: boolean)}
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M2 6h2.5L8 3v10L4.5 10H2Z" />
    {#if muted}
      <path d="M10.5 6l4 4M14.5 6l-4 4" />
    {:else}
      <path d="M10.5 5.5a3.5 3.5 0 0 1 0 5M12.5 3.5a6 6 0 0 1 0 9" />
    {/if}
  </svg>
{/snippet}

<footer class="bar">
  <dl class="devices">
    <div class="device mic">
      <dt>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <rect x="5.5" y="1.5" width="5" height="8" rx="2.5" />
          <path d="M3 7.5a5 5 0 0 0 10 0M8 12.5v2" />
        </svg>
        <span class="label">Mic</span>
      </dt>
      <dd class:off={!mic}>{mic ?? 'Not running'}</dd>
    </div>
    <div class="device speaker">
      <dt>
        {@render speakerIcon(false)}
        <span class="label">Speaker</span>
      </dt>
      <dd class:off={!speaker}>{speaker ?? 'Not running'}</dd>
    </div>
  </dl>

  <div class="controls">
    <label class="volume">
      <span class="label">Volume</span>
      <input
        type="range"
        min="0"
        max="200"
        step="10"
        value={percent}
        oninput={(event) => setVolume(event.currentTarget.valueAsNumber / 100)}
      />
      <output class="mono">{percent}%</output>
    </label>
    <button class="mute" aria-pressed={snapshot.muted} onclick={() => setMuted(!snapshot.muted)}>
      {@render speakerIcon(snapshot.muted)}
      Mute
    </button>
  </div>
</footer>

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem 2rem;
    padding: 0.75rem max(0.75rem, env(safe-area-inset-right))
      max(0.75rem, env(safe-area-inset-bottom)) max(0.75rem, env(safe-area-inset-left));
    border-top: 1px solid var(--line);
    background: var(--graphite-900);
  }

  .devices {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem 2rem;
    margin: 0;
    min-width: 0;
  }

  .device {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }

  dt {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    color: var(--muted);
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  dd.off {
    color: var(--caution);
  }

  .label {
    font-size: 0.8125rem;
  }

  svg {
    flex: none;
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .controls {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin-left: auto;
  }

  .volume {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    color: var(--muted);
  }

  .volume input {
    width: 9rem;
    min-height: 2rem;
    accent-color: var(--text);
  }

  output {
    min-width: 2.75rem;
    text-align: right;
    font-size: 0.875rem;
    font-variant-numeric: tabular-nums;
  }

  .mute {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2.75rem;
    padding: 0 1.5rem;
    font-weight: 600;
  }

  .mute[aria-pressed='true'] {
    border-color: var(--lcd);
    color: var(--lcd);
  }

  @media (min-width: 48rem) {
    .bar {
      padding: 0.875rem 1.875rem;
    }
  }

  @media (max-width: 47.99rem) {
    .controls {
      flex: 1 1 100%;
      flex-wrap: wrap;
      gap: 0.5rem 1rem;
      min-width: 0;
    }

    .volume {
      flex: 1 1 auto;
      min-width: 0;
    }

    .volume input {
      flex: 1;
      width: 5rem;
      min-width: 0;
    }
  }
</style>
