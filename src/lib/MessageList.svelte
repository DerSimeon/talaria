<script lang="ts">
  import type { SvelteMap, SvelteSet } from "svelte/reactivity";
  import type { Account, Action, Line, List } from "./api";
  import { group, initials, label, tone, when } from "./format";
  import Icon from "./Icon.svelte";

  type Props = {
    list: List;
    lines: SvelteMap<number, Line>;
    picked: SvelteSet<number>;
    current: number | null;
    /** Sent and Drafts show who a message goes to. */
    outgoing: boolean;
    /** The account to mark a message with, when several are listed together. */
    owner: (m: Line) => Account | undefined;
    need: (ids: number[]) => void;
    open: (id: number) => void;
    act: (ids: number[], action: Action) => void;
    trash: (ids: number[]) => void;
  };
  let { list, lines, picked, current, outgoing, owner, need, open, act, trash }: Props = $props();

  const ROW = 58;
  const HEAD = 38;
  let top = $state(0);
  let height = $state(600);
  let box: HTMLElement;

  type Section = { name: string; start: number; end: number; top: number };
  // Dates are sorted, so the calendar is only asked once per day, not once per message.
  const sections = $derived.by(() => {
    const out: Section[] = [];
    let dayStart = Infinity;
    list.dates.forEach((date, i) => {
      if (date >= dayStart) return;
      const d = new Date(date * 1000);
      dayStart = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() / 1000;
      const name = group(date);
      const last = out.at(-1);
      if (last?.name === name) return;
      if (last) last.end = i;
      out.push({ name, start: i, end: list.ids.length, top: i * ROW + out.length * HEAD });
    });
    return out;
  });
  const total = $derived(list.ids.length * ROW + sections.length * HEAD);

  // Only what is near the window exists as elements.
  const near = $derived.by(() => {
    const from = top - 400;
    const to = top + height + 400;
    const heads: Section[] = [];
    const rows: { id: number; y: number }[] = [];
    for (const s of sections) {
      const first = s.top + HEAD;
      if (first + (s.end - s.start) * ROW < from) continue;
      if (s.top > to) break;
      heads.push(s);
      const a = s.start + Math.max(0, Math.floor((from - first) / ROW));
      const b = Math.min(s.end, s.start + Math.max(0, Math.ceil((to - first) / ROW)));
      for (let i = a; i < b; i++) rows.push({ id: list.ids[i]!, y: first + (i - s.start) * ROW });
    }
    return { heads, rows };
  });
  $effect(() => need(near.rows.map((r) => r.id)));

  export function reveal(id: number, focus: boolean) {
    const i = list.ids.indexOf(id);
    const s = sections.findLast((s) => s.start <= i);
    if (!s) return;
    const y = s.top + HEAD + (i - s.start) * ROW;
    if (y - HEAD < box.scrollTop) box.scrollTop = y - HEAD;
    else if (y + ROW + 8 > box.scrollTop + height) box.scrollTop = y + ROW + 8 - height;
    if (focus) requestAnimationFrame(() => box.querySelector<HTMLElement>(`[data-id="${id}"] .hit`)?.focus({ preventScroll: true }));
  }
  const toggle = (id: number) => void (picked.has(id) ? picked.delete(id) : picked.add(id));
</script>

