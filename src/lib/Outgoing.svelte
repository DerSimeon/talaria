<script lang="ts">
  import type { Waiting } from "./api";
  import { leave } from "./look.svelte";

  type Props = { waiting: Waiting[]; parts: Record<number, number>; undo: (w: Waiting) => void };
  let { waiting, parts, undo }: Props = $props();

  let now = $state(Date.now());
  const held = $derived(waiting.some((w) => w.state === "held"));
  $effect(() => {
    if (!held) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 250);
    return () => clearInterval(timer);
  });
  const left = (w: Waiting) => Math.max(0, Math.ceil((w.due - now) / 1000));
</script>

{#each waiting as w (w.id)}
  <div class="out" out:leave>
    {#if w.state === "held"}
      <!-- Read out once. A countdown that speaks every second would drown everything else. -->
      <span class="sr" role="status">Message is about to be sent. Press Ctrl Z to undo.</span>
      <span class="what" aria-hidden="true">Sending “{w.subject || "No subject"}” in <b>{left(w)}</b> s</span>
      <button type="button" class="tb" title="Undo (Ctrl Z)" onclick={() => undo(w)}>Undo</button>
      <i class="run" style:animation-duration="{Math.max(0, w.due - Date.now())}ms"></i>
    {:else}
      <span class="what" role="status">Sending “{w.subject || "No subject"}”…</span>
      <i style:transform="scaleX({parts[w.id] ?? 0})"></i>
    {/if}
  </div>
{/each}

<style>
  .out { position: relative; display: flex; align-items: center; gap: 1rem; max-width: 100%; min-height: 3.1rem; padding: 0.4rem 0.5rem 0.4rem 1.2rem; border-radius: var(--r); background: var(--pop); color: var(--popink); box-shadow: 0 10px 30px #0004; overflow: hidden; pointer-events: auto; animation: rise 180ms var(--ease); }
  .what { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; padding-right: 0.7rem; }
  b { display: inline-block; min-width: 1.3em; text-align: right; font-variant-numeric: tabular-nums; }
  .tb { border-color: color-mix(in srgb, var(--popink) 40%, transparent); flex: none; --accent: var(--popink); --hover: color-mix(in srgb, var(--popink) 18%, transparent); }
  i { position: absolute; inset: auto 0 0; height: 3px; background: var(--popink); transform-origin: left; transition: transform 200ms linear; }
  @keyframes rise { from { opacity: 0; transform: translateY(calc(12px * var(--rise))); } }
  .run { animation: run linear both; }
  @keyframes run { to { transform: scaleX(0); } }
  @media (prefers-reduced-motion: reduce) { .run { display: none; } }
  :global([data-motion="off"]) .run { display: none; }
</style>
