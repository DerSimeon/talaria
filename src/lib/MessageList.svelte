<script lang="ts">
  import type { SvelteMap, SvelteSet } from "svelte/reactivity";
  import type { Account, Action, Line, List } from "./api";
  import { group, initials, label, tone, when } from "./format";
  import Icon from "./Icon.svelte";
  import { fit, look, QUICK, rowHeight, tip, type Quick } from "./look.svelte";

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

  const ROW = $derived(rowHeight());
  const HEAD = $derived(Math.round((38 * +look.size) / 15));
  const one = $derived(fit().rows === "one");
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
  /** With Shift, everything since the last one that was picked. */
  let last: number | null = null;
  function toggle(id: number, range: boolean) {
    const [a, b] = [last === null ? -1 : list.ids.indexOf(last), list.ids.indexOf(id)];
    if (range && a >= 0) for (const x of list.ids.slice(Math.min(a, b), Math.max(a, b) + 1)) picked.add(x);
    else if (picked.has(id)) picked.delete(id);
    else picked.add(id);
    last = id;
  }

  const DO: Record<Quick, (m: Line) => void> = {
    archive: (m) => act([m.id], "archive"),
    trash: (m) => trash([m.id]),
    read: (m) => act([m.id], m.seen ? "unread" : "read"),
    star: (m) => act([m.id], m.flagged ? "unstar" : "star"),
  };
  const nameOf = (q: Quick, m: Line) => (q === "read" ? (m.seen ? "Mark as unread" : "Mark as read") : q === "star" && m.flagged ? "Remove star" : QUICK[q].name);

  // ---- swiping, with a finger, a pen or a touchpad
  const FAR = 90;
  let swipe = $state<{ id: number; dx: number } | null>(null);
  const swiped = $derived(swipe && Math.abs(swipe.dx) > 4 ? (swipe.dx > 0 ? look.swipeRight : look.swipeLeft) : "none");
  let from: { id: number; x: number; y: number } | null = null;
  let quiet = 0;
  /** A swipe ends in a click, which must not open the message. */
  let swallow = false;
  const rowAt = (e: Event) => { const id = (e.target as Element).closest<HTMLElement>(".row")?.dataset.id; return id ? +id : null; };
  function move(id: number, dx: number) {
    const what = dx > 0 ? look.swipeRight : look.swipeLeft;
    swipe = { id, dx: what === "none" ? 0 : Math.max(-160, Math.min(160, dx)) };
  }
  function drop() {
    const [s, m] = [swipe, swipe && lines.get(swipe.id)];
    const what = swiped;
    [swipe, from] = [null, null];
    if (s && m && what !== "none" && Math.abs(s.dx) >= FAR) DO[what](m);
  }
  function down(e: PointerEvent) {
    const id = rowAt(e);
    swallow = false;
    from = e.pointerType !== "mouse" && id !== null ? { id, x: e.clientX, y: e.clientY } : null;
  }
  function drag(e: PointerEvent) {
    if (!from) return;
    const dx = e.clientX - from.x;
    if (!swipe) {
      if (Math.abs(dx) < 10 || Math.abs(dx) < Math.abs(e.clientY - from.y)) return;
      box.setPointerCapture(e.pointerId);
      swallow = true;
    }
    move(from.id, dx);
  }
  function wheel(e: WheelEvent) {
    if (e.shiftKey || e.ctrlKey || from || Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
    e.preventDefault();
    const id = swipe?.id ?? rowAt(e);
    if (id === null) return;
    move(id, (swipe?.dx ?? 0) - e.deltaX);
    clearTimeout(quiet);
    quiet = window.setTimeout(drop, 130);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class={["list", one && "one", !look.faces && "plain"]} style:--row="{ROW}px" bind:this={box} bind:clientHeight={height} onscroll={() => (top = box.scrollTop)}
  onpointerdown={down} onpointermove={drag} onpointerup={drop} onpointercancel={() => { swipe = from = null; }} onwheel={wheel} onclickcapture={(e) => { if (swallow) { e.stopPropagation(); swallow = false; } }}>
  <div class={["all", picked.size > 0 && "picking"]} style:height="{total + 80}px">
    {#each near.heads as h (h.name)}
      <h2 style:transform="translateY({h.top}px)">{h.name}</h2>
    {/each}
    {#if swipe && swiped !== "none"}
      {const y = $derived(near.rows.find((r) => r.id === swipe?.id)?.y ?? 0)}
      <div class={["under", swipe.dx < 0 && "left", Math.abs(swipe.dx) >= FAR && "far"]} style:transform="translateY({y}px)" aria-hidden="true"><Icon name={QUICK[swiped].icon} />{swiped === "read" ? (lines.get(swipe.id)?.seen ? "Unread" : "Read") : QUICK[swiped].name}</div>
    {/if}
    {#each near.rows as { id, y } (id)}
      {const m = $derived(lines.get(id))}
      <div class={["row", { unread: m && !m.seen, cur: id === current, sel: picked.has(id), moving: swipe?.id === id }]} data-id={id} style:transform="translateY({y}px)" style:translate={swipe?.id === id ? `${swipe.dx}px` : null}>
        {#if m}
          {const who = $derived(outgoing ? m.to || "No recipient" : label(m.from))}
          {const from = $derived(owner(m))}
          <button
            type="button" class="hit" tabindex={id === current ? 0 : -1} aria-current={id === current}
            aria-label="{m.seen ? '' : 'Unread. '}{outgoing ? 'To ' : ''}{who}: {m.subject || 'No subject'}. {when(m.date)}{m.count > 1 ? `. ${m.count} messages` : ''}{from ? `. ${from.name}` : ''}"
            onclick={() => open(id)}></button>
          <span class="face t{tone(who)}" aria-hidden="true">{initials(who)}</span>
          <button type="button" class="tick" role="checkbox" aria-checked={picked.has(id)} aria-label="Select {m.subject}" tabindex="-1" onclick={(e) => toggle(id, e.shiftKey)}><Icon name="check" /></button>
          <span class="who">{#if from && !one}<i class="dot c{from.color}" title={from.name}></i>{/if}<span>{who}</span>{#if m.count > 1}<small>{m.count}</small>{/if}</span>
          <time>{when(m.date)}</time>
          <span class="sub"><b>{m.subject || "No subject"}</b>{#if look.snip} {m.snippet}{/if}</span>
          <span class="end">
            {#if from && one}<span class="tag"><i class="dot c{from.color}"></i><span>{from.name}</span></span>{/if}
            {#if m.answered}<Icon name="reply" />{/if}
            {#if m.files}<Icon name="clip" />{/if}
            {#if m.flagged}<span class="star"><Icon name="star" /></span>{/if}
          </span>
          {#if look.hover.length}<span class="quick">
            {#each look.hover as q (q)}<button type="button" class="ib" title={tip(nameOf(q, m), QUICK[q].key)} aria-label={nameOf(q, m)} tabindex="-1" onclick={() => DO[q](m)}><Icon name={QUICK[q].icon} /></button>{/each}
          </span>{/if}
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .list { height: 100%; overflow: hidden auto; padding: 0 0.4rem; touch-action: pan-y; overscroll-behavior: contain; }
  .all { position: relative; }
  h2 { position: absolute; inset: 0 0 auto; height: 2.533rem; padding: 0.75rem 0.7rem 0; font-size: 0.93rem; line-height: 1.4; font-weight: 600; color: var(--dim); }
  h2, .row { transition: transform var(--slide) var(--ease); }
  .row { position: absolute; inset: 0 0 auto; height: var(--row); display: grid; grid-template: "f who time" 1.5rem "f sub end" 1.5rem / 2.3rem minmax(0, 1fr) auto; align-content: center; align-items: center; gap: 0 0.75rem; padding: 0 0.7rem; border-radius: var(--r); }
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
  /* One line per message where the list has the whole width. */
  .one .row { grid-template: "f who sub end time" / 1.9rem 11rem minmax(0, 1fr) auto 3.6rem; }
  .one .face { width: 1.9rem; height: 1.9rem; }
  .one .row:hover .end { visibility: hidden; }
  .one .quick { right: 4.6rem; bottom: auto; }
  .tag { display: inline-flex; align-items: center; gap: 0.4rem; max-width: 9rem; font-size: 0.93rem; }
  .tag span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .plain .face { display: none; }
  .plain .row { padding-left: 0.5rem; grid-template-columns: 1.25rem minmax(0, 1fr) auto; }
  .plain.one .row { grid-template-columns: 1.25rem 11rem minmax(0, 1fr) auto 3.6rem; }
  .row.moving { background: var(--bg); transition: none; z-index: 1; }
  .under { position: absolute; inset: 0 0 auto; height: var(--row); display: flex; align-items: center; gap: 0.6rem; padding: 0 1rem; border-radius: var(--r); background: var(--soft); color: var(--dim); font-weight: 600; }
  .under.left { flex-direction: row-reverse; }
  .under.far { background: var(--accent); color: var(--on); }
</style>
