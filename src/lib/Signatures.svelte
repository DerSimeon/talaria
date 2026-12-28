<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api, reason, type Account, type Signature } from "./api";
  import Editor from "./Editor.svelte";
  import Icon from "./Icon.svelte";

  let { accounts, account, close }: { accounts: Account[]; account: number; close: () => void } = $props();

  let all = $state.raw<Signature[]>([]);
  let whose = $state(untrack(() => account || accounts[0]!.id));
  let editing = $state<Signature | null>(null);
  let deleting = $state(false);
  let error = $state("");
  let editor = $state<ReturnType<typeof Editor>>();
  /** The signature as HTML code, while that is what the user edits. */
  let code = $state<string | null>(null);
  const mine = $derived(all.filter((s) => s.account === whose));
  const oops = (e: unknown) => { error = reason(e); };
  const load = async () => (all = await api.signatures());
  onMount(() => void load().catch(oops));

  const uses = (s: Signature) => (s.for_new && s.for_reply ? "New messages and replies" : s.for_new ? "New messages" : s.for_reply ? "Replies" : "When you pick it");
  function edit(s?: Signature) {
    [error, deleting, code] = ["", false, null];
    editing = s ? { ...s } : { id: 0, account: whose, name: mine.length ? "" : "Standard", html: "<div><br></div>", for_new: !mine.length, for_reply: !mine.length };
  }
  async function swap() {
    error = "";
    if (code === null) return void (code = editor!.get());
    try {
      // The editor only ever gets HTML that has been made safe.
      editing!.html = await api.cleanHtml(code);
      code = null;
    } catch (e) {
      oops(e);
    }
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    try {
      await api.saveSignature({ ...$state.snapshot(editing!), html: code ?? editor!.get() });
      await load();
      editing = null;
    } catch (e) {
      oops(e);
    }
  }
  async function remove() {
    try {
      await api.deleteSignature(editing!.id);
      await load();
      editing = null;
    } catch (e) {
      oops(e);
    }
  }
  /** Pictures of a signature are kept inside it, so they travel with every message. */
  async function pictures(files: File[]) {
    error = "";
    const out: string[] = [];
    for (const f of files) {
      if (!/^image\/(png|jpeg|gif|webp)$/.test(f.type)) throw { message: `“${f.name}” is not a PNG, JPEG, GIF or WebP picture.` };
      if (f.size > 300_000) throw { message: `“${f.name}” is too large for a signature. It may have 300 KB at most, because it is sent with every message.` };
      out.push(await new Promise((done, no) => {
        const r = new FileReader();
        [r.onload, r.onerror] = [() => done(r.result as string), () => no({ message: `“${f.name}” could not be read.` })];
        r.readAsDataURL(f);
      }));
    }
    return out;
  }
  const choose = () => new Promise<string[]>((done, no) => {
    const input = Object.assign(document.createElement("input"), { type: "file", accept: "image/png,image/jpeg,image/gif,image/webp", multiple: true });
    input.onchange = () => pictures([...(input.files ?? [])]).then(done, no);
    input.oncancel = () => done([]);
    input.click();
  });
</script>

{#if editing}
  <form onsubmit={save}>
    <h2>{editing.id ? "Edit signature" : "New signature"}</h2>
    <label class="field"><span>Name</span><input bind:value={editing.name} required maxlength="60" autocomplete="off" /><small>Only you see this.</small></label>
    <div class="box">
      {#if code === null}<Editor bind:this={editor} html={editing.html} label="Signature" changed={() => {}} {choose} pasted={pictures} failed={oops} />
      {:else}<textarea bind:value={code} aria-label="Signature as HTML" spellcheck="false"></textarea>{/if}
    </div>
    <div class="code">
      <button type="button" class="tb" onclick={swap}>{code === null ? "Edit HTML" : "Show result"}</button>
      {#if code !== null}<small>Use inline styles. Scripts, style blocks and classes are removed.</small>{/if}
    </div>
    <label class="tick"><input type="checkbox" bind:checked={editing.for_new} /><span>Use for new messages</span></label>
    <label class="tick"><input type="checkbox" bind:checked={editing.for_reply} /><span>Use for replies and forwards</span></label>
    {#if error}<p class="bad" role="alert">{error}</p>{/if}
    <div class="actions">
      {#if editing.id}<button type="button" class="tb danger" onclick={() => (deleting ? remove() : (deleting = true))}>{deleting ? "Really delete" : "Delete"}</button><span class="gap"></span>{/if}
      <button type="button" class="tb" onclick={() => (editing = null)}>Cancel</button>
      <button class="tb main">Save</button>
    </div>
  </form>
{:else}
  <h2>Signatures</h2>
  {#if accounts.length > 1}
    <label class="field"><span class="sr">Account</span><select bind:value={whose}>{#each accounts as a (a.id)}<option value={a.id}>{a.email}</option>{/each}</select></label>
  {/if}
  <ul>
    {#each mine as s (s.id)}
      <li><button type="button" onclick={() => edit(s)}><b>{s.name}</b><span>{uses(s)}</span></button></li>
    {:else}
      <li class="hint">This account has no signature yet.</li>
    {/each}
  </ul>
  {#if error}<p class="bad" role="alert">{error}</p>{/if}
  <div class="actions">
    <button type="button" class="tb" onclick={() => edit()}><Icon name="plus" />New signature</button>
    <span class="gap"></span>
    <button type="button" class="tb" onclick={close}>Close</button>
  </div>
{/if}

<style>
  h2 { font-size: 1.15rem; margin-bottom: 0.8rem; }
  .box { display: flex; height: 17rem; margin: 1rem 0; border: 1px solid light-dark(#85888f, #7b7f88); border-radius: var(--r); overflow: hidden; }
  textarea { flex: 1; min-width: 0; padding: 0.8rem 1rem; border: 0; resize: none; background: var(--bg); color: var(--ink); font: 0.93rem/1.5 Consolas, monospace; outline-offset: -2px; }
  .code { display: flex; flex-wrap: wrap; align-items: center; gap: 0.4rem 0.8rem; margin-bottom: 1rem; }
  .code small { color: var(--dim); }
  .tick { margin-top: 0.5rem; }
  .bad { margin-top: 0.7rem; }
  ul { margin-top: 0.5rem; }
  li button { display: flex; justify-content: space-between; gap: 1rem; width: 100%; padding: 0.6rem 0.5rem; border: 0; border-radius: var(--r); background: none; text-align: left; overflow-wrap: anywhere; }
  li button:hover { background: var(--hover); }
  li span { color: var(--dim); flex: none; }
</style>
