<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { onMount, tick } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { api, reason, type Account, type UpdateState, type Action, type Box, type CoreEvent, type Draft, type Line, type List, type Profile, type Provider, type QuoteOf, type Refused, type Waiting, type Writing } from "./lib/api";
  import Accounts from "./lib/Accounts.svelte";
  import Composer from "./lib/Composer.svelte";
  import Customize from "./lib/Customize.svelte";
  import Folders, { folderIcon } from "./lib/Folders.svelte";
  import { answer, blank, fromMailto, type ReplyMode } from "./lib/format";
  import Icon from "./lib/Icon.svelte";
  import Import from "./lib/Import.svelte";
  import Keys from "./lib/Keys.svelte";
  import { fit, keyOf, look, shortcutFor, tip, type Shortcut } from "./lib/look.svelte";
  import { passKeys } from "./lib/frame";
  import MessageList from "./lib/MessageList.svelte";
  import Outgoing from "./lib/Outgoing.svelte";
  import Reader from "./lib/Reader.svelte";
  import Setup from "./lib/Setup.svelte";
  import Signatures from "./lib/Signatures.svelte";

  let accounts = $state<Account[] | null>(null);
  /** 0 stands for all accounts together. */
  let account = $state(0);
  let unread = $state.raw(new Map<number, number>());
  /** What the search box says, and what the list shows results for. */
  let q = $state("");
  let term = $state("");
  let boxes = $state.raw<Box[]>([]);
  let key = $state("inbox");
  let list = $state.raw<List>({ ids: [], dates: [], threads: [] });
  let loaded = $state(false);
  const lines = new SvelteMap<number, Line>();
  const picked = new SvelteSet<number>();
  /** Moved or deleted here, not yet confirmed by the server. */
  const leaving = new Set<number>();
  let current = $state<number | null>(null);
  let open = $state(false);
  /** The unfolded message of the open conversation. */
  let reading = $state(0);
  let version = $state(0);
  let adding = $state(false);
  let profile = $state.raw<Profile | null>(null);
  /** What is being dragged over the window. */
  let over = $state<"" | "profile" | "files">("");
  let providers = $state.raw<Provider[]>([]);
  /** The account a dialog is about. */
  let about = $state(0);
  let waiting = $state.raw<Waiting[]>([]);
  /** How much of each message has been handed over. */
  let parts = $state<Record<number, number>>({});
  let writing = $state.raw<{ start: Writing; note: string; fresh: boolean } | null>(null);
  /** Messages that were waiting when Talaria stopped and are drafts now. */
  let restored = $state(0);
  let update = $state.raw<UpdateState | null>(null);
  /** The bar was closed. The update still installs when Talaria closes. */
  let later = $state(false);
  let left = $state({ held: 0, going: 0 });
  let toast = $state("");
  let dialog = $state<"" | "keys" | "account" | "password" | "remove" | "erase" | "writing" | "quit" | "news">("");
  let erasing = $state.raw<number[]>([]);
  let password = $state("");
  let refused = $state("");
  let busy = $state(false);
  let failed = $state("");
  let customizing = $state(false);

  let messages = $state<ReturnType<typeof MessageList>>();
  let composer = $state<ReturnType<typeof Composer>>();
  let modal = $state<HTMLDialogElement>();
  let box = $state<HTMLInputElement>();

  const find = (id: number | undefined) => accounts?.find((a) => a.id === id);
  const me = $derived(find(account));
  const several = $derived((accounts?.length ?? 0) > 1);
  const scope = $derived(me ? [me] : (accounts ?? []));
  const syncing = $derived(scope.some((a) => a.status.syncing));
  const offline = $derived(scope.filter((a) => a.status.fail?.kind === "offline"));
  const broken = $derived(scope.filter((a) => a.status.fail && a.status.fail.kind !== "offline"));
  /** Search lists single messages; everywhere else a line is a conversation. */
  const searching = $derived(term !== "");
  const thread = $derived(current === null ? 0 : (list.threads[list.ids.indexOf(current)] ?? 0));
  const who = $derived(find(about));
  const now = $derived(fit());
  /** One panel shows either the list or the message. */
  const single = $derived(now.mail === "full");
  // On the root element, so that the composer and dialogs follow too.
  $effect.pre(() => {
    const root = document.documentElement;
    root.className = me && look.tint ? `c${me.color}` : `a-${look.accent}`;
    root.style.colorScheme = look.theme === "system" ? "" : look.theme;
    root.style.fontSize = `${look.size}px`;
    Object.assign(root.dataset, { font: look.font, motion: look.motion });
  });
  // The title bar belongs to Windows.
  $effect(() => void getCurrentWindow().setTheme(look.theme === "system" ? null : look.theme));
  $effect(() => { if (single) open = false; });
  const main = $derived(boxes.filter((b) => b.key === "starred" || (b.role && b.role !== "junk")));
  const undecided = $derived(waiting.filter((w) => w.state === "failed" || w.state === "uncertain"));
  const outgoing = $derived(waiting.filter((w) => !undecided.includes(w)));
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
    return { ids: l.ids.filter((_, i) => keep[i]), dates: l.dates.filter((_, i) => keep[i]), threads: l.threads.filter((_, i) => keep[i]) };
  };
  async function loadAccounts() {
    accounts = await api.accounts();
    if (!me || !several) account = several ? 0 : (accounts[0]?.id ?? 0);
  }
  const loadUnread = async () => (unread = new Map(await api.unread()));
  let turn = 0;
  async function load(fresh: boolean) {
    if (!accounts?.length) return;
    const mine = ++turn;
    if (fresh) loaded = false;
    const [b, l] = await Promise.all([api.boxes(account), term ? api.search(account, key, term) : api.list(account, key)]);
    if (mine !== turn) return;
    const old = list;
    boxes = b;
    list = visible(l);
    const now = new Set(list.ids);
    // Before anything is awaited, or the open conversation would seem to be gone for a moment.
    // A new reply takes the place of its conversation in the list; whatever pointed there follows.
    const follow = (id: number) => (searching ? -1 : list.threads.indexOf(old.threads[old.ids.indexOf(id)] ?? -1));
    for (const id of picked) if (!now.has(id)) { picked.delete(id); const at = follow(id); if (at >= 0) picked.add(list.ids[at]!); }
    if (current !== null && !now.has(current)) { const at = follow(current); if (at >= 0) current = list.ids[at]!; }
    if (current === null || !now.has(current)) step(old);
    if (!fresh && lines.size) {
      const known = [...lines.keys()].slice(-300);
      const got = await api.rows(known, !searching);
      if (mine !== turn) return;
      const there = new Set(got.map((m) => m.id));
      for (const id of lines.keys()) if (!there.has(id)) lines.delete(id);
      for (const m of got) lines.set(m.id, m);
    }
    loaded = true;
    version++;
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
    const whole = !searching;
    try {
      const got = await api.rows(missing, whole);
      if (whole === !searching) for (const m of got) lines.set(m.id, m);
    } finally {
      missing.forEach((id) => asked.delete(id));
    }
  }
  /** Sync reports every batch; redrawing a few times a second is enough. */
  let soon = 0;
  const changed = () => {
    soon ||= window.setTimeout(() => { soon = 0; Promise.all([load(false), loadUnread()]).catch((e) => say(reason(e))); }, 120);
  };
  let typing = 0;
  function seek(wait = 100) {
    clearTimeout(typing);
    typing = window.setTimeout(() => {
      if (term === q.trim()) return;
      if (!term !== !q.trim()) { lines.clear(); picked.clear(); list = { ids: [], dates: [], threads: [] }; }
      [term, current, open] = [q.trim(), null, false];
      load(false).catch((e) => say(reason(e)));
    }, wait);
  }
  function clearSearch() {
    q = "";
    seek(0);
  }
  const loadOutbox = async () => (waiting = await api.outbox());

  onMount(() => {
    const off = [
      listen<CoreEvent>("core", ({ payload: e }) => {
        if (e.type === "outbox") loadOutbox().catch((e) => say(reason(e)));
        else if (e.type === "sent") say("Message sent.");
        else if (e.type === "progress") parts[e.id] = e.part;
        else if (e.type === "files" || e.type === "attaching") return; // the composer listens itself
        else if (e.type === "changed") { if (!account || e.account === account) changed(); else loadUnread(); }
        else { const a = find(e.account); if (a) a.status = e.status; }
      }),
      listen<typeof over>("over", ({ payload }) => (over = payload)),
      listen<Profile>("profile", ({ payload }) => openProfile(payload)),
      listen<{ message: string }>("refused", ({ payload }) => say(payload.message)),
      listen<{ account: number; id: number }>("arrived", ({ payload }) => arrived(payload)),
      listen("closing", closing),
      listen("mailto", mailto),
      listen("update", () => loadUpdate()),
    ];
    (async () => {
      await Promise.all(off);
      providers = await api.providers();
      await loadAccounts();
      await Promise.all([load(true), loadUnread(), loadOutbox(), loadUpdate()]);
      requestAnimationFrame(() => performance.mark("inbox"));
      const before = await api.restored();
      restored = before.held;
      if (before.open) writing = { start: await api.editDraft(-before.open), note: "Restored from before Talaria closed.", fresh: false };
      await mailto();
    })().catch((e) => (failed = reason(e)));
    return () => off.forEach((o) => o.then((f) => f()));
  });

  // ---- moving around
  function show(k: string, a = account) {
    [key, account, q, term] = [k, a, "", ""];
    clearTimeout(typing);
    current = null;
    open = false;
    picked.clear();
    lines.clear();
    list = { ids: [], dates: [], threads: [] };
    return load(true).catch((e) => say(reason(e)));
  }
  /** A notification was clicked. */
  async function arrived(to: { account: number; id: number }) {
    if (dialog || adding || profile) return;
    await show("inbox", account && account !== to.account ? to.account : account);
    // A later reply may stand for the conversation by now.
    const id = list.ids.includes(to.id) ? to.id : (await api.thread(to.id).catch(() => [])).map((m) => m.id).findLast((id) => list.ids.includes(id));
    if (id === undefined) return;
    openMessage(id);
    messages?.reveal(id, false);
  }
  function openMessage(id: number) {
    current = id;
    if (id < 0 || key === "drafts" || lines.get(id)?.draft) return void edit(id);
    open = true;
  }
  function go(by: number) {
    const at = current === null ? -1 : list.ids.indexOf(current);
    const id = list.ids[Math.max(0, Math.min(list.ids.length - 1, at + by))];
    if (id === undefined) return;
    current = id;
    if (!single && key !== "drafts") open = true;
    messages?.reveal(id, !open || !single);
  }

  // ---- acting on messages
  /** "message", "3 messages", "conversation" or "3 conversations". */
  function noun(ids: number[], whole = !searching) {
    const word = whole && ids.some((id) => (lines.get(id)?.count ?? 1) > 1) ? "conversation" : "message";
    return ids.length > 1 ? `${ids.length} ${word}s` : word;
  }
  const targets = () => (picked.size ? [...picked] : current === null ? [] : [current]);
  async function act(ids: number[], action: Action, whole = !searching) {
    if (!ids.length) return;
    const moves = ["archive", "trash", "inbox", "erase"].includes(action);
    if (moves && !searching && action === key) return;
    if (key === "drafts" && !searching && action !== "erase") return say("Drafts can only be opened or deleted.");
    const what = noun(ids, whole);
    if (moves) {
      const old = list;
      ids.forEach((id) => leaving.add(id));
      list = visible(list);
      if (current !== null && leaving.has(current)) { step(old); if (single) open = false; }
      picked.clear();
    } else {
      const patch = { read: { seen: true }, unread: { seen: false }, star: { flagged: true }, unstar: { flagged: false } }[action as "read"];
      for (const id of ids) { const m = lines.get(id); if (m) lines.set(id, { ...m, ...patch }); }
    }
    try {
      await api.act(ids, action, whole);
      if (moves) say(`${what.charAt(0).toUpperCase()}${what.slice(1)} ${{ archive: "archived", trash: "moved to Trash", inbox: "moved to Inbox", erase: "deleted" }[action as "erase"]}.`);
    } catch (e) {
      say(reason(e));
    } finally {
      ids.forEach((id) => leaving.delete(id));
      changed();
    }
  }
  function trash(ids: number[]) {
    if (!ids.length) return;
    if (searching || (key !== "trash" && key !== "drafts")) return void act(ids, "trash");
    erasing = ids;
    ask("erase");
  }
  const toggleRead = (ids: number[]) => act(ids, ids.some((id) => lines.get(id)?.seen) ? "unread" : "read");
  const toggleStar = (ids: number[]) => act(ids, ids.every((id) => lines.get(id)?.flagged) ? "unstar" : "star");

  // ---- writing
  const taken = () => writing !== null && (say("Finish or close the message you are writing first."), true);
  /** Between the key press and the open composer, a second key press must not start another one. */
  let starting = false;
  async function start(make: () => Promise<Writing>, fresh: boolean) {
    if (taken() || starting) return;
    starting = true;
    try {
      writing = { start: await make(), note: "", fresh };
    } catch (e) {
      say(reason(e));
    } finally {
      starting = false;
    }
  }
  const write = (draft: Draft, quote: QuoteOf | null = null) => start(() => api.newDraft(draft, quote), true);
  const edit = (id: number) => start(() => api.editDraft(id), false);
  /** The account to write from. */
  const writer = () => account || (accounts?.[0]?.id ?? 0);
  const compose = () => write(blank(writer()));
  async function reply(mode: ReplyMode) {
    if (current === null) return;
    const id = open && reading ? reading : current;
    const from = find(lines.get(current)?.account) ?? find(writer());
    if (!from) return;
    try {
      const { draft, quote } = answer(mode, await api.origin(id), id, from);
      await write(draft, quote);
    } catch (e) {
      say(reason(e));
    }
  }
  async function settle(w: Waiting, how: "resend" | "edit" | "keep" | "arrived") {
    try {
      if (how === "resend") return await api.resend(w.id);
      if (how === "arrived") return await api.arrived(w.id);
      const draft = await api.takeBack(w.id);
      if (how === "keep" || writing) return say(w.state === "uncertain" ? "The message is in Drafts." : "Not sent. The message is in Drafts.");
      await edit(-draft);
    } catch (e) {
      // What went wrong with sending is shown above the mail.
      if (how !== "resend") say(reason(e));
    }
  }
  const undo = (w: Waiting) => settle(w, "edit");

  async function mailto() {
    const url = accounts?.length ? await api.openedWith() : null;
    if (url) await write(fromMailto(url, writer()));
  }
  const loadUpdate = async () => { update = await api.updateState(); later = false; };

  // ---- quitting
  async function closing() {
    try {
      await composer?.leave();
      quitting(await api.quit("ask"));
    } catch (e) {
      say(reason(e));
    }
  }
  function quitting(now: { held: number; going: number }) {
    left = now;
    if (!now.held && !now.going) return;
    modal?.close();
    ask("quit");
    if (!now.held) quit("keep"); // nothing to decide, only to finish
  }
  async function quit(how: "send" | "keep") {
    busy = true;
    try {
      const now = await api.quit(how);
      if (now.failed) modal?.close();
    } catch (e) {
      refused = reason(e);
    } finally {
      busy = false;
    }
  }

  // ---- account
  async function ask(which: typeof dialog, id = account) {
    [dialog, about, password, refused] = [which, id, "", ""];
    await tick();
    modal?.showModal();
  }
  async function changePassword(e: SubmitEvent) {
    e.preventDefault();
    [busy, refused] = [true, ""];
    try {
      await api.changePassword(about, password);
      modal?.close();
    } catch (e) {
      const r = e as Refused;
      refused = (r.incoming ?? r.outgoing)?.message ?? reason(e);
    } finally {
      busy = false;
    }
  }
  async function removeAccount() {
    if (writing) return void (refused = "Finish or close the message you are writing first.");
    busy = true;
    try {
      await api.removeAccount(about);
      modal?.close();
      lines.clear();
      await loadAccounts();
      show("inbox");
      await Promise.all([loadUnread(), loadOutbox()]);
    } catch (e) {
      refused = reason(e);
    } finally {
      busy = false;
    }
  }
  function openProfile(p: Profile) {
    if (writing) { api.closeProfile(); return say("Finish or close the message you are writing first."); }
    modal?.close();
    profile = p;
  }
  async function added(id: number) {
    [adding, profile] = [false, null];
    await loadAccounts();
    show("inbox", id);
  }
  function add() {
    if (writing) return say("Finish or close the message you are writing first.");
    modal?.close();
    adding = true;
  }
  async function signInAgain(id: number) {
    [busy, refused] = [true, ""];
    try {
      await api.signInAgain(id);
      modal?.close();
    } catch (e) {
      const r = e as Refused;
      refused = (r.incoming ?? r.outgoing)?.message ?? reason(e);
    } finally {
      busy = false;
    }
  }
  async function setLeave(on: boolean) {
    if (!who) return;
    who.leave_on_server = on;
    await api.setLeaveOnServer(who.id, on).catch((e) => (refused = reason(e)));
  }
  const refresh = () => scope.forEach((a) => api.refresh(a.id));
  async function setInterval(secs: number) {
    if (!who) return;
    who.refresh_secs = secs;
    await api.setInterval(who.id, secs).catch((e) => (refused = reason(e)));
  }

  // ---- keyboard
  const RUN: Record<Shortcut, () => void> = {
    next: () => go(1), prev: () => go(-1), write: compose, reply: () => reply("reply"), all: () => reply("all"), forward: () => reply("forward"),
    archive: () => act(targets(), "archive"), trash: () => trash(targets()), read: () => toggleRead(targets()), star: () => toggleStar(targets()),
    select: () => { if (current !== null) picked.has(current) ? picked.delete(current) : picked.add(current); },
    search: () => box?.select(), keys: () => ask("keys"),
  };
  const ALSO: Record<string, Shortcut> = { ArrowDown: "next", ArrowUp: "prev", Delete: "trash" };
  function keydown(e: KeyboardEvent) {
    if (e.key === "F5" || (e.ctrlKey && e.key.toLowerCase() === "r")) {
      e.preventDefault(); // the webview would reload the whole app
      refresh();
      return;
    }
    if (dialog || adding || profile || !accounts?.length || document.querySelector("dialog[open]")) return;
    if (e.ctrlKey && !e.altKey && e.key >= "1" && e.key <= "9") {
      const to = [...(several ? [0] : []), ...accounts.map((a) => a.id)][+e.key - 1];
      if (to !== undefined) { e.preventDefault(); show("inbox", to); }
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === "z" && !writing && !(e.target as HTMLElement).matches("input")) {
      const last = outgoing.findLast((w) => w.state === "held");
      if (last) { e.preventDefault(); undo(last); }
      return;
    }
    if (e.key === "Escape") {
      if (writing) composer?.leave();
      else if (picked.size) picked.clear();
      else if (e.target === box) { if (q) clearSearch(); box?.blur(); }
      else if (single && open) { open = false; if (current !== null) messages?.reveal(current, true); }
      else if (searching) clearSearch();
      else if (customizing) customizing = false;
      return;
    }
    if (writing || e.ctrlKey || e.altKey || e.metaKey || (e.target as HTMLElement).matches("input,textarea,select")) return;
    const which = ALSO[e.key] ?? shortcutFor(e.key);
    if (which) { e.preventDefault(); RUN[which](); }
  }
