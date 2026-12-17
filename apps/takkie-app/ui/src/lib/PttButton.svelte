<script lang="ts">
  import type { Snapshot } from './engine'
  import { keyName } from './keys'
  import { blocked, buzz, keyTalks, talkKey } from './ptt'
  import { setTransmitting, talking } from './store.svelte'

  let { snapshot }: { snapshot: Snapshot } = $props()

  // What we asked for, so the key reacts before the next snapshot.
  let held = $state(false)
  const reason = $derived(blocked(snapshot))
  const key = $derived(talkKey(snapshot, held))
  const live = $derived(key.state === 'held' || key.state === 'latched')

  function talk(on: boolean) {
    if (on && reason) {
      return
    }
    if (on !== held) {
      held = on
      void setTransmitting(on)
      // Does nothing where there is no vibration motor.
      navigator.vibrate?.(buzz(on))
    }
  }

  function press(event: PointerEvent) {
    if (event.button !== 0) {
      return
    }
    // Keeps the release coming here even if the pointer slides off.
    ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
    talk(true)
  }

  function keydown(event: KeyboardEvent) {
    if (!keyTalks(event.code, talking.code, event.target as HTMLElement | null)) {
      return
    }
    event.preventDefault()
    if (!event.repeat) {
      talk(true)
    }
  }

  function keyup(event: KeyboardEvent) {
    if (event.code === talking.code && held) {
      event.preventDefault()
      talk(false)
    }
  }

  $effect(() => {
    if (reason && held) {
      talk(false)
    }
  })

  $effect(() => () => {
    if (held) {
      void setTransmitting(false)
    }
  })
</script>

<svelte:window onkeydown={keydown} onkeyup={keyup} onblur={() => talk(false)} />
<svelte:document
  onvisibilitychange={() => {
    if (document.hidden) {
      talk(false)
    }
  }}
/>

<button
  class="ptt {key.state}"
  disabled={key.state === 'blocked'}
  aria-pressed={live}
  onpointerdown={press}
  onpointerup={() => talk(false)}
  onpointercancel={() => talk(false)}
  onlostpointercapture={() => talk(false)}
  oncontextmenu={(event) => event.preventDefault()}
>
  <span class="plate">
    <span class="label">{key.label}</span>
    <span class="hint">
      {key.hint}{#if key.state === 'resting'}<span class="keyboard">{` here, or hold ${keyName(talking.code)}`}</span>{/if}
    </span>
  </span>
</button>

{#if snapshot.halfDuplex}
  <p class="note">
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="6.25" />
      <path d="M8 7.25v3.5M8 5v.25" />
    </svg>
    Half-duplex is on: your speaker is muted while you talk, like a real walkie-talkie.
  </p>
{/if}

<style>
  .ptt {
    --face: var(--graphite-700);
    --rib: var(--graphite-900);
    --ink: var(--text);
    --hint: var(--muted);
    width: 100%;
    min-height: 9rem;
    display: grid;
    place-items: center;
    padding: 0.75rem;
    border: 1px solid var(--edge);
    border-radius: 0.75rem;
    background: repeating-linear-gradient(
      var(--face) 0 calc(0.875rem - 2px),
      var(--rib) calc(0.875rem - 2px) 0.875rem
    );
    color: var(--ink);
    touch-action: none;
    user-select: none;
    -webkit-user-select: none;
    -webkit-touch-callout: none;
  }

  .ptt.held,
  .ptt.latched {
    --face: var(--signal);
    --rib: color-mix(in srgb, var(--signal) 72%, var(--graphite-900));
    --ink: var(--graphite-900);
    --hint: var(--graphite-900);
    border-color: var(--signal);
  }

  /* The global disabled fade would make the reason hard to read. */
  .ptt:disabled {
    --rib: var(--graphite-800);
    --ink: var(--muted);
    --hint: var(--text);
    opacity: 1;
    cursor: not-allowed;
  }

  .plate {
    display: grid;
    justify-items: center;
    gap: 0.25rem;
    padding: 0.75rem 2.5rem;
    background: var(--face);
    text-align: center;
  }

  .label {
    font-size: 2.25rem;
    line-height: 1.1;
  }

  .hint {
    font-size: 1rem;
    color: var(--hint);
  }

  .note {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin: 0.625rem 0 0;
    font-size: 0.875rem;
    color: var(--muted);
  }

  .note svg {
    flex: none;
    width: 1rem;
    height: 1rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linecap: round;
  }

  /* A phone has no Space key to hold, and the note is for the desktop. */
  @media (hover: none) and (pointer: coarse) {
    .keyboard,
    .note {
      display: none;
    }
  }

  /* A big target on a phone, but never so big the list above has no room. */
  @media (max-width: 47.99rem) {
    .ptt {
      min-height: clamp(7rem, 22dvh, 12rem);
    }

    .plate {
      padding: 0.75rem min(2.5rem, 6vw);
    }

    .label {
      font-size: min(2.25rem, 9vw);
    }
  }

  /* Landscape on a phone: leave room for the list above. */
  @media (max-height: 30rem) {
    .ptt {
      min-height: 4rem;
    }

    .label {
      font-size: 1.5rem;
    }
  }
</style>
