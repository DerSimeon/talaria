<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { api, refusal, type Profile, type Refused } from "./api";

  let { profile, added, close }: { profile: Profile; added: (id: number) => void; close: () => void } = $props();

  const broken = $derived(profile.signature.state === "broken");
  let rows = $state(untrack(() => profile.accounts.map((a, index) => ({
    index, name: a.name, from_name: a.from_name, email: a.email, password: "", outgoing_password: "",
    on: profile.signature.state !== "broken", state: "" as "" | "busy" | "done", refused: null as Refused | null,
  }))));
  let busy = $state(false);
  let last = $state(0);
  const chosen = $derived(rows.filter((r) => r.on && r.state !== "done"));
  onDestroy(() => void api.closeProfile());

  const SIGNED = {
    unsigned: "Not signed. Only import it if you know where it came from.",
    unchecked: "Signed in a way Talaria cannot check. Only import it if you know where it came from.",
    broken: "This profile was changed after it was signed, so it cannot be imported. Get a new copy from your provider.",
    trusted: "Signed by",
    unknown: "Signed, but Windows does not know the signer. Only import it if you know where it came from. The signer calls itself",
  };
  async function run(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    // One after the other: a sign-in in the browser needs all the attention.
    for (const r of chosen) {
      [r.state, r.refused] = ["busy", null];
      const { index, name, from_name, email, password, outgoing_password } = r;
      try {
        last = await api.importAccount({ index, name, from_name, email: email.trim(), password, outgoing_password });
        [r.state, r.password, r.outgoing_password] = ["done", "", ""];
      } catch (e) {
        [r.state, r.refused] = ["", refusal(e)];
      }
    }
    busy = false;
    if (!chosen.length && last) added(last);
  }
  const leave = () => (last ? added(last) : close());
</script>

<main>
  <form class="card" onsubmit={run}>
    <h1>{profile.name || "Email profile"}</h1>
    {#if profile.organization}<p class="hint">{profile.organization}</p>{/if}
    <p class={["seal", profile.signature.state]} role={broken ? "alert" : undefined}>{SIGNED[profile.signature.state]}{#if "signer" in profile.signature}{" "}<b>{profile.signature.signer || "nothing"}</b>.{/if}</p>
    <ul>
      {#each rows as r, i (r.index)}
        {const a = $derived(profile.accounts[i]!)}
        <li>
          <label class="tick"><input type="checkbox" bind:checked={r.on} disabled={busy || broken || r.state === "done"} />
            <span><b>{r.name || r.email || "Email account"}</b>{#if r.state === "done"}{" added"}{/if}<small>{a.email || "No address in the profile"}</small></span></label>
          {#if r.on && r.state !== "done"}
            <dl>
              <dt>{a.protocol === "imap" ? "IMAP" : "POP3"}</dt><dd>{a.incoming.host}:{a.incoming.port}{#if a.incoming.user}, {a.incoming.user}{/if}</dd>
              <dt>SMTP</dt><dd>{a.outgoing.host}:{a.outgoing.port}{#if a.outgoing.user}, {a.outgoing.user}{:else}, no sign-in{/if}</dd>
              {#if a.has_incoming && !a.provider}<dt>Password</dt><dd><span aria-label="In the profile, hidden">••••••••</span></dd>{/if}
              {#if a.has_outgoing && !a.provider}<dt>For sending</dt><dd><span aria-label="In the profile, hidden">••••••••</span></dd>{/if}
            </dl>
            {#if a.note}<p class="hint">{a.note}</p>{/if}
            {#if !a.email}<label class="field"><span>Email address</span><input type="email" bind:value={r.email} required disabled={busy} autocomplete="off" spellcheck="false" /></label>{/if}
            {#if !a.from_name}<label class="field"><span>Your name</span><input bind:value={r.from_name} disabled={busy} autocomplete="off" /></label>{/if}
            {#if a.provider}<p class="hint">This account signs in with your browser.</p>
            {:else}
              {#if !a.has_incoming || r.refused?.incoming?.kind === "auth"}
                <label class="field"><span>Password for {r.email || "this account"}</span><input type="password" bind:value={r.password} required={!a.has_incoming} disabled={busy} autocomplete="off" />
                  {#if a.has_incoming}<small>The one in the profile was refused.</small>{/if}</label>
              {/if}
              {#if (!a.has_outgoing && !a.one_password) || r.refused?.outgoing?.kind === "auth"}
                <label class="field"><span>Password for sending</span><input type="password" bind:value={r.outgoing_password} disabled={busy} autocomplete="off" />
                  <small>Leave empty if it is the same.</small></label>
              {/if}
            {/if}
            {#if r.refused?.incoming}<p class="bad" role="alert">Incoming mail: {r.refused.incoming.message}</p>{/if}
            {#if r.refused?.outgoing}<p class="bad" role="alert">Outgoing mail: {r.refused.outgoing.message}</p>{/if}
          {/if}
        </li>
      {/each}
    </ul>
    <div class="buttons">
      {#if busy && rows.some((r, i) => r.state === "busy" && profile.accounts[i]?.provider)}<button type="button" class="tb" onclick={() => api.cancelSignIn()}>Cancel sign-in</button>
      {:else}<button type="button" class="tb" disabled={busy} onclick={leave}>{last ? "Done" : "Cancel"}</button>{/if}
      {#if !broken}<button class="tb main" disabled={busy || !chosen.length}>{busy ? "Testing the connection…" : chosen.length > 1 ? `Test and add ${chosen.length} accounts` : "Test and add account"}</button>{/if}
    </div>
  </form>
</main>

<style>
  main { height: 100%; overflow-y: auto; display: grid; padding: 1.5rem; }
  .card { margin: auto; width: min(33rem, 100%); padding: 2rem; background: var(--bg); border-radius: 12px; }
  h1 { font-size: 1.6rem; line-height: 1.25; letter-spacing: -0.02em; overflow-wrap: anywhere; }
  .seal { margin-top: 1rem; padding: 0.7rem 0.9rem; border-radius: var(--r); background: var(--warn); color: var(--warnink); overflow-wrap: anywhere; }
  .seal.trusted { background: var(--soft); color: var(--ink); }
  .seal.broken { background: none; border: 1px solid var(--bad); color: var(--bad); font-weight: 600; }
  li { display: grid; gap: 0.8rem; padding: 1.2rem 0; border-bottom: 1px solid var(--line); }
  li > :not(.tick) { margin-left: 1.7rem; }
  dl { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 0.15rem 1rem; }
  dt { color: var(--dim); }
  dd { margin: 0; overflow-wrap: anywhere; }
  .bad { overflow-wrap: anywhere; }
  .buttons { display: flex; justify-content: space-between; gap: 0.5rem; margin-top: 1.4rem; }
</style>
