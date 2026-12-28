<script lang="ts">
  import { onMount } from "svelte";
  import { api, reason, type Account, type UpdateState } from "./api";
  import Icon from "./Icon.svelte";
  import { CHOICES, look, QUICK, reset, set, type Quick } from "./look.svelte";

  type Props = { accounts: Account[]; update: UpdateState | null; close: () => void; ask: (which: "keys" | "writing") => void; say: (text: string) => void };
  let { accounts, update, close, ask, say }: Props = $props();

  type Three = "accounts" | "folders" | "mail";
  type Bar = [x: number, y: number, w: number, h: number, c: "p" | "g" | "a", r?: number];
  const lines = (x: number, y: number, w: number, n: number): Bar[] => Array.from({ length: n }, (_, i) => [x, y + i * 7, w, 3, "g"]);
  const PICTURES: Record<Three, Record<string, Bar[]>> = {
    accounts: {
      rail: [[5, 12, 9, 9, "a", 3], [5, 25, 9, 9, "g", 3], [5, 38, 9, 9, "g", 3], [20, 12, 60, 42, "p", 3]],
      list: [[5, 13, 4, 4, "a", 2], [12, 13, 17, 4, "a"], [5, 23, 4, 4, "g", 2], [12, 23, 17, 4, "g"], [5, 33, 4, 4, "g", 2], [12, 33, 17, 4, "g"], [35, 12, 45, 42, "p", 3]],
      menu: [[5, 12, 75, 42, "p", 3], [5, 3, 22, 6, "a", 2], [5, 12, 30, 27, "g", 3], [9, 17, 18, 3, "p"], [9, 24, 18, 3, "p"], [9, 31, 18, 3, "p"]],
    },
    folders: {
      tabs: [[5, 12, 75, 42, "p", 3], [5, 4, 14, 4, "a"], [23, 4, 12, 4, "g"], [39, 4, 12, 4, "g"], [55, 4, 12, 4, "g"]],
      names: [[32, 5, 48, 49, "p", 3], [5, 8, 22, 4, "a"], ...lines(5, 17, 17, 4)],
      icons: [[19, 5, 61, 49, "p", 3], [6, 8, 7, 7, "a", 2], [6, 20, 7, 7, "g", 2], [6, 32, 7, 7, "g", 2], [6, 44, 7, 7, "g", 2]],
    },
    mail: {
      right: [[5, 5, 28, 49, "p", 3], [36, 5, 44, 49, "p", 3], [8, 10, 22, 6, "a"], ...lines(8, 21, 22, 4), ...lines(41, 12, 30, 4)],
      below: [[5, 5, 75, 21, "p", 3], [5, 29, 75, 25, "p", 3], [9, 9, 67, 4, "a"], ...lines(9, 16, 67, 1), ...lines(10, 35, 45, 2)],
      full: [[5, 5, 75, 49, "p", 3], [9, 10, 67, 4, "a"], ...lines(9, 18, 67, 5)],
    },
  };
  const COLORS = ["Blue", "Rust", "Teal", "Plum", "Olive", "Rose"];

  let undo = $state(10);
  let panel = $state<HTMLElement>();
  onMount(() => {
    api.prefs().then((p) => (undo = p.undo_secs), (e) => say(reason(e)));
    panel?.querySelector<HTMLElement>("input:checked")?.focus({ preventScroll: true });
  });
  function recolor(a: Account, color: number) {
    a.color = color;
    api.setColor(a.id, color).catch((e) => say(reason(e)));
  }
  const hover = (q: Quick, on: boolean) => set({ hover: (Object.keys(QUICK) as Quick[]).filter((x) => (x === q ? on : look.hover.includes(x))) });
  /** In reading order rather than with the default first. */
  const ordered = { density: ["compact", "regular", "roomy"], size: ["14", "15", "17", "19"] } as const;
</script>

