<script lang="ts">
  import { untrack } from "svelte";
  import { api, reason, type Account, type Draft, type Fail } from "./api";
  import Icon from "./Icon.svelte";

  type Props = { start: Draft; note: string; accounts: Account[]; close: () => void; sent: (text: string) => void };
  let { start, note, accounts, close, sent }: Props = $props();

  let draft = $state<Draft>(untrack(() => ({ ...start })));
  let copies = $state(untrack(() => !!(start.cc || start.bcc)));
  let sending = $state(false);
  let asking = $state(false);
  let error = $state("");
  let to = $state<HTMLInputElement>();
  let body = $state<HTMLTextAreaElement>();

  // Until drafts are saved to the server, this keeps an unsent message through a restart.
  $effect(() => localStorage.setItem("draft", JSON.stringify(draft)));
  $effect(() => untrack(() => {
    if (!draft.to) return to?.focus();
    body?.focus();
    body?.setSelectionRange(0, 0);
    if (body) body.scrollTop = 0;
  }));

  function done() {
    localStorage.removeItem("draft");
    close();
  }
  const empty = $derived((["to", "cc", "bcc", "subject", "body"] as const).every((k) => draft[k] === start[k] || !draft[k].trim()));
  export function leave() {
    if (sending) return;
    if (empty) done();
    else asking = !asking;
  }
  async function send() {
    if (sending) return;
    [sending, error, asking] = [true, "", false];
    try {
      await api.send({ ...draft });
      done();
      sent("Message sent.");
    } catch (e) {
      // The outbox now holds an uncertain message; keeping the draft open too would invite a second send.
      if ((e as Fail).kind === "uncertain") return done();
      error = reason(e);
    } finally {
      sending = false;
    }
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Enter" && e.ctrlKey) { e.preventDefault(); send(); } }} />

<section aria-label="Write a message">
  <form onsubmit={(e) => { e.preventDefault(); send(); }}>
    <header>
      <h2>{draft.subject || "New message"}</h2>
      <button type="button" class="ib" title="Close (Esc)" aria-label="Close" onclick={leave}><Icon name="close" /></button>
    </header>
    <fieldset disabled={sending}>
      {#if accounts.length > 1}
        <label class="f"><span>From</span><select bind:value={draft.account}>{#each accounts as a (a.id)}<option value={a.id}>{a.email}</option>{/each}</select></label>
      {/if}
      <label class="f"><span>To</span><input bind:this={to} bind:value={draft.to} autocomplete="off" spellcheck="false" />
        {#if !copies}<button type="button" class="link" onclick={() => (copies = true)}>CC/BCC</button>{/if}</label>
      {#if copies}
        <label class="f"><span>CC</span><input bind:value={draft.cc} autocomplete="off" spellcheck="false" /></label>
        <label class="f"><span>BCC</span><input bind:value={draft.bcc} autocomplete="off" spellcheck="false" /></label>
      {/if}
      <label class="f"><span>Subject</span><input bind:value={draft.subject} autocomplete="off" /></label>
      <textarea bind:this={body} bind:value={draft.body} aria-label="Message"></textarea>
    </fieldset>
    <footer>
      {#if asking}
        <span role="alert">Discard this message?</span>
        <button type="button" class="tb danger" onclick={done}>Discard</button>
        <button type="button" class="tb" onclick={() => (asking = false)}>Keep writing</button>
      {:else}
        <button type="submit" class="tb main" disabled={sending} title="Send (Ctrl Enter)"><Icon name="sent" />{sending ? "Sending…" : "Send"}</button>
        {#if error}<span class="bad" role="alert">{error}</span>{:else if note}<span class="hint">{note}</span>{/if}
      {/if}
    </footer>
  </form>
</section>

<style>
  section { position: fixed; z-index: 20; inset: 8vh 0 auto; margin: auto; width: min(46rem, calc(100vw - 24px)); height: min(40rem, 86vh); background: var(--sheet); border: 1px solid var(--line); border-radius: 12px; box-shadow: 0 18px 60px #0005; animation: rise 200ms var(--ease); }
  @keyframes rise { from { opacity: 0; transform: translateY(16px); } }
  form { height: 100%; display: flex; flex-direction: column; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 1rem; padding: 0.6rem 0.6rem 0.6rem 1.2rem; }
  h2 { font-size: 1.1rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  fieldset { display: contents; border: 0; }
  .f { display: flex; align-items: center; gap: 0.6rem; margin: 0 1.2rem; border-bottom: 1px solid var(--line); }
  .f > span { width: 4rem; color: var(--dim); }
  .f input, .f select { flex: 1; height: 2.5rem; border: 0; background: none; outline-offset: -2px; }
  .f option { background: var(--sheet); }
  textarea { flex: 1; min-height: 6rem; padding: 0.9rem 1.2rem; border: 0; resize: none; background: none; line-height: 1.5; outline-offset: -3px; }
  textarea:focus-visible { outline: 0; }
  footer { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem 0.8rem; padding: 0.8rem 1.2rem; }
  footer span { flex: 1 1 12rem; overflow-wrap: anywhere; }
</style>
