<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { api, reason, type Account, type Action, type Box, type CoreEvent, type Draft, type Line, type List, type Refused, type Waiting } from "./lib/api";
  import Composer from "./lib/Composer.svelte";
  import { answer, fromMailto, initials, type ReplyMode } from "./lib/format";
  import Icon from "./lib/Icon.svelte";
  import MessageList from "./lib/MessageList.svelte";
  import Reader from "./lib/Reader.svelte";
  import Setup from "./lib/Setup.svelte";

  let accounts = $state<Account[] | null>(null);
  let account = $state(0);
  let boxes = $state.raw<Box[]>([]);
  let key = $state("inbox");
  let list = $state.raw<List>({ ids: [], dates: [] });
  let loaded = $state(false);
  const lines = new SvelteMap<number, Line>();
  const picked = new SvelteSet<number>();
  /** Moved or deleted here, not yet confirmed by the server. */
  const leaving = new Set<number>();
  let current = $state<number | null>(null);
  let open = $state(false);
  let waiting = $state.raw<Waiting[]>([]);
  let writing = $state<{ draft: Draft; note: string } | null>(null);
  let toast = $state("");
  let dialog = $state<"" | "keys" | "account" | "password" | "erase">("");
  let erasing = $state.raw<number[]>([]);
  let password = $state("");
  let refused = $state("");
  let busy = $state(false);
  let failed = $state("");

  let messages = $state<ReturnType<typeof MessageList>>();
  let composer = $state<ReturnType<typeof Composer>>();
  let modal = $state<HTMLDialogElement>();

  const me = $derived(accounts?.find((a) => a.id === account));
  const main = $derived(boxes.filter((b) => b.key === "starred" || (b.role && b.role !== "junk")));
  const more = $derived(boxes.filter((b) => !main.includes(b)));
  const moreOpen = $derived(more.find((b) => b.key === key));

  let toastTimer = 0;
  function say(text: string) {
    toast = text;
    clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => (toast = ""), 6000);
  }

  // ---- loading
  const visible = (l: List): List => {
    if (!leaving.size) return l;
    const keep = l.ids.map((id) => !leaving.has(id));
    return { ids: l.ids.filter((_, i) => keep[i]), dates: l.dates.filter((_, i) => keep[i]) };
  };
  async function loadAccounts() {
    accounts = await api.accounts();
    if (!accounts.some((a) => a.id === account)) account = accounts[0]?.id ?? 0;
  }
  let turn = 0;
  async function load(fresh: boolean) {
    if (!account) return;
    const mine = ++turn;
    if (fresh) loaded = false;
    const [b, l] = await Promise.all([api.boxes(account), api.list(account, key)]);
    if (mine !== turn) return;
    const old = list;
    boxes = b;
    list = visible(l);
    if (!fresh && lines.size) {
      const known = [...lines.keys()].slice(-300);
      const got = await api.rows(known);
      if (mine !== turn) return;
      const there = new Set(got.map((m) => m.id));
      for (const id of lines.keys()) if (!there.has(id)) lines.delete(id);
      for (const m of got) lines.set(m.id, m);
    }
    loaded = true;
    const now = new Set(list.ids);
    for (const id of picked) if (!now.has(id)) picked.delete(id);
    if (current === null || !now.has(current)) step(old);
  }
  /** Picks the message that took the place of the current one. */
  function step(old: List) {
    const at = current === null ? 0 : Math.max(0, old.ids.indexOf(current));
    current = list.ids[Math.min(at, list.ids.length - 1)] ?? null;
    if (current === null) open = false;
  }
  const asked = new Set<number>();
  async function need(ids: number[]) {
    const missing = ids.filter((id) => !lines.has(id) && !asked.has(id));
    if (!missing.length) return;
    missing.forEach((id) => asked.add(id));
    try {
      for (const m of await api.rows(missing)) lines.set(m.id, m);
    } finally {
      missing.forEach((id) => asked.delete(id));
    }
  }
  /** Sync reports every batch; redrawing a few times a second is enough. */
  let soon = 0;
  const changed = () => {
    soon ||= window.setTimeout(() => { soon = 0; load(false).catch((e) => say(reason(e))); }, 120);
  };
  const loadOutbox = async () => (waiting = await api.outbox());

  onMount(() => {
    const off = [
      listen<CoreEvent>("core", ({ payload: e }) => {
        if (e.type === "outbox") loadOutbox();
        else if (e.type === "changed") { if (e.account === account) changed(); }
        else { const a = accounts?.find((a) => a.id === e.account); if (a) a.status = e.status; }
      }),
      listen<string>("mailto", ({ payload }) => write(fromMailto(payload, account))),
    ];
    (async () => {
      await Promise.all(off);
      await loadAccounts();
      await Promise.all([load(true), loadOutbox()]);
      const kept = localStorage.getItem("draft");
      if (kept && account) writing = { draft: JSON.parse(kept), note: "Restored from before Talaria closed." };
    })().catch((e) => (failed = reason(e)));
    return () => off.forEach((o) => o.then((f) => f()));
  });

  // ---- moving around
  function show(k: string) {
    key = k;
    current = null;
    open = false;
    picked.clear();
    lines.clear();
    list = { ids: [], dates: [] };
    load(true).catch((e) => say(reason(e)));
  }
  function openMessage(id: number) {
    current = id;
    open = true;
  }
  function go(by: number) {
    const at = current === null ? -1 : list.ids.indexOf(current);
    const id = list.ids[Math.max(0, Math.min(list.ids.length - 1, at + by))];
    if (id === undefined) return;
    current = id;
    if (innerWidth > 1000) open = true;
    messages?.reveal(id, !open || innerWidth > 1000);
  }

  // ---- acting on messages
  const targets = () => (picked.size ? [...picked] : current === null ? [] : [current]);
  async function act(ids: number[], action: Action) {
    if (!ids.length) return;
    const moves = ["archive", "trash", "inbox", "erase"].includes(action);
    if (moves && action === key) return;
    if (moves) {
      const old = list;
      ids.forEach((id) => leaving.add(id));
      list = visible(list);
      if (current !== null && leaving.has(current)) { step(old); if (innerWidth <= 1000) open = false; }
      picked.clear();
    } else {
      const patch = { read: { seen: true }, unread: { seen: false }, star: { flagged: true }, unstar: { flagged: false } }[action as "read"];
      for (const id of ids) { const m = lines.get(id); if (m) lines.set(id, { ...m, ...patch }); }
    }
    try {
      await api.act(ids, action);
      if (moves) say(`${ids.length > 1 ? `${ids.length} messages` : "Message"} ${{ archive: "archived", trash: "moved to Trash", inbox: "moved to Inbox", erase: "deleted" }[action as "erase"]}.`);
    } catch (e) {
      say(reason(e));
    } finally {
      ids.forEach((id) => leaving.delete(id));
      changed();
    }
  }
  function trash(ids: number[]) {
    if (!ids.length) return;
    if (key !== "trash") return void act(ids, "trash");
    erasing = ids;
    ask("erase");
  }
  const toggleRead = (ids: number[]) => act(ids, ids.some((id) => lines.get(id)?.seen) ? "unread" : "read");
  const toggleStar = (ids: number[]) => act(ids, ids.every((id) => lines.get(id)?.flagged) ? "unstar" : "star");

  // ---- writing
  function write(draft: Draft, note = "") {
    if (writing) return say("Finish or close the message you are writing first.");
    writing = { draft, note };
  }
  const compose = () => write({ account, to: "", cc: "", bcc: "", subject: "", body: "", reply_to: null });
  async function reply(mode: ReplyMode) {
    if (current === null || !me) return;
    const id = current;
    try {
      const o = await api.origin(id);
      write(answer(mode, o, id, me), mode === "forward" && o.files ? "The attachments are not included. Talaria cannot forward them yet." : "");
    } catch (e) {
      say(reason(e));
    }
  }
  async function settle(w: Waiting, how: "resend" | "edit" | "drop") {
    try {
      if (how === "resend") { await api.resend(w.id); say("Message sent."); }
      else {
        if (how === "edit" && writing) return say("Finish or close the message you are writing first.");
        const draft = await api.takeBack(w.id);
        if (how === "edit") write(draft);
      }
    } catch (e) {
      say(reason(e));
    }
    loadOutbox();
  }

  // ---- account
  async function ask(which: typeof dialog) {
    [dialog, password, refused] = [which, "", ""];
    await tick();
    modal?.showModal();
  }
  async function changePassword(e: SubmitEvent) {
    e.preventDefault();
    [busy, refused] = [true, ""];
    try {
      await api.changePassword(account, password);
      modal?.close();
      api.refresh(account);
    } catch (e) {
      const r = e as Refused;
      refused = (r.incoming ?? r.outgoing)?.message ?? reason(e);
    } finally {
      busy = false;
    }
  }
  async function removeAccount() {
    busy = true;
    try {
      await api.removeAccount(account);
      modal?.close();
      localStorage.removeItem("draft");
      lines.clear();
      [current, open, key, list, boxes] = [null, false, "inbox", { ids: [], dates: [] }, []];
      await loadAccounts();
      await loadOutbox();
    } catch (e) {
      refused = reason(e);
    } finally {
      busy = false;
    }
  }
  async function added(id: number) {
    await loadAccounts();
    account = id;
    api.refresh(id);
    await load(true);
  }

  // ---- keyboard
  const KEYS = [
    ["J", "Next message"], ["K", "Previous message"], ["Enter", "Open message"], ["Esc", "Back, or close"], ["C", "Write a message"],
    ["R", "Reply"], ["A", "Reply all"], ["F", "Forward"], ["E", "Archive"], ["#", "Delete"], ["U", "Mark as read or unread"],
    ["S", "Star"], ["X", "Select"], ["F5", "Check for mail"], ["Ctrl Enter", "Send"], ["?", "Show this list"],
  ];
  function keydown(e: KeyboardEvent) {
    if (e.key === "F5" || (e.ctrlKey && e.key.toLowerCase() === "r")) {
      e.preventDefault(); // the webview would reload the whole app
      if (account) api.refresh(account);
      return;
    }
    if (dialog || !me) return;
    if (e.key === "Escape") {
      if (writing) composer?.leave();
      else if (picked.size) picked.clear();
      else if (innerWidth <= 1000 && open) { open = false; if (current !== null) messages?.reveal(current, true); }
      return;
    }
    if (writing || e.ctrlKey || e.altKey || e.metaKey || (e.target as HTMLElement).matches("input,textarea,select")) return;
    const run: Record<string, () => void> = {
      j: () => go(1), k: () => go(-1), ArrowDown: () => go(1), ArrowUp: () => go(-1), c: compose,
      r: () => reply("reply"), a: () => reply("all"), f: () => reply("forward"),
      e: () => act(targets(), "archive"), "#": () => trash(targets()), Delete: () => trash(targets()),
      u: () => toggleRead(targets()), s: () => toggleStar(targets()),
      x: () => { if (current !== null) picked.has(current) ? picked.delete(current) : picked.add(current); }, "?": () => ask("keys"),
    };
    const f = run[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (f) { e.preventDefault(); f(); }
  }
</script>

<svelte:window onkeydown={keydown} />

{#if failed}
  <div class="empty" role="alert"><h2>Talaria could not start</h2><p>{failed}</p></div>
{:else if accounts && !accounts.length}
  <Setup {added} />
{:else if me}
  <div class={["app", open && "open"]}>
    <div class="bar">
      <h1>{me.name}</h1>
      <nav class="tabs" aria-label="Folders">
        {#each main as b (b.key)}
          <button type="button" aria-current={b.key === key} onclick={() => show(b.key)}>{b.name}{#if b.count}<span class="n">{b.count}</span>{/if}</button>
        {/each}
      </nav>
      <button type="button" class={["more", moreOpen && "on"]} popovertarget="folders">{moreOpen?.name ?? "More"}<Icon name="down" /></button>
      <div id="folders" popover>
        {#each more as b (b.key)}
          <button type="button" aria-current={b.key === key} popovertarget="folders" popovertargetaction="hide" onclick={() => show(b.key)}>
            <Icon name={b.role ? "junk" : "folder"} />{b.name}{#if b.count}<span class="n">{b.count}</span>{/if}</button>
        {/each}
      </div>
      <span class="gap"></span>
      <span class="hint" role="status">{me.status.syncing ? "Checking for mail…" : ""}</span>
      <button type="button" class="ib" title="Check for mail (F5)" aria-label="Check for mail" disabled={me.status.syncing} onclick={() => api.refresh(account)}><Icon name="refresh" /></button>
      <button type="button" class="ib" title="Keyboard shortcuts (?)" aria-label="Keyboard shortcuts" onclick={() => ask("keys")}><Icon name="keys" /></button>
      <button type="button" class="ib" title="Account" aria-label="Account" onclick={() => ask("account")}><Icon name="user" /></button>
      <button type="button" class="tb main" title="Write a message (C)" onclick={compose}><Icon name="pen" />Write</button>
    </div>
    <nav class="rail" aria-label="Accounts">
      {#each accounts ?? [] as a (a.id)}
        {const unread = $derived(a.id === account ? (boxes.find((b) => b.key === "inbox")?.count ?? 0) : 0)}
        <button type="button" title={a.email} aria-current={a.id === account} onclick={() => { account = a.id; show("inbox"); }}>
          <span class="badge">{initials(a.name)[0]}</span>
          {#if a.status.fail?.kind === "auth"}<sup title="Sign in again">!</sup>{:else if unread}<sup>{unread > 99 ? "99+" : unread}</sup>{/if}
          <span class="name">{a.name}</span>
        </button>
      {/each}
    </nav>
    <div class="banners" role="status">
      {#each waiting as w (w.id)}
        <div class="banner">
          <span>{#if w.state === "uncertain"}<b>Delivery uncertain:</b> “{w.draft.subject || "No subject"}” to {w.draft.to}. {w.error} It may have arrived. Sending again could deliver it twice.
            {:else}<b>Not sent:</b> “{w.draft.subject || "No subject"}” to {w.draft.to}. {w.error}{/if}</span>
          <button type="button" class="tb" onclick={() => settle(w, "resend")}>Send again</button>
          <button type="button" class="tb" onclick={() => settle(w, "edit")}>Edit</button>
          <button type="button" class="tb" onclick={() => settle(w, "drop")}>{w.state === "uncertain" ? "It arrived" : "Discard"}</button>
        </div>
      {/each}
      {#if me.status.fail}
        <div class="banner">
          <span>{me.status.fail.message}{me.status.fail.kind === "offline" ? " Saved mail is still here." : ""}</span>
          {#if me.status.fail.kind === "auth"}<button type="button" class="tb" onclick={() => ask("password")}>Enter password</button>{/if}
          <button type="button" class="tb" onclick={() => api.refresh(account)}>Try again</button>
        </div>
      {/if}
    </div>
    <main>
      <section class="panel mid" aria-label="Messages">
        {#if list.ids.length}
          <MessageList bind:this={messages} {list} {lines} {picked} {current} outgoing={key === "sent" || key === "drafts"} {need} open={openMessage} {act} {trash} />
        {:else if !loaded || me.status.syncing}
          <div class="skel" role="status" aria-label="Loading mail">{#each { length: 7 } as _}<i></i>{/each}</div>
        {:else}
          <div class="empty"><h2>{key === "inbox" ? "Inbox is empty" : "Nothing here yet"}</h2><p>{key === "inbox" ? "Press F5 to check for new mail." : "Messages you move here will show up in this folder."}</p></div>
        {/if}
        {#if picked.size}
          <div class="bulk" role="toolbar" aria-label="Selected messages">
            <b>{picked.size} selected</b>
            <button type="button" class="ib" title="Archive" aria-label="Archive selected" onclick={() => act(targets(), "archive")}><Icon name="archive" /></button>
            <button type="button" class="ib" title="Delete" aria-label="Delete selected" onclick={() => trash(targets())}><Icon name="trash" /></button>
            <button type="button" class="ib" title="Read or unread" aria-label="Mark selected as read or unread" onclick={() => toggleRead(targets())}><Icon name="mail" /></button>
            <button type="button" class="ib" title="Star" aria-label="Star selected" onclick={() => toggleStar(targets())}><Icon name="star" /></button>
            <button type="button" class="ib" title="Clear selection" aria-label="Clear selection" onclick={() => picked.clear()}><Icon name="close" /></button>
          </div>
        {/if}
      </section>
      <section class="panel read" aria-label="Open message">
        {#if open && current !== null}
          <Reader id={current} line={lines.get(current)} {reply} {act} {trash} {say} back={() => { open = false; if (current !== null) messages?.reveal(current, true); }} />
        {:else}
          <div class="empty"><h2>No message open</h2><p>Pick one from the list, or press J and K to move through it.</p></div>
        {/if}
      </section>
    </main>
  </div>
  {#if writing}
    <Composer bind:this={composer} start={writing.draft} note={writing.note} accounts={accounts ?? []} close={() => (writing = null)} sent={say} />
  {/if}
{/if}

{#if dialog}
  <dialog bind:this={modal} onclose={() => (dialog = "")} aria-label={{ keys: "Keyboard shortcuts", account: "Account", password: "Enter password", erase: "Delete forever" }[dialog]}>
    {#if dialog === "keys"}
      <h2>Keyboard shortcuts</h2>
      <ul class="keys">{#each KEYS as [k, what]}<li>{what}<kbd>{k}</kbd></li>{/each}</ul>
      <div class="actions"><button type="button" class="tb" onclick={() => modal?.close()}>Close</button></div>
    {:else if dialog === "erase"}
      <h2>Delete {erasing.length > 1 ? `${erasing.length} messages` : "this message"} forever?</h2>
      <p>This cannot be undone.</p>
      <div class="actions">
        <button type="button" class="tb" onclick={() => modal?.close()}>Cancel</button>
        <button type="button" class="tb danger" onclick={() => { modal?.close(); act(erasing, "erase"); }}>Delete forever</button>
      </div>
    {:else if dialog === "account" && me}
      <h2>{me.name}</h2>
      <p>{me.email}</p>
      <p class="hint">Incoming: {me.incoming.host}:{me.incoming.port}<br />Outgoing: {me.outgoing.host}:{me.outgoing.port}</p>
      <p class="hint">Removing the account deletes its mail and password from this PC. Mail on the server stays.</p>
      {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
      <div class="actions">
        <button type="button" class="tb danger" disabled={busy} onclick={removeAccount}>Remove account</button>
        <span class="gap"></span>
        <button type="button" class="tb" onclick={() => ask("password")}>Change password</button>
        <button type="button" class="tb" onclick={() => modal?.close()}>Close</button>
      </div>
    {:else if dialog === "password" && me}
      <form onsubmit={changePassword}>
        <h2>Enter password</h2>
        <label class="field"><span>Password for {me.email}</span><input type="password" bind:value={password} required autocomplete="off" /></label>
        {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
        <div class="actions">
          <button type="button" class="tb" onclick={() => modal?.close()}>Cancel</button>
          <button class="tb main" disabled={busy}>{busy ? "Testing the connection…" : "Test and save"}</button>
        </div>
      </form>
    {/if}
  </dialog>
{/if}
<div class={["toast", toast && "up"]} role="status">{toast}</div>

<style>
  .app { height: 100%; display: grid; grid-template: auto auto minmax(0, 1fr) / auto minmax(0, 1fr); grid-template-areas: "bar bar" "rail banners" "rail main"; padding: 0 0.5rem 0.5rem; }
  .bar { grid-area: bar; display: flex; align-items: center; gap: 0.35rem; padding: 0.5rem 0.2rem; }
  h1 { max-width: 14rem; padding: 0 0.7rem 0 0.5rem; font-size: 1.12rem; font-weight: 650; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tabs { display: flex; gap: 0.1rem; overflow-x: auto; scrollbar-width: none; padding: 3px; }
  .tabs button, .more { display: flex; align-items: center; gap: 0.4rem; min-height: 2.3rem; padding: 0.2rem 0.75rem; border: 0; border-radius: var(--r); background: none; color: var(--dim); white-space: nowrap; flex: none; }
  .tabs button:hover, .more:hover { background: var(--hover); color: var(--ink); }
  .tabs button[aria-current="true"], .more.on { color: var(--ink); font-weight: 650; background: var(--bg); }
  .tabs .n { color: var(--accent); }
  .more { gap: 0.2rem; anchor-name: --more; }
  .more :global(.i) { width: 1.1rem; height: 1.1rem; }
  #folders { position-anchor: --more; inset: auto; top: anchor(bottom); left: anchor(left); margin: 0.3rem 0 0; width: 15rem; max-height: 60vh; overflow-y: auto; padding: 0.4rem; border: 1px solid var(--line); border-radius: 10px; background: var(--sheet); color: var(--ink); box-shadow: 0 16px 48px #0000003d; }
  #folders button { display: flex; align-items: center; gap: 0.7rem; width: 100%; padding: 0.45rem 0.7rem; border: 0; border-radius: var(--r); background: none; text-align: left; overflow-wrap: anywhere; }
  #folders button:hover { background: var(--hover); }
  #folders button[aria-current="true"] { background: var(--pick); font-weight: 650; }
  #folders .n { margin-left: auto; }
  .bar .hint { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bar .tb { margin-left: 0.4rem; flex: none; }
  .rail { grid-area: rail; display: flex; flex-direction: column; align-items: center; gap: 0.4rem; width: 4.7rem; margin-right: 0.5rem; padding: 4px; overflow-y: auto; scrollbar-width: none; }
  .rail button { position: relative; display: grid; justify-items: center; gap: 0.2rem; width: 100%; padding: 0.35rem 0; border: 0; border-radius: var(--r); background: none; color: var(--dim); font-size: 0.87rem; flex: none; }
  .badge { display: grid; place-items: center; width: 2.7rem; height: 2.7rem; margin: 4px; border-radius: 14px; font-weight: 650; font-size: 1.1rem; background: var(--me); color: light-dark(#fff, #15161a); }
  .name { max-width: 100%; line-height: 1.2; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; }
  .rail button[aria-current="true"] { color: var(--ink); font-weight: 650; }
  .rail button[aria-current="true"] .badge { box-shadow: 0 0 0 2px var(--tone), 0 0 0 4px var(--me); }
  sup { position: absolute; top: 0.1rem; right: 0.35rem; min-width: 1.35rem; height: 1.35rem; padding: 0 0.3rem; border-radius: 9px; background: var(--ink); color: var(--bg); box-shadow: 0 0 0 2px var(--tone); font-size: 0.87rem; line-height: 1.35rem; font-weight: 650; text-align: center; }
  .banners { grid-area: banners; }
  .banner { display: flex; flex-wrap: wrap; align-items: center; gap: 0.4rem 0.6rem; margin-bottom: 0.5rem; padding: 0.5rem 0.6rem 0.5rem 1rem; border-radius: var(--r); background: var(--warn); color: var(--warnink); }
  .banner span { flex: 1 1 16rem; overflow-wrap: anywhere; }
  .banner .tb { border-color: currentColor; }
  main { grid-area: main; display: grid; gap: 0.5rem; grid-template: minmax(0, 1fr) / minmax(18rem, 25rem) minmax(0, 1fr); }
  .panel { position: relative; overflow: hidden; background: var(--bg); border-radius: 10px; }
  .bulk { position: absolute; left: 50%; bottom: 0.7rem; translate: -50%; display: flex; align-items: center; gap: 0.1rem; width: max-content; max-width: calc(100% - 1rem); padding: 0.3rem 0.4rem 0.3rem 1rem; border-radius: var(--r); background: var(--pop); color: var(--popink); --hover: color-mix(in srgb, var(--popink) 20%, transparent); --accent: var(--popink); }
  .bulk b { margin-right: 0.5rem; white-space: nowrap; }
  .skel { display: grid; gap: 0.9rem; padding: 1rem; }
  .skel i { height: 2.6rem; border-radius: var(--r); background: var(--hover); animation: pulse 1.2s ease-in-out infinite alternate; }
  @keyframes pulse { to { opacity: 0.45; } }
  .keys { display: grid; grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr)); gap: 0.2rem 2rem; }
  .keys li { display: flex; justify-content: space-between; align-items: center; gap: 1rem; padding: 0.25rem 0; }
  kbd { min-width: 1.7rem; padding: 0.05rem 0.4rem; border: 1px solid var(--line); border-radius: 4px; text-align: center; font: inherit; white-space: nowrap; }
  dialog p + p { margin-top: 0.7rem; }
  dialog .bad { margin-top: 0.7rem; }
  .toast { position: fixed; left: 50%; bottom: 1.2rem; z-index: 30; max-width: calc(100vw - 32px); padding: 0.75rem 1.2rem; border-radius: var(--r); background: var(--pop); color: var(--popink); box-shadow: 0 10px 30px #0004; opacity: 0; transform: translate(-50%, 12px); transition: opacity 160ms, transform 160ms var(--ease); pointer-events: none; overflow-wrap: anywhere; }
  .toast.up { opacity: 1; transform: translate(-50%, 0); }
  @media (max-width: 1000px) {
    main { grid-template-columns: minmax(0, 1fr); }
    .panel { grid-area: 1 / 1; }
    .read { visibility: hidden; }
    .open .read { visibility: visible; }
    .open .mid { visibility: hidden; }
    .bar .hint { display: none; }
  }
  @media (max-width: 760px) {
    .bar { flex-wrap: wrap; }
    .tabs { order: 1; flex: 1 1 calc(100% - 8rem); }
    .more { order: 1; }
  }
</style>
