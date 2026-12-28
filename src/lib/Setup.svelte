<script lang="ts">
  import { api, type Refused, type Server, type Settings } from "./api";
  import Icon from "./Icon.svelte";

  let { added, cancel }: { added: (id: number) => void; cancel?: () => void } = $props();

  let step = $state<"who" | "servers">("who");
  let busy = $state(false);
  let guessed = $state(false);
  let oauth = $state(false);
  let password = $state("");
  let refused = $state<Refused | null>(null);
  const blank = (port: number): Server => ({ host: "", port, tls: "implicit", user: "" });
  let s = $state<Settings>({ name: "", from_name: "", email: "", incoming: blank(993), outgoing: blank(465) });
  const gmail = $derived(/(^|\.)(gmail|googlemail)\.com$/i.test(s.incoming.host));

  async function find(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    s.email = s.email.trim();
    const found = await api.detect(s.email).catch(() => null);
    guessed = !!found;
    oauth = !!found?.needs_oauth;
    s.incoming = found?.incoming ?? { ...blank(993), user: s.email };
    s.outgoing = found?.outgoing ?? { ...blank(465), user: s.email };
    const site = s.email.split("@")[1]?.split(".")[0] ?? "";
    s.name ||= site.charAt(0).toUpperCase() + site.slice(1);
    refused = null;
    [busy, step] = [false, "servers"];
  }
  async function connect(e: SubmitEvent) {
    e.preventDefault();
    [busy, refused] = [true, null];
    try {
      added(await api.addAccount($state.snapshot(s), password));
      password = "";
    } catch (e) {
      refused = e as Refused;
    } finally {
      busy = false;
    }
  }
</script>

{#snippet server(title: string, v: Server)}
  <fieldset disabled={busy}>
    <legend>{title}</legend>
    <label class="field host"><span>Server</span><input bind:value={v.host} required spellcheck="false" autocomplete="off" /></label>
    <label class="field"><span>Port</span><input type="number" min="1" max="65535" bind:value={v.port} required /></label>
    <label class="field"><span>Encryption</span><select bind:value={v.tls}><option value="implicit">TLS</option><option value="starttls">STARTTLS</option></select></label>
    <label class="field user"><span>User name</span><input bind:value={v.user} required spellcheck="false" autocomplete="off" /></label>
  </fieldset>
{/snippet}

<main>
  <div class="card">
    <h1>{cancel ? "Add another account" : "Add your email account"}</h1>
    {#if step === "who"}
      <form onsubmit={find}>
        <label class="field"><span>Email address</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input type="email" bind:value={s.email} required autofocus autocomplete="off" spellcheck="false" /></label>
        <label class="field"><span>Your name</span><input bind:value={s.from_name} autocomplete="off" /><small>People see this next to your address.</small></label>
        <button class="tb main" disabled={busy}>{busy ? "Looking for settings…" : "Continue"}</button>
        {#if cancel}<button type="button" class="tb" disabled={busy} onclick={cancel}>Cancel</button>{/if}
        <p class="hint">Talaria asks your mail domain and Mozilla’s public directory for the server settings. They see the part after the @, never your full address.</p>
      </form>
    {:else}
      <form onsubmit={connect}>
        {#if oauth}
          <p class="notice" role="alert">This provider needs a sign-in in the browser, which Talaria cannot do yet. A password will most likely be refused.</p>
        {:else if !guessed}
          <p class="notice">No settings were found for this address. Your provider’s help pages list them as “IMAP” and “SMTP”.</p>
        {/if}
        <label class="field"><span>Password for {s.email}</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input type="password" bind:value={password} required autofocus={guessed} autocomplete="off" />
          {#if gmail}<small>Gmail needs an app password, not your normal one. <button type="button" class="link" onclick={() => api.openLink("https://myaccount.google.com/apppasswords")}>Create one</button></small>
          {:else}<small>Kept in Windows Credential Manager on this PC.</small>{/if}</label>
        <label class="field"><span>Account name</span><input bind:value={s.name} required autocomplete="off" /></label>
        <details open={!guessed}>
          <summary>Servers{guessed ? `: ${s.incoming.host}, ${s.outgoing.host}` : ""}</summary>
          {@render server("Incoming mail (IMAP)", s.incoming)}
          {@render server("Outgoing mail (SMTP)", s.outgoing)}
        </details>
        {#if refused}
          <div role="alert">
            {#if refused.incoming}<p class="bad">Incoming mail: {refused.incoming.message}</p>{/if}
            {#if refused.outgoing}<p class="bad">Outgoing mail: {refused.outgoing.message}</p>{/if}
          </div>
        {/if}
        <div class="buttons">
          <button type="button" class="tb" disabled={busy} onclick={() => (step = "who")}><Icon name="back" />Back</button>
          <button class="tb main" disabled={busy}>{busy ? "Testing the connection…" : "Test and save"}</button>
        </div>
      </form>
    {/if}
  </div>
</main>

<style>
  main { height: 100%; overflow-y: auto; display: grid; padding: 1.5rem; }
  .card { margin: auto; width: min(29rem, 100%); padding: 2rem; background: var(--bg); border-radius: 12px; }
  h1 { font-size: 1.6rem; line-height: 1.25; letter-spacing: -0.02em; margin-bottom: 1.4rem; }
  form { display: grid; gap: 1.1rem; }
  .notice { padding: 0.7rem 0.9rem; border-radius: var(--r); background: var(--warn); color: var(--warnink); }
  summary { cursor: pointer; overflow-wrap: anywhere; }
  fieldset { display: grid; grid-template-columns: minmax(0, 1fr) 6rem 7.5rem; gap: 0.7rem; margin: 1rem 0 0; padding: 0; border: 0; }
  legend { padding: 0; margin-bottom: 0.4rem; font-weight: 650; }
  .host, .user { grid-column: 1 / -1; }
  .field:nth-of-type(2) { grid-column: 1; }
  .field:nth-of-type(3) { grid-column: 2 / -1; }
  .bad { overflow-wrap: anywhere; }
  .buttons { display: flex; justify-content: space-between; gap: 0.5rem; }
</style>