</script>

{#snippet chooser()}
  <Accounts mode={now.accounts} accounts={accounts ?? []} {account} {unread} show={(a) => show("inbox", a)} {add} />
{/snippet}

<svelte:window onkeydown={keydown} ononline={() => api.reconnect()} />

{#if failed}
  <div class="empty" role="alert"><h2>Talaria could not start</h2><p>{failed}</p></div>
{:else if profile}
  {#key profile}<Import {profile} {added} close={() => (profile = null)} />{/key}
{:else if accounts && !accounts.length}
  <Setup {added} opened={openProfile} />
{:else if adding}
  <Setup {added} cancel={() => (adding = false)} opened={openProfile} />
{:else if accounts}
  <div class={["app", `mail-${now.mail}`, `folders-${now.folders}`, open && "open"]}>
    <div class="bar">
      {#if now.accounts === "menu"}{@render chooser()}{:else}<h1>{me?.name ?? "All inboxes"}</h1>{/if}
      {#if now.folders === "tabs"}
        <nav class="tabs" aria-label="Folders">
          {#each main as b (b.key)}
            <button type="button" aria-current={b.key === key && !searching} onclick={() => show(b.key)}>{b.name}{#if b.count}<span class="n">{b.count}</span>{/if}</button>
          {/each}
        </nav>
        {#if more.length}<button type="button" class={["more", moreOpen && "on"]} popovertarget="folders">{moreOpen?.name ?? "More"}<Icon name="down" /></button>{/if}
      {/if}
      <div id="folders" class="menu" popover>
        {#each more as b (b.key)}
          <button type="button" aria-current={b.key === key} popovertarget="folders" popovertargetaction="hide" onclick={() => show(b.key)}>
            <Icon name={folderIcon(b.key)} />{b.name}{#if b.count}<span class="n">{b.count}</span>{/if}</button>
        {/each}
      </div>
      <span class="gap"></span>
      <label class="find"><Icon name="search" /><input bind:this={box} bind:value={q} oninput={() => seek()} onkeydown={(e) => { if (["Enter", "ArrowDown"].includes(e.key) && list.ids[0]) { e.preventDefault(); e.stopPropagation(); current ??= list.ids[0]; messages?.reveal(current, true); if (e.key === "Enter") open = true; } }}
        type="search" placeholder={me && several ? `Search ${me.name}` : "Search mail"} aria-label="Search mail" title={tip("Search", "search")} autocomplete="off" spellcheck="false" /></label>
      <span class="sr" role="status">{syncing ? "Checking for mail" : ""}</span>
      <button type="button" class={["ib", syncing && "spin"]} title={syncing ? "Checking for mail…" : "Check for mail (F5)"} aria-label="Check for mail" onclick={refresh}><Icon name="refresh" /></button>
      <button type="button" class="ib" title={tip("Keyboard shortcuts", "keys")} aria-label="Keyboard shortcuts" onclick={() => ask("keys")}><Icon name="keys" /></button>
      <button type="button" class="ib" title="Customize" aria-label="Customize" aria-expanded={customizing} onclick={() => (customizing = !customizing)}><Icon name="gear" /></button>
      <button type="button" class="ib" title="Account" aria-label="Account" onclick={() => ask("account")}><Icon name="user" /></button>
      <button type="button" class="tb main" title={tip("Write a message", "write")} onclick={compose}><Icon name="pen" />Write</button>
    </div>
    {#if now.accounts !== "menu" || now.folders !== "tabs"}
      <div class={["side", now.accounts === "list" && now.folders === "names" && "join"]}>
        {#if now.accounts !== "menu"}{@render chooser()}{/if}
        {#if now.folders !== "tabs"}<Folders mode={now.folders} {main} {more} key={searching ? "" : key} show={(k) => show(k)} />{/if}
      </div>
    {/if}
    <div class="banners" role="status">
      {#if restored}
        <div class="banner">
          <span>{restored > 1 ? `${restored} messages were` : "A message was"} still waiting when Talaria stopped. Nothing was sent; you find {restored > 1 ? "them" : "it"} in Drafts.</span>
          <button type="button" class="tb" onclick={() => { restored = 0; show("drafts", 0); }}>Open Drafts</button>
          <button type="button" class="tb" onclick={() => (restored = 0)}>Close</button>
        </div>
      {/if}
      {#if update?.ready && !later}
        <div class="banner news">
          <span><b>Talaria {update.ready} is ready.</b> It is installed the next time you close Talaria.</span>
          <button type="button" class="tb" onclick={() => ask("news")}>What’s new</button>
          <button type="button" class="tb" onclick={() => api.restartToUpdate().catch((e) => say(reason(e)))}>Restart now</button>
          <button type="button" class="ib" title="Later" aria-label="Later" onclick={() => (later = true)}><Icon name="close" /></button>
        </div>
      {/if}
      {#each undecided as w (w.id)}
        <div class="banner">
          <span>{#if w.state === "uncertain"}<b>Delivery uncertain:</b> “{w.subject || "No subject"}” to {w.to}. {w.error} It may have arrived. Sending again could deliver it twice.
            {:else}<b>Not sent:</b> “{w.subject || "No subject"}” to {w.to}. {w.error}{/if}</span>
          <button type="button" class="tb" onclick={() => settle(w, "resend")}>Send again</button>
          <button type="button" class="tb" onclick={() => settle(w, "edit")}>Edit</button>
          <button type="button" class="tb" onclick={() => settle(w, w.state === "uncertain" ? "arrived" : "keep")}>{w.state === "uncertain" ? "It arrived" : "Move to Drafts"}</button>
        </div>
      {/each}
      {#each broken as a (a.id)}
        <div class="banner">
          <span>{#if several}<b>{a.name}:</b> {/if}{a.status.fail?.message}</span>
          {#if a.status.fail?.kind === "auth"}<button type="button" class="tb" onclick={() => ask("password", a.id)}>{a.provider ? "Sign in again" : "Enter password"}</button>{/if}
          <button type="button" class="tb" onclick={() => api.refresh(a.id)}>Try again</button>
        </div>
      {/each}
      {#if offline.length}
        <div class="banner">
          <span>{#if several}<b>{offline.map((a) => a.name).join(", ")}:</b> {/if}{offline.length > 1 ? "No connection. Check the internet connection." : offline[0]?.status.fail?.message} Saved mail is still here, and Talaria keeps trying.</span>
          <button type="button" class="tb" onclick={() => offline.forEach((a) => api.refresh(a.id))}>Try again</button>
        </div>
      {/if}
    </div>
    <main>
      <section class="panel mid" aria-label="Messages">
        {#if list.ids.length}
          <MessageList bind:this={messages} {list} {lines} {picked} {current} outgoing={!searching && (key === "sent" || key === "drafts")} owner={(m) => (account ? undefined : find(m.account))} {need} open={openMessage} {act} {trash} />
        {:else if !loaded || (!searching && scope.some((a) => a.status.syncing && !a.status.synced))}
          <div class="skel" role="status" aria-label="Loading mail">{#each { length: 7 } as _}<i></i>{/each}</div>
        {:else if searching}
          <div class="empty"><h2>No mail matches your search</h2><p>Try fewer words{account && several ? ", or search all accounts" : ""}.{key === "trash" || key === "junk" ? "" : " Trash and Junk are searched when you open them first."}</p>
            <div class="pair">{#if account && several}<button type="button" class="tb main" onclick={() => { account = 0; load(false).catch((e) => say(reason(e))); }}>Search all accounts</button>{/if}
              <button type="button" class="tb" onclick={clearSearch}>Clear search</button></div></div>
        {:else}
          <div class="empty"><h2>{key === "inbox" ? "Inbox is empty" : "Nothing here yet"}</h2><p>{key === "inbox" ? "New mail appears here as soon as it arrives." : "Messages you move here will show up in this folder."}</p></div>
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
          <Reader id={current} talk={searching ? `m${current}` : `t${thread}`} {version} line={lines.get(current)} owner={several ? find(lines.get(current)?.account) : undefined} bind:shown={reading} {single} at={list.ids.indexOf(current) + 1} of={list.ids.length} {go} {reply} {act} {trash} {say} back={() => { open = false; if (current !== null) messages?.reveal(current, true); }} />
        {:else}
          <div class="empty"><h2>No message open</h2><p>Pick one from the list, or press {keyOf("next").toUpperCase()} and {keyOf("prev").toUpperCase()} to move through it.</p></div>
        {/if}
      </section>
    </main>
    {#if customizing}<Customize {accounts} {update} close={() => (customizing = false)} {ask} {say} />{/if}
  </div>
  {#if writing}
    <Composer bind:this={composer} {...writing} {accounts} close={() => (writing = null)} {say} />
  {/if}
{/if}

{#if dialog}
  <dialog bind:this={modal} class={dialog} oncancel={(e) => { if (dialog === "quit" && busy) e.preventDefault(); }} onclose={() => { if (busy && dialog === "password") api.cancelSignIn(); dialog = ""; }} aria-label={{ keys: "Keyboard shortcuts", account: "Account", password: who?.provider ? "Sign in again" : "Enter password", remove: "Remove account", writing: "Signatures", quit: "Close Talaria", erase: "Delete forever", news: "What’s new" }[dialog]}>
    {#if dialog === "keys"}
      <Keys close={() => modal?.close()} />
    {:else if dialog === "writing"}
      <Signatures accounts={accounts ?? []} {account} close={() => modal?.close()} />
    {:else if dialog === "news"}
      <h2>What’s new in Talaria {update?.ready}</h2>
      <iframe title="Release notes" sandbox="allow-same-origin allow-popups" srcdoc={update?.notes} onload={(e) => passKeys(e.currentTarget as HTMLIFrameElement)}></iframe>
      <div class="actions"><button type="button" class="tb" onclick={() => modal?.close()}>Close</button></div>
    {:else if dialog === "quit"}
      {#if busy}
        <h2>Sending…</h2>
        <p>Talaria closes as soon as this is done.</p>
      {:else}
        <h2>{left.held > 1 ? `${left.held} messages have` : "A message has"} not been sent yet</h2>
        <p>Send {left.held > 1 ? "them" : "it"} now, or keep {left.held > 1 ? "them" : "it"} in Drafts?</p>
        {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
        <div class="actions">
          <button type="button" class="tb" onclick={() => modal?.close()}>Cancel</button>
          <span class="gap"></span>
          <button type="button" class="tb" onclick={() => quit("keep")}>Keep in Drafts</button>
          <button type="button" class="tb main" onclick={() => quit("send")}>Send now</button>
        </div>
      {/if}
    {:else if dialog === "erase"}
      <h2>Delete {erasing.length > 1 ? "" : "this "}{key === "drafts" ? (erasing.length > 1 ? `${erasing.length} drafts` : "draft") : noun(erasing)} forever?</h2>
      <p>This cannot be undone.</p>
      <div class="actions">
        <button type="button" class="tb" onclick={() => modal?.close()}>Cancel</button>
        <button type="button" class="tb danger" onclick={() => { modal?.close(); act(erasing, "erase"); }}>Delete forever</button>
      </div>
    {:else if dialog === "account" && !who}
      <h2>Accounts</h2>
      <ul class="people">
        {#each accounts ?? [] as a (a.id)}
          <li><button type="button" onclick={() => (about = a.id)}><i class="dot c{a.color}"></i><b>{a.name}</b><span>{a.email}</span></button></li>
        {/each}
      </ul>
      <div class="actions">
        <button type="button" class="tb" onclick={add}><Icon name="plus" />Add account</button>
        <span class="gap"></span>
        <button type="button" class="tb" onclick={() => modal?.close()}>Close</button>
      </div>
    {:else if dialog === "account" && who}
      <h2>{who.name}</h2>
      <p>{who.email}</p>
      <p class="hint">Incoming: {who.incoming.host}:{who.incoming.port}<br />Outgoing: {who.outgoing.host}:{who.outgoing.port}</p>
      <label class="field every-field"><span>Check all folders every</span>
        <select value={who.refresh_secs} onchange={(e) => setInterval(+e.currentTarget.value)}>
          {#each [1, 5, 15, 30, 60] as min}<option value={min * 60}>{min === 1 ? "minute" : min === 60 ? "hour" : `${min} minutes`}</option>{/each}
        </select>
        <small>{who.protocol === "pop3" ? "POP3 cannot announce new mail, so it arrives at this pace." : "New mail in the inbox arrives at once if the server supports it."}</small></label>
      {#if who.protocol === "pop3"}
        <label class="tick"><input type="checkbox" checked={who.leave_on_server} onchange={(e) => setLeave(e.currentTarget.checked)} /><span>Leave mail on the server<small>{who.leave_on_server ? "Turning this off deletes everything already on this PC from the server at the next check." : "Mail is deleted from the server once it is on this PC. Then this is the only copy."}</small></span></label>
      {/if}
      {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
      <div class="actions">
        <button type="button" class="tb danger" disabled={busy} onclick={() => ask("remove", about)}>Remove account…</button>
        <span class="gap"></span>
        <button type="button" class="tb" onclick={() => ask("password", about)}>{who.provider ? "Sign in again" : "Change password"}</button>
        <button type="button" class="tb" onclick={() => modal?.close()}>Close</button>
      </div>
    {:else if dialog === "remove" && who}
      <h2>Remove {who.name}?</h2>
      {#if who.protocol === "pop3"}
        <p>This deletes the account’s mail from this PC for good. {who.leave_on_server ? "What is still on the server stays there, but sent mail and mail deleted there exists only here." : "This PC has the only copy, so it cannot be brought back."}</p>
      {:else}<p>Its mail and password are deleted from this PC. Mail on the server stays.</p>{/if}
      {#if waiting.some((w) => w.account === about)}<p><b>Messages of this account that have not been sent are deleted too.</b></p>{/if}
      {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
      <div class="actions">
        <button type="button" class="tb" onclick={() => modal?.close()}>Cancel</button>
        <button type="button" class="tb danger" disabled={busy} onclick={removeAccount}>Remove account</button>
      </div>
    {:else if dialog === "password" && who?.provider}
      {const service = $derived(providers.find((p) => p.id === who?.provider)?.name ?? "your provider")}
      <h2>Sign in again</h2>
      <p>{service} opens in your browser. Sign in there as {who.email}.</p>
      {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
      <div class="actions">
        <button type="button" class="tb" onclick={() => { if (busy) api.cancelSignIn(); else modal?.close(); }}>Cancel</button>
        <button type="button" class="tb main" disabled={busy} onclick={() => signInAgain(about)}>{busy ? "Waiting for your browser…" : `Sign in with ${service}`}</button>
      </div>
    {:else if dialog === "password" && who}
      <form onsubmit={changePassword}>
        <h2>Enter password</h2>
        <label class="field"><span>Password for {who.email}</span><input type="password" bind:value={password} required autocomplete="off" /></label>
        {#if refused}<p class="bad" role="alert">{refused}</p>{/if}
        <div class="actions">
          <button type="button" class="tb" onclick={() => modal?.close()}>Cancel</button>
          <button class="tb main" disabled={busy}>{busy ? "Testing the connection…" : "Test and save"}</button>
        </div>
      </form>
    {/if}
  </dialog>
{/if}
{#if over}<div class="drop">{over === "files" ? "Drop the files to attach them" : "Drop the profile to see its accounts"}</div>{/if}
<div class="low">
  <Outgoing waiting={outgoing} {parts} {undo} />
  <div class={["toast", toast && "up"]} role="status">{toast}</div>
</div>

<style>
  .app { height: 100%; display: grid; grid-template: auto auto minmax(0, 1fr) / auto minmax(0, 1fr) auto; grid-template-areas: "bar bar bar" "side banners custom" "side main custom"; padding: 0 0.5rem 0.5rem; }
  .bar { grid-area: bar; display: flex; align-items: center; gap: 0.35rem; padding: 0.5rem 0.2rem; }
  h1 { max-width: 14rem; padding: 0 0.7rem 0 0.5rem; font-size: 1.12rem; font-weight: 650; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tabs { display: flex; gap: 0.1rem; overflow-x: auto; scrollbar-width: none; padding: 3px; }
  .tabs button, .more { display: flex; align-items: center; gap: 0.4rem; min-height: 2.3rem; padding: 0.2rem 0.75rem; border: 0; border-radius: var(--r); background: none; color: var(--dim); white-space: nowrap; flex: none; }
  .tabs button:hover, .more:hover { background: var(--hover); color: var(--ink); }
  .tabs button[aria-current="true"], .more.on { color: var(--ink); font-weight: 650; background: var(--bg); }
  .tabs .n { color: var(--accent); }
  .more { gap: 0.2rem; anchor-name: --more; }
  .more :global(.i) { width: 1.1rem; height: 1.1rem; }
  #folders { position-anchor: --more; top: anchor(bottom); left: anchor(left); margin-top: 0.3rem; width: 15rem; }
  .folders-icons #folders { top: anchor(top); left: anchor(right); }
  .find { display: flex; align-items: center; gap: 0.5rem; flex: 0 1 16rem; min-width: 9rem; padding: 0 0.7rem; border-radius: var(--r); background: var(--bg); color: var(--dim); }
  .find:focus-within { outline: 2px solid var(--accent); }
  .find input { flex: 1; height: 2.4rem; padding: 0; border: 0; outline: 0; background: none; color: var(--ink); }
  .find input::placeholder { color: var(--dim); opacity: 1; }
  .spin :global(.i) { animation: turn 1s linear infinite; }
  @keyframes turn { to { transform: rotate(1turn); } }
  .pair { display: flex; flex-wrap: wrap; justify-content: center; gap: 0.5rem; }
  .people button { display: flex; align-items: center; gap: 0.7rem; width: 100%; padding: 0.6rem 0.5rem; border: 0; border-radius: var(--r); background: none; text-align: left; }
  .people button:hover { background: var(--hover); }
  .people span { color: var(--dim); overflow: hidden; text-overflow: ellipsis; }
  .every-field { margin: 1rem 0; }
  .bar .tb { margin-left: 0.4rem; flex: none; }
  .side { grid-area: side; display: flex; gap: 0.3rem; min-height: 0; margin-right: 0.5rem; }
  .join { flex-direction: column; gap: 0.9rem; }
  .join > :global(nav) { flex: 0 1 auto; }
  .app > :global(aside) { grid-area: custom; }
  .bar .ib[aria-expanded="true"] { background: var(--bg); }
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
  dialog p + p { margin-top: 0.7rem; }
  dialog .bad { margin-top: 0.7rem; }
  .low { position: fixed; left: 50%; bottom: 1.2rem; z-index: 30; translate: -50%; display: grid; justify-items: center; gap: 0.5rem; width: max-content; max-width: min(36rem, calc(100vw - 32px)); pointer-events: none; }
  .toast:empty { display: none; }
  .toast { max-width: 100%; padding: 0.75rem 1.2rem; border-radius: var(--r); background: var(--pop); color: var(--popink); box-shadow: 0 10px 30px #0004; opacity: 0; transform: translateY(calc(12px * var(--rise))); transition: opacity 160ms, transform 160ms var(--ease); pointer-events: none; overflow-wrap: anywhere; }
  .drop { position: fixed; inset: 0.5rem; z-index: 40; display: grid; place-items: center; border: 2px dashed var(--accent); border-radius: 12px; background: color-mix(in srgb, var(--bg) 92%, transparent); font-size: 1.3rem; font-weight: 650; }
  .toast.up { opacity: 1; transform: none; }
  .news { background: var(--pick); color: var(--ink); }
  dialog.news { background: var(--sheet); }
  dialog iframe { width: 100%; height: min(24rem, 55vh); margin: 0.7rem 0; border: 1px solid var(--line); border-radius: var(--r); background: #fff; color-scheme: light; }
  dialog:is(.writing, .keys, .news) { width: min(38rem, calc(100vw - 24px)); }
  .mail-below main { grid-template: minmax(0, 2fr) minmax(0, 3fr) / minmax(0, 1fr); }
  .mail-full main { grid-template: minmax(0, 1fr) / minmax(0, 1fr); }
  .mail-full .panel { grid-area: 1 / 1; }
  .mail-full:not(.open) .read, .mail-full.open .mid { visibility: hidden; }
  @media (max-width: 1000px) {
    .bar { flex-wrap: wrap; }
    .find { flex: 1 1 9rem; }
    .bar > .gap { display: none; }
    .tabs { order: 1; flex: 1 1 calc(100% - 8rem); }
    .more { order: 1; }
  }
</style>
