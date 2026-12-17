<script lang="ts">
  import { meter } from './state'

  let { peak, label, segments = 16 }: { peak: number; label: string; segments?: number } = $props()

  const lit = $derived(Math.round(meter(peak) * segments))
  const all = $derived(Array.from({ length: segments }, (_, index) => index))
</script>

<span
  class="meter"
  role="meter"
  aria-label={label}
  aria-valuemin={0}
  aria-valuemax={segments}
  aria-valuenow={lit}
>
  {#each all as index (index)}
    <span class:on={index < lit}></span>
  {/each}
</span>

<style>
  .meter {
    display: flex;
    gap: 0.25rem;
    height: 0.375rem;
  }

  .meter span {
    flex: 1;
    border-radius: 1px;
    background: var(--line);
  }

  .meter .on {
    background: var(--lcd);
  }
</style>
