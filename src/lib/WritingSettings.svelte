<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { api, reason, type Account, type Signature } from "./api";
  import Editor from "./Editor.svelte";
  import Icon from "./Icon.svelte";

  let { accounts, account, close }: { accounts: Account[]; account: number; close: () => void } = $props();

  let undo = $state(10);
  let all = $state.raw<Signature[]>([]);
  let whose = $state(untrack(() => account || accounts[0]!.id));
  let editing = $state<Signature | null>(null);
  let deleting = $state(false);
  let error = $state("");
  let editor = $state<ReturnType<typeof Editor>>();
  const mine = $derived(all.filter((s) => s.account === whose));
  const oops = (e: unknown) => { error = reason(e); };
  const load = async () => (all = await api.signatures());
  onMount(() => void Promise.all([load(), api.prefs().then((p) => (undo = p.undo_secs))]).catch(oops));

  const uses = (s: Signature) => (s.for_new && s.for_reply ? "New messages and replies" : s.for_new ? "New messages" : s.for_reply ? "Replies" : "When you pick it");
  function edit(s?: Signature) {
    [error, deleting] = ["", false];
    editing = s ? { ...s } : { id: 0, account: whose, name: mine.length ? "" : "Standard", html: "<div><br></div>", for_new: !mine.length, for_reply: !mine.length };
  }
  async function save(e: SubmitEvent) {
    e.preventDefault();
    try {
      await api.saveSignature({ ...$state.snapshot(editing!), html: editor!.get() });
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
    <div class="box"><Editor bind:this={editor} html={editing.html} label="Signature" changed={() => {}} {choose} pasted={pictures} failed={oops} /></div>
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
  <h2>Writing</h2>
  <label class="field"><span>Undo send</span>
    <select value={undo} onchange={(e) => { undo = +e.currentTarget.value; api.setPref("undo_secs", undo).catch(oops); }}>
      <option value={0}>Off</option>{#each [5, 10, 20, 30, 60] as s}<option value={s}>{s} seconds</option>{/each}</select>
    <small>{undo ? "Messages wait this long before they leave, so you can take them back." : "Messages leave at once and cannot be taken back."}</small></label>
  <h3>Signatures</h3>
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
  h3 { margin: 1.4rem 0 0.6rem; font-size: 1rem; }
  .box { display: flex; height: 17rem; margin: 1rem 0; border: 1px solid light-dark(#85888f, #7b7f88); border-radius: var(--r); overflow: hidden; }
  .tick { margin-top: 0.5rem; }
  .bad { margin-top: 0.7rem; }
  ul { margin-top: 0.5rem; }
  li button { display: flex; justify-content: space-between; gap: 1rem; width: 100%; padding: 0.6rem 0.5rem; border: 0; border-radius: var(--r); background: none; text-align: left; overflow-wrap: anywhere; }
  li button:hover { background: var(--hover); }
  li span { color: var(--dim); flex: none; }
</style>
