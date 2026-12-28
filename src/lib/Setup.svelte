<script lang="ts">
  import { onMount } from "svelte";
  import { api, refusal, type Profile, type Provider, type Refused, type Server, type Settings } from "./api";
  import Icon from "./Icon.svelte";

  let { added, cancel, opened }: { added: (id: number) => void; cancel?: () => void; opened: (p: Profile) => void } = $props();

  let step = $state<"who" | "servers">("who");
  let busy = $state(false);
  let guessed = $state(false);
  let oauth = $state(false);
  let password = $state("");
  let refused = $state<Refused | null>(null);
  let providers = $state.raw<Provider[]>([]);
  onMount(() => void api.providers().then((p) => (providers = p)));
  const blank = (port: number): Server => ({ host: "", port, tls: "implicit", user: "" });
  let s = $state<Settings>({ name: "", from_name: "", email: "", protocol: "imap", provider: null, leave_on_server: true, incoming: blank(993), outgoing: blank(465) });
  /** Settings found for each kind of server, or what was typed. */
  let known = $state<Record<Settings["protocol"], Server>>({ imap: blank(993), pop3: blank(995) });
  const gmail = $derived(/(^|\.)(gmail|googlemail)\.com$/i.test(s.incoming.host));
  const service = $derived(providers.find((p) => p.id === s.provider));

  async function find(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    s.email = s.email.trim();
    const found = await api.detect(s.email).catch(() => null);
    guessed = !!found;
    oauth = !!found?.needs_oauth;
    known = { imap: found?.imap ?? { ...blank(993), user: s.email }, pop3: found?.pop3 ?? { ...blank(995), user: s.email } };
    s.protocol = found && !found.imap ? "pop3" : "imap";
    s.incoming = known[s.protocol];
    s.outgoing = found?.outgoing ?? { ...blank(465), user: s.email };
    s.provider = found?.provider ?? null;
    const site = s.email.split("@")[1]?.split(".")[0] ?? "";
    s.name ||= site.charAt(0).toUpperCase() + site.slice(1);
    refused = null;
    [busy, step] = [false, "servers"];
  }
  function speak(protocol: Settings["protocol"]) {
    known[s.protocol] = $state.snapshot(s.incoming);
    s.protocol = protocol;
    s.incoming = known[protocol];
  }
  async function connect(e: SubmitEvent) {
    e.preventDefault();
    [busy, refused] = [true, null];
    try {
      const id = await (s.provider ? api.signIn($state.snapshot(s)) : api.addAccount($state.snapshot(s), password));
      password = "";
      added(id);
    } catch (e) {
      refused = refusal(e);
    } finally {
      busy = false;
    }
  }
  async function pick() {
    refused = null;
    try {
      const p = await api.pickProfile();
      if (p) opened(p);
    } catch (e) {
      refused = refusal(e);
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
        <p class="hint">Talaria asks your mail domain and Mozilla’s public directory for the server settings. They see the part after the @, never your full address. If neither knows it, Microsoft is asked the same way.</p>
        <p class="or"><button type="button" class="tb" disabled={busy} onclick={pick}><Icon name="file" />Import an Apple profile</button><small>Or drop a .mobileconfig file on this window.</small></p>
        {#if refused?.incoming}<p class="bad" role="alert">{refused.incoming.message}</p>{/if}
      </form>
    {:else}
      <form onsubmit={connect}>
        {#if oauth}
          <p class="notice" role="alert">This provider wants a sign-in in the browser that Talaria does not support. A password will most likely be refused.</p>
        {:else if !guessed}
          <p class="notice">No settings were found for this address. Your provider’s help pages list them as “IMAP” and “SMTP”. If your organisation uses Microsoft 365, choose that under Servers.</p>
        {/if}
        {#if service}
          <p>{service.name} asks for your password on its own page, in your browser. Talaria never sees it.</p>
          {#if !service.ready}<p class="notice" role="alert">This build of Talaria is not registered with {service.name} yet, so signing in does not work.</p>{/if}
        {:else}
        <label class="field"><span>Password for {s.email}</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input type="password" bind:value={password} required autofocus={guessed} autocomplete="off" />
          {#if gmail}<small>Gmail needs an app password, not your normal one. <button type="button" class="link" onclick={() => api.openLink("https://myaccount.google.com/apppasswords")}>Create one</button></small>
          {:else}<small>Kept in Windows Credential Manager on this PC.</small>{/if}</label>
        {/if}
        <label class="field"><span>Account name</span><input bind:value={s.name} required autocomplete="off" /></label>
        <details open={!guessed}>
          <summary>Servers{guessed ? `: ${s.incoming.host}, ${s.outgoing.host}` : ""}</summary>
          <div class="kinds">
            <label class="field"><span>Kind of account</span>
              <select value={s.protocol} disabled={busy} onchange={(e) => speak(e.currentTarget.value as Settings["protocol"])}><option value="imap">IMAP: mail stays in sync</option><option value="pop3">POP3: download only</option></select></label>
            <label class="field"><span>Sign in with</span>
              <select value={s.provider ?? ""} disabled={busy} onchange={(e) => (s.provider = e.currentTarget.value || null)}><option value="">Password</option>{#each providers as p (p.id)}<option value={p.id}>{p.name}, in the browser</option>{/each}</select></label>
          </div>
          {#if s.protocol === "pop3"}
            <label class="tick"><input type="checkbox" bind:checked={s.leave_on_server} disabled={busy} /><span>Leave mail on the server<small>{s.leave_on_server ? "Other devices can still get it." : "Once it is on this PC, it is deleted from the server. Then this is the only copy."}</small></span></label>
          {/if}
          {@render server(`Incoming mail (${s.protocol === "imap" ? "IMAP" : "POP3"})`, s.incoming)}
          {@render server("Outgoing mail (SMTP)", s.outgoing)}
        </details>
        {#if refused}
          <div role="alert">
            {#if refused.incoming}<p class="bad">Incoming mail: {refused.incoming.message}</p>{/if}
            {#if refused.outgoing}<p class="bad">Outgoing mail: {refused.outgoing.message}</p>{/if}
          </div>
        {/if}
        <div class="buttons">
          {#if busy && s.provider}<button type="button" class="tb" onclick={() => api.cancelSignIn()}>Cancel</button>
          {:else}<button type="button" class="tb" disabled={busy} onclick={() => (step = "who")}><Icon name="back" />Back</button>{/if}
          <button class="tb main" disabled={busy || (!!service && !service.ready)}>{service ? (busy ? "Waiting for your browser…" : `Sign in with ${service.name}`) : busy ? "Testing the connection…" : "Test and save"}</button>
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
  fieldset .field:nth-of-type(2) { grid-column: 1; }
  fieldset .field:nth-of-type(3) { grid-column: 2 / -1; }
  .bad { overflow-wrap: anywhere; }
  .or { display: grid; gap: 0.3rem; justify-items: start; padding-top: 1.1rem; border-top: 1px solid var(--line); }
  .or small { color: var(--dim); font-size: 0.93rem; }
  .kinds { display: grid; gap: 0.7rem; margin-top: 1rem; }
  .tick { margin-top: 0.8rem; }
  .buttons { display: flex; justify-content: space-between; gap: 0.5rem; }
</style>