<div class="list" bind:this={box} bind:clientHeight={height} onscroll={() => (top = box.scrollTop)}>
  <div class={["all", picked.size > 0 && "picking"]} style:height="{total + 80}px">
    {#each near.heads as h (h.name)}
      <h2 style:transform="translateY({h.top}px)">{h.name}</h2>
    {/each}
    {#each near.rows as { id, y } (id)}
      {const m = $derived(lines.get(id))}
      <div class={["row", { unread: m && !m.seen, cur: id === current, sel: picked.has(id) }]} data-id={id} style:transform="translateY({y}px)">
        {#if m}
          {const who = $derived(outgoing ? m.to || "No recipient" : label(m.from))}
          {const from = $derived(owner(m))}
          <button
            type="button" class="hit" tabindex={id === current ? 0 : -1} aria-current={id === current}
            aria-label="{m.seen ? '' : 'Unread. '}{outgoing ? 'To ' : ''}{who}: {m.subject || 'No subject'}. {when(m.date)}{m.count > 1 ? `. ${m.count} messages` : ''}{from ? `. ${from.name}` : ''}"
            onclick={() => open(id)}></button>
          <span class="face t{tone(who)}" aria-hidden="true">{initials(who)}</span>
          <button type="button" class="tick" role="checkbox" aria-checked={picked.has(id)} aria-label="Select {m.subject}" tabindex="-1" onclick={() => toggle(id)}><Icon name="check" /></button>
          <span class="who">{#if from}<i class="dot c{from.color}" title={from.name}></i>{/if}<span>{who}</span>{#if m.count > 1}<small>{m.count}</small>{/if}</span>
          <time>{when(m.date)}</time>
          <span class="sub"><b>{m.subject || "No subject"}</b> {m.snippet}</span>
          <span class="end">
            {#if m.answered}<Icon name="reply" />{/if}
            {#if m.files}<Icon name="clip" />{/if}
            {#if m.flagged}<span class="star"><Icon name="star" /></span>{/if}
          </span>
          <span class="quick">
            <button type="button" class="ib" title="Archive (E)" aria-label="Archive" tabindex="-1" onclick={() => act([id], "archive")}><Icon name="archive" /></button>
            <button type="button" class="ib" title="Delete (#)" aria-label="Delete" tabindex="-1" onclick={() => trash([id])}><Icon name="trash" /></button>
            <button type="button" class="ib" title="{m.seen ? 'Mark as unread' : 'Mark as read'} (U)" aria-label={m.seen ? "Mark as unread" : "Mark as read"} tabindex="-1" onclick={() => act([id], m.seen ? "unread" : "read")}><Icon name="mail" /></button>
          </span>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .list { height: 100%; overflow-y: auto; padding: 0 0.4rem; }
  .all { position: relative; }
  h2 { position: absolute; inset: 0 0 auto; height: 38px; padding: 0.75rem 0.7rem 0; font-size: 0.93rem; line-height: 1.4; font-weight: 600; color: var(--dim); }
  h2, .row { transition: transform 180ms var(--ease); }
  .row { position: absolute; inset: 0 0 auto; height: 58px; display: grid; grid-template: "f who time" 1.5rem "f sub end" 1.5rem / 2.3rem minmax(0, 1fr) auto; align-content: center; align-items: center; gap: 0 0.75rem; padding: 0 0.7rem; border-radius: var(--r); }
  .row:hover { background: var(--hover); }
  .row.cur, .row.sel { background: var(--pick); }
  .row > :not(.hit) { pointer-events: none; }
  .hit { position: absolute; inset: 0; border: 0; background: none; border-radius: inherit; }
  .hit:focus-visible { outline-offset: -3px; }
  .face, .tick { grid-area: f; }
  .tick { display: grid; place-items: center; justify-self: center; width: 1.25rem; height: 1.25rem; padding: 0; border: 1.5px solid currentColor; border-radius: 4px; background: var(--bg); opacity: 0; }
  .row .tick, .row:hover .quick button { pointer-events: auto; }
  .tick :global(.i) { width: 0.9rem; height: 0.9rem; stroke-width: 3; opacity: 0; }
  .tick[aria-checked="true"] { background: var(--accent); border-color: var(--accent); color: var(--on); }
  .tick[aria-checked="true"] :global(.i) { opacity: 1; }
  .row:hover .tick, .picking .tick { opacity: 1; }
  .row:hover .face, .picking .face { opacity: 0; }
  .who { grid-area: who; display: flex; align-items: center; gap: 0.45rem; }
  .who small { flex: none; color: var(--dim); font-size: 0.93rem; font-weight: 550; font-variant-numeric: tabular-nums; }
  .sub { grid-area: sub; color: var(--dim); }
  .who span, .sub { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub b { font-weight: 450; color: var(--ink); margin-right: 0.4rem; }
  time { grid-area: time; text-align: right; color: var(--dim); font-size: 0.93rem; font-variant-numeric: tabular-nums; }
  .end { grid-area: end; display: flex; gap: 0.3rem; justify-self: end; color: var(--dim); }
  .end :global(.i) { width: 1rem; height: 1rem; }
  .star :global(.i) { fill: var(--accent); stroke: var(--accent); }
  .star { display: flex; }
  .unread .who, .unread .sub b { font-weight: 680; }
  .unread time { color: var(--accent); font-weight: 650; }
  .quick { position: absolute; right: 0.4rem; bottom: 0.25rem; display: flex; opacity: 0; background: var(--sheet); border-radius: var(--r); box-shadow: 0 0 0 1px var(--line); }
  .row:hover .quick { opacity: 1; }
  .quick .ib { width: 2.1rem; height: 1.9rem; }
</style>
