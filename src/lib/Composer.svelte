<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount, untrack } from "svelte";
  import { api, reason, type Account, type CoreEvent, type Draft, type Signature, type Writing } from "./api";
  import Editor from "./Editor.svelte";
  import { sameSignature, signed, size } from "./format";
  import Icon from "./Icon.svelte";
  import { leave as away } from "./look.svelte";

  type Props = {
    start: Writing; note: string;
    /** Just begun: closing it untouched leaves nothing behind. */
    fresh: boolean;
    accounts: Account[]; close: () => void; say: (text: string) => void;
  };
  let { start, note, fresh, accounts, close, say }: Props = $props();

  let draft = $state<Draft>(untrack(() => ({ ...start.draft })));
  let files = $state.raw(untrack(() => start.files));
  let parts = $state<Record<number, number>>({});
  let signatures = $state.raw<(Signature & { text: string })[]>([]);
  let copies = $state(untrack(() => !!(start.draft.cc || start.draft.bcc)));
  let busy = $state(false);
  let asking = $state<"" | "discard" | "plain">("");
  let error = $state("");
  let kept = $state("");
  /** The editor starts over when the text comes from elsewhere. */
  let round = $state(0);
  let to = $state<HTMLInputElement>();
  let body = $state<HTMLTextAreaElement>();
  let editor = $state<ReturnType<typeof Editor>>();

  const attached = $derived(files.filter((f) => !f.inline));
  const copying = $derived(files.some((f) => !f.ready));
  const total = $derived(files.reduce((n, f) => n + f.size, 0));
  const mine = $derived(signatures.filter((s) => s.account === draft.account));

  // ---- saving: at most half a second of typing is ever unsaved
  let timer = 0;
  let touched = false;
  let gone = false;
  let running: Promise<void> = Promise.resolve();
  function touch() {
    [touched, kept] = [true, ""];
    timer ||= window.setTimeout(() => save().catch(() => {}), 500);
  }
  function save() {
    clearTimeout(timer);
    timer = 0;
    // One after the other, so that an older text never overwrites a newer one.
    running = running.catch(() => {}).then(async () => {
      if (gone) return;
      if (draft.rich && editor) draft.html = editor.get();
      try {
        await api.saveDraft($state.snapshot(draft));
        if (!timer) kept = "Draft saved";
      } catch (e) {
        error = `The draft could not be saved: ${reason(e)}`;
        throw e;
      }
    });
    return running;
  }
  let first = true;
  $effect(() => {
    void [draft.account, draft.to, draft.cc, draft.bcc, draft.subject, draft.body];
    if (first) first = false;
    else untrack(touch);
  });

  const loadFiles = async () => (files = await api.filesOf(draft.id));
  onMount(() => {
    const off = listen<CoreEvent>("core", ({ payload: e }) => {
      if (e.type === "files" && e.draft === draft.id) { touched = true; loadFiles().catch(() => {}); }
      else if (e.type === "attaching") parts[e.file] = e.part;
    });
    api.signatures().then(async (all) => {
      signatures = await Promise.all(all.map(async (s) => ({ ...s, text: `-- \n${(await api.htmlToText(s.html)).trim()}` })));
      // A draft from the server does not say which signature it has.
      if (draft.rich) draft.signature = sameSignature(signed(new DOMParser().parseFromString(draft.html, "text/html")), mine)?.id ?? null;
    }).catch((e) => (error = reason(e)));
    if (!draft.to) to?.focus();
    else if (draft.rich) editor?.focus();
    else { body?.focus(); body?.setSelectionRange(0, 0); if (body) body.scrollTop = 0; }
    return () => { clearTimeout(timer); off.then((f) => f()); };
  });

  // ---- closing
  function done() {
    gone = true;
    clearTimeout(timer);
    close();
  }
  /** Nothing is asked: what was written is in Drafts afterwards. */
  export async function leave() {
    if (busy) return;
    busy = true;
    try {
      if (fresh && !touched) await api.closeDraft(draft.id, false);
      else {
        await save();
        await api.closeDraft(draft.id, true);
        if (touched) say("Saved in Drafts.");
      }
      done();
    } catch (e) {
      error = reason(e);
    } finally {
      busy = false;
    }
  }
  async function discard() {
    busy = true;
    await running.catch(() => {});
    done();
    await api.closeDraft(draft.id, false).catch((e) => say(reason(e)));
  }
  async function send() {
    if (busy || copying) return;
    [busy, error, asking] = [true, "", ""];
    try {
      await save();
      await api.send($state.snapshot(draft));
      done();
    } catch (e) {
      error = reason(e);
    } finally {
      busy = false;
    }
  }

  // ---- files
  const oops = (e: unknown) => { error = reason(e); };
  const attach = () => { error = ""; api.pickFiles(draft.id, false).catch(oops); };
  async function pasted(all: File[], intoText: boolean) {
    error = "";
    const urls: string[] = [];
    for (const f of all) {
      const inline = intoText && /^image\/(png|jpeg|gif|webp|bmp)$/.test(f.type);
      const got = await api.attachBytes(draft.id, f, inline);
      if (inline) urls.push(got.url);
    }
    return urls;
  }

  // ---- signature
  function sign(id: number | null) {
    const old = signatures.find((s) => s.id === draft.signature);
    const now = signatures.find((s) => s.id === id);
    draft.signature = now?.id ?? null;
    if (draft.rich) return editor?.sign(now?.html ?? "", signatures);
    const block = now ? `\n\n${now.text}` : "";
    if (old && draft.body.includes(`\n\n${old.text}`)) draft.body = draft.body.replace(`\n\n${old.text}`, () => block);
    else draft.body += block;
  }
  function moved() {
    const usual = mine.find((s) => (draft.answers ? s.for_reply : s.for_new));
    sign(usual?.id ?? null);
  }

  // ---- with and without formatting
  async function toPlain() {
    asking = "";
    const page = new DOMParser().parseFromString(editor!.get(), "text/html");
    const at = signed(page);
    const now = sameSignature(at, signatures);
    const mark = "\u2042sign\u2042";
    if (at && now) at.textContent = mark;
    const text = (await api.htmlToText(page.body.innerHTML)).replace(/\n{3,}/g, "\n\n").trimEnd();
    draft.body = text.replace(mark, () => `\n${now?.text}`);
    draft.rich = false;
    api.setPref("rich", 0).catch(oops);
  }
  async function toRich() {
    const now = signatures.find((s) => s.id === draft.signature);
    const [before, after] = now && draft.body.includes(now.text) ? [draft.body.slice(0, draft.body.indexOf(now.text)).trimEnd(), draft.body.slice(draft.body.indexOf(now.text) + now.text.length)] : [draft.body, ""];
    const [a, b] = await Promise.all([api.textToHtml(before), after ? api.textToHtml(after) : ""]);
    draft.html = `${a}<div class="signature">${now ? `<br>${now.html}` : ""}</div>${b}`;
    [draft.rich, round] = [true, round + 1];
    touch();
    api.setPref("rich", 1).catch(oops);
  }
  function toggle() {
    if (!draft.rich) toRich().catch(oops);
    else if (/<(?!\/?(div|br)\b)/i.test(editor?.get() ?? "")) asking = "plain";
    else toPlain().catch(oops);
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Enter" && e.ctrlKey) { e.preventDefault(); send(); } }} />

<section aria-label="Write a message" out:away|global={{ y: 16 }}>
  <form onsubmit={(e) => { e.preventDefault(); send(); }}>
    <header>
      <h2>{draft.subject || "New message"}</h2>
      <span class="hint" role="status">{kept}</span>
      <button type="button" class="ib" title="Close and keep in Drafts (Esc)" aria-label="Close" onclick={leave}><Icon name="close" /></button>
    </header>
    <fieldset disabled={busy}>
      {#if accounts.length > 1}
        <label class="f"><span>From</span><select bind:value={draft.account} onchange={moved}>{#each accounts as a (a.id)}<option value={a.id}>{a.email}</option>{/each}</select></label>
      {/if}
      <label class="f"><span>To</span><input bind:this={to} bind:value={draft.to} autocomplete="off" spellcheck="false" />
        {#if !copies}<button type="button" class="link" onclick={() => (copies = true)}>CC/BCC</button>{/if}</label>
      {#if copies}
        <label class="f"><span>CC</span><input bind:value={draft.cc} autocomplete="off" spellcheck="false" /></label>
        <label class="f"><span>BCC</span><input bind:value={draft.bcc} autocomplete="off" spellcheck="false" /></label>
      {/if}
      <label class="f"><span>Subject</span><input bind:value={draft.subject} autocomplete="off" /></label>
      {#if draft.rich}
        {#key round}
          <Editor bind:this={editor} html={draft.html} label="Message" disabled={busy} changed={touch} failed={oops}
            choose={async () => (await api.pickFiles(draft.id, true)).map((f) => f.url)} pasted={(all) => pasted(all, true)} />
        {/key}
      {:else}
        <textarea bind:this={body} bind:value={draft.body} aria-label="Message" onpaste={(e) => { const all = [...(e.clipboardData?.files ?? [])]; if (all.length && !e.clipboardData?.getData("text/plain")) { e.preventDefault(); pasted(all, false).catch(oops); } }}></textarea>
      {/if}
    </fieldset>
    {#if attached.length}
      <ul aria-label="Attachments">
        {#each attached as f (f.id)}
          <li><Icon name="file" /><span class="name" title={f.name}>{f.name}</span>
            <span class="hint">{f.ready ? size(f.size) : `${Math.round((parts[f.id] ?? 0) * 100)} %`}</span>
            <button type="button" class="ib" title="Remove" aria-label="Remove {f.name}" disabled={busy} onclick={() => api.detach(draft.id, f.id).catch(oops)}><Icon name="close" /></button>
            {#if !f.ready}<i style:transform="scaleX({parts[f.id] ?? 0})"></i>{/if}</li>
        {/each}
      </ul>
    {/if}
    {#if total > 18_000_000}
      <p class="large" role="status">The files have {size(total)}. Many providers refuse messages with more than about 18 MB.</p>
    {/if}
    <footer>
      {#if asking}
        <span role="alert">{asking === "discard" ? "Delete this message for good?" : "Formatting and pictures in the text will be lost."}</span>
        <button type="button" class={["tb", asking === "discard" && "danger"]} onclick={() => (asking === "discard" ? discard() : toPlain().catch(oops))}>{asking === "discard" ? "Delete" : "Remove formatting"}</button>
        <button type="button" class="tb" onclick={() => (asking = "")}>Keep writing</button>
      {:else}
        <button type="submit" class="tb main" disabled={busy || copying} title="Send (Ctrl Enter)"><Icon name="sent" />{copying ? "Attaching…" : "Send"}</button>
        <button type="button" class="ib" title="Attach files" aria-label="Attach files" disabled={busy} onclick={attach}><Icon name="clip" /></button>
        <button type="button" class="tb quiet" disabled={busy} onclick={toggle}>{draft.rich ? "Plain text" : "Formatting"}</button>
        {#if mine.length}
          <select class="sign" aria-label="Signature" title="Signature" value={draft.signature ?? 0} disabled={busy} onchange={(e) => sign(+e.currentTarget.value || null)}>
            <option value={0}>No signature</option>{#each mine as s (s.id)}<option value={s.id}>{s.name}</option>{/each}</select>
        {/if}
        {#if error}<span class="bad" role="alert">{error}</span>{:else}<span class="hint">{note}</span>{/if}
        <button type="button" class="ib" title="Delete draft" aria-label="Delete draft" disabled={busy} onclick={() => (asking = "discard")}><Icon name="trash" /></button>
      {/if}
    </footer>
  </form>
</section>

<style>
  section { position: fixed; z-index: 20; inset: 5vh 0 auto; margin: auto; width: min(50rem, calc(100vw - 24px)); height: min(46rem, 90vh); background: var(--sheet); border: 1px solid var(--line); border-radius: 12px; box-shadow: 0 18px 60px #0005; animation: rise 200ms var(--ease); }
  @keyframes rise { from { opacity: 0; transform: translateY(calc(16px * var(--rise))); } }
  form { height: 100%; display: flex; flex-direction: column; }
  header { display: flex; align-items: center; gap: 1rem; padding: 0.6rem 0.6rem 0.6rem 1.2rem; }
  h2 { flex: 1; font-size: 1.1rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  fieldset { display: contents; border: 0; }
  .f { display: flex; align-items: center; gap: 0.6rem; margin: 0 1.2rem; border-bottom: 1px solid var(--line); }
  .f > span { width: 4rem; color: var(--dim); }
  .f input, .f select { flex: 1; min-width: 0; height: 2.5rem; border: 0; background: none; outline-offset: -2px; }
  option { background: var(--sheet); }
  textarea { flex: 1; min-height: 6rem; padding: 0.9rem 1.2rem; border: 0; resize: none; background: none; line-height: 1.5; }
  textarea:focus-visible { outline: 0; }
  ul { display: flex; flex-wrap: wrap; gap: 0.4rem; max-height: 7rem; overflow-y: auto; padding: 0.7rem 1.2rem 0; }
  li { position: relative; display: flex; align-items: center; gap: 0.5rem; max-width: 18rem; padding: 0.1rem 0.1rem 0.1rem 0.6rem; border: 1px solid var(--line); border-radius: var(--r); overflow: hidden; }
  li .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  li .hint { white-space: nowrap; }
  li .ib { width: 1.9rem; height: 1.9rem; }
  li > i { position: absolute; inset: auto 0 0; height: 3px; background: var(--accent); transform-origin: left; transition: transform 120ms linear; }
  .large { margin: 0.7rem 1.2rem 0; padding: 0.5rem 0.8rem; border-radius: var(--r); background: var(--warn); color: var(--warnink); }
  footer { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem; padding: 0.8rem 1.2rem; }
  footer > span { flex: 1 1 8rem; overflow-wrap: anywhere; }
  .quiet { border-color: transparent; }
  .sign { max-width: 11rem; height: 2.3rem; padding: 0 0.4rem; border: 1px solid transparent; border-radius: var(--r); background: none; }
  .sign:hover { background: var(--hover); }
</style>
