<script lang="ts">
  import { keyOf, look, set, setKey, SHORTCUTS, usable, type Shortcut } from "./look.svelte";

  let { close }: { close: () => void } = $props();
  const FIXED = [["↑ ↓", "Move through the list"], ["Enter", "Open message"], ["Esc", "Back, or close"], ["Shift click", "Select a range"], ["Ctrl 1–9", "Switch account"], ["F5", "Check for mail"], ["Ctrl Enter", "Send"], ["Ctrl Z", "Undo sending"]];
  let taking = $state<Shortcut | null>(null);
  let note = $state("");
  function take(e: KeyboardEvent, s: Shortcut) {
    if (taking !== s || ["Tab", "Shift"].includes(e.key)) return;
    e.preventDefault();
    e.stopPropagation();
    const key = e.key.toLowerCase();
    if (e.key === "Escape") note = "";
    else if (e.ctrlKey || e.altKey || e.metaKey || !usable(key)) return void (note = "Use a single letter, digit or sign.");
    else {
      const other = (Object.keys(SHORTCUTS) as Shortcut[]).find((x) => x !== s && keyOf(x) === key);
      note = other ? `“${SHORTCUTS[other][1]}” now has ${keyOf(s).toUpperCase()}.` : "";
      setKey(s, key);
    }
    taking = null;
  }
</script>

<h2>Keyboard shortcuts</h2>
<p class="hint">Click a key to change it.</p>
<ul>
  {#each Object.entries(SHORTCUTS) as [s, [, what]] (s)}
    <li>{what}<button type="button" class={["key", taking === s && "taking"]} aria-label="{what}: {taking === s ? 'press a key' : keyOf(s as Shortcut).toUpperCase()}"
      onclick={() => { taking = s as Shortcut; note = ""; }} onblur={() => (taking = null)} onkeydown={(e) => take(e, s as Shortcut)}>{taking === s ? "Press a key" : keyOf(s as Shortcut).toUpperCase()}</button></li>
  {/each}
  {#each FIXED as [k, what]}<li>{what}<kbd>{k}</kbd></li>{/each}
</ul>
<p class="hint" role="status">{note}</p>
<div class="actions">
  {#if Object.keys(look.keys).length}<button type="button" class="tb" onclick={() => { set({ keys: {} }); note = "All shortcuts are back to their defaults."; }}>Reset shortcuts</button><span class="gap"></span>{/if}
  <button type="button" class="tb" onclick={close}>Close</button>
</div>

<style>
  h2 { font-size: 1.15rem; margin-bottom: 0.2rem; }
  ul { display: grid; grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr)); gap: 0.1rem 2rem; margin: 0.7rem 0; }
  li { display: flex; justify-content: space-between; align-items: center; gap: 1rem; min-height: 2rem; }
  .key { min-width: 1.9rem; padding: 0.05rem 0.5rem; border: 1px solid light-dark(#85888f, #7b7f88); border-radius: 4px; background: none; white-space: nowrap; }
  .key:hover { background: var(--hover); }
  .taking { border-color: var(--accent); background: var(--pick); }
</style>