{#snippet three(k: Three, title: string)}
  <fieldset class="three"><legend>{title}</legend>
    {#each CHOICES[k] as [v, name] (v)}
      <label><input type="radio" name={k} checked={look[k] === v} onchange={() => set({ [k]: v })} />
        <span><svg viewBox="0 0 85 59" aria-hidden="true">{#each PICTURES[k][v]! as [x, y, width, height, c, rx = 1.5]}<rect {x} {y} {width} {height} {rx} class={c} />{/each}</svg>{name}</span></label>
    {/each}
  </fieldset>
{/snippet}
{#snippet seg(k: "theme" | "motion" | "density" | "size", title: string)}
  <fieldset class="seg"><legend>{title}</legend>
    {#each k in ordered ? ordered[k as "size"].map((v) => CHOICES[k].find((c) => c[0] === v)!) : CHOICES[k] as [v, name] (v)}
      <label><input type="radio" name={k} checked={look[k] === v} onchange={() => set({ [k]: v })} /><span>{name}</span></label>
    {/each}
  </fieldset>
{/snippet}
{#snippet pick(k: "font" | "swipeLeft" | "swipeRight", title: string)}
  <label class="line"><span>{title}</span><select value={look[k]} onchange={(e) => set({ [k]: e.currentTarget.value })}>{#each CHOICES[k] as [v, name] (v)}<option value={v}>{name}</option>{/each}</select></label>
{/snippet}
{#snippet tick(k: "tint" | "faces" | "snip" | "notify", title: string, note = "")}
  <label class="tick"><input type="checkbox" checked={look[k]} onchange={(e) => set({ [k]: e.currentTarget.checked })} /><span>{title}{#if note}<small>{note}</small>{/if}</span></label>
{/snippet}

<aside bind:this={panel} aria-label="Customize">
  <header><h2>Customize</h2><button type="button" class="ib" title="Close (Esc)" aria-label="Close Customize" onclick={close}><Icon name="close" /></button></header>
  <div class="all">
    {@render three("accounts", "Accounts")}
    {@render three("folders", "Folders")}
    {@render three("mail", "Mail")}
    <hr />
    {@render seg("theme", "Theme")}
    <fieldset class="dots"><legend>Accent</legend>
      {#each CHOICES.accent as [v, name] (v)}<label title={name}><input type="radio" name="accent" aria-label={name} checked={look.accent === v} onchange={() => set({ accent: v })} /><i class="a-{v}"></i></label>{/each}
    </fieldset>
    {@render tick("tint", "Use each account’s colour", look.tint ? "The accent applies in All inboxes only." : "")}
    {#each accounts as a (a.id)}
      <fieldset class="dots"><legend>{a.name}</legend>
        {#each COLORS as name, c (c)}<label title={name}><input type="radio" name="color{a.id}" aria-label={name} checked={a.color === c} onchange={() => recolor(a, c)} /><i class="c{c}"></i></label>{/each}
      </fieldset>
    {/each}
    <hr />
    {@render seg("density", "Density")}
    {@render seg("size", "Text size")}
    {@render pick("font", "Font")}
    {@render tick("faces", "Sender initials")}
    {@render tick("snip", "Message preview in the list")}
    {@render seg("motion", "Motion")}
    <hr />
    <fieldset class="ticks"><legend>Buttons when pointing at a message</legend>
      {#each Object.entries(QUICK) as [q, { name }] (q)}<label class="tick"><input type="checkbox" checked={look.hover.includes(q as Quick)} onchange={(e) => hover(q as Quick, e.currentTarget.checked)} /><span>{name}</span></label>{/each}
    </fieldset>
    {@render pick("swipeRight", "Swipe right")}
    {@render pick("swipeLeft", "Swipe left")}
    <p>Swipe with a finger, a pen, or two fingers on a touchpad.</p>
    <hr />
    {@render tick("notify", "Notify me about new mail", "Only while Talaria is not the active window.")}
    <label class="line"><span>Undo send</span><select value={undo} onchange={(e) => { undo = +e.currentTarget.value; api.setPref("undo_secs", undo).catch((e) => say(reason(e))); }}>
      <option value={0}>Off</option>{#each [5, 10, 20, 30, 60] as s}<option value={s}>{s} seconds</option>{/each}</select></label>
    <div class="links">
      <button type="button" class="tb" onclick={() => ask("writing")}>Signatures…</button>
      <button type="button" class="tb" onclick={() => ask("keys")}>Keyboard shortcuts…</button>
    </div>
    <hr />
    <button type="button" class="tb" onclick={() => { reset(); say("Layout and appearance are back to their defaults."); }}>Reset layout and appearance</button>
    {#if update}<p>Talaria {update.version}{#if update.refused}. The last update was refused, because its signature is not valid. Talaria tries again later.{:else if update.ready}. Version {update.ready} is installed when you close Talaria.{/if}</p>{/if}
  </div>
</aside>

<style>
  aside { width: 21.5rem; margin-left: 0.5rem; overflow-y: auto; background: var(--sheet); border-radius: 10px; animation: enter 180ms var(--ease); }
  @keyframes enter { from { opacity: 0; transform: translateX(calc(24px * var(--rise))); } }
  header { position: sticky; top: 0; z-index: 2; display: flex; align-items: center; justify-content: space-between; padding: 0.45rem 0.5rem 0.45rem 1.1rem; background: var(--sheet); border-bottom: 1px solid var(--line); }
  h2 { font-size: 1.1rem; }
  .all { display: grid; gap: 1.1rem; padding: 1rem 1.1rem 1.3rem; }
  hr { width: 100%; margin: 0; border: 0; border-top: 1px solid var(--line); }
  p { color: var(--dim); font-size: 0.93rem; }
  fieldset { margin: 0; padding: 0; border: 0; }
  legend { width: 100%; padding: 0; margin-bottom: 0.4rem; font-weight: 600; }
  label { position: relative; }
  .three input, .seg input, .dots input { position: absolute; inset: 0; width: 100%; height: 100%; margin: 0; opacity: 0; cursor: pointer; }
  .three { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 0.5rem; }
  .three span { display: block; padding: 0.3rem; border: 1px solid var(--line); border-radius: var(--r); text-align: center; font-size: 0.93rem; }
  .three input:checked + span { font-weight: 650; border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
  svg { display: block; width: 100%; height: auto; margin-bottom: 0.25rem; border-radius: 5px; background: light-dark(#dfe0e3, #141517); }
  .p { fill: light-dark(#fff, #2f3136); }
  .g { fill: light-dark(#a3a7af, #6d717a); }
  .a { fill: var(--accent); }
  .seg { display: flex; flex-wrap: wrap; gap: 0.3rem; }
  .seg span { display: block; padding: 0.3rem 0.7rem; border: 1px solid var(--line); border-radius: var(--r); }
  .seg input:checked + span { background: var(--pick); border-color: var(--accent); font-weight: 600; }
  .dots { display: flex; gap: 0.55rem; }
  .dots i { display: block; width: 1.6rem; height: 1.6rem; border-radius: 50%; background: var(--me); }
  .dots input:checked + i { box-shadow: 0 0 0 2px var(--sheet), 0 0 0 4px var(--me); }
  input:focus-visible + :is(span, i) { outline: 2px solid var(--accent); outline-offset: 3px; }
  .line { display: flex; align-items: center; justify-content: space-between; gap: 1rem; }
  .line span { font-weight: 600; }
  select { height: 2.3rem; padding: 0 0.5rem; border: 1px solid light-dark(#85888f, #7b7f88); border-radius: var(--r); background: var(--bg); }
  .ticks { display: grid; gap: 0.35rem; }
  .links { display: flex; flex-wrap: wrap; gap: 0.5rem; }
  @media (max-width: 1000px) { aside { position: fixed; z-index: 15; top: 0.5rem; right: 0.5rem; bottom: 0.5rem; width: min(21.5rem, calc(100vw - 1rem)); box-shadow: 0 18px 60px #0006; } }
</style>
