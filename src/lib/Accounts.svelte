<script lang="ts">
  import type { Account } from "./api";
  import { initials } from "./format";
  import Icon from "./Icon.svelte";

  type Props = {
    mode: "rail" | "list" | "menu"; accounts: Account[]; account: number; unread: Map<number, number>;
    show: (account: number) => void; add: () => void;
  };
  let { mode, accounts, account, unread, show, add }: Props = $props();

  const several = $derived(accounts.length > 1);
  const all = $derived([...unread.values()].reduce((a, b) => a + b, 0));
  const me = $derived(accounts.find((a) => a.id === account));
  const short = (n: number) => (n > 99 ? "99+" : n);
  /** Every account and, if there are several, all of them together. */
  const rows = $derived([
    ...(several ? [{ id: 0, name: "All inboxes", mail: "Everything in one list", color: "", n: all, bad: false }] : []),
    ...accounts.map((a) => ({ id: a.id, name: a.name, mail: a.email, color: `c${a.color}`, n: unread.get(a.id) ?? 0, bad: a.status.fail?.kind === "auth" })),
  ]);
</script>

{#snippet count(r: (typeof rows)[number])}
  {#if r.bad}<span class="n">Sign in</span>{:else if r.n}<span class="n" aria-label="{r.n} unread">{short(r.n)}</span>{/if}
{/snippet}

{#if mode === "rail"}
  <nav class="rail" aria-label="Accounts">
    {#each rows as r, i (r.id)}
      <button type="button" class={r.color} title="{r.id ? r.mail : 'All accounts'} (Ctrl {i + 1})" aria-current={r.id === account} onclick={() => show(r.id)}>
        <span class="badge">{#if r.id}{initials(r.name)[0]}{:else}<Icon name="inbox" />{/if}</span>
        {#if r.bad}<sup title="Sign in again">!</sup>{:else if r.n}<sup>{short(r.n)}</sup>{/if}
        <span class="name">{r.id ? r.name : "All"}</span>
      </button>
    {/each}
    <button type="button" class="ib" title="Add account" aria-label="Add account" onclick={add}><Icon name="plus" /></button>
  </nav>
{:else if mode === "list"}
  <nav class="names" aria-label="Accounts">
    {#each rows as r, i (r.id)}
      <button type="button" title="Ctrl {i + 1}" aria-current={r.id === account} onclick={() => show(r.id)}>
        <i class="dot {r.color}"></i><span class="t"><span>{r.name}</span><small>{r.mail}</small></span>{@render count(r)}</button>
    {/each}
    <button type="button" class="add" onclick={add}><Icon name="plus" />Add account</button>
  </nav>
{:else}
  <button type="button" class="now" popovertarget="accounts" aria-label="Switch account, now {me?.name ?? 'All inboxes'}">
    <span class="stack">{#each me ? [me] : accounts.slice(0, 4) as a (a.id)}<i class="dot c{a.color}"></i>{/each}</span><b>{me?.name ?? "All inboxes"}</b><Icon name="down" /></button>
  <div id="accounts" class="menu" popover>
    {#each rows as r, i (r.id)}
      <button type="button" aria-current={r.id === account} popovertarget="accounts" popovertargetaction="hide" onclick={() => show(r.id)}>
        <i class="dot {r.color}"></i><b>{r.name}</b>{@render count(r)}<kbd>Ctrl {i + 1}</kbd><small>{r.mail}</small></button>
    {/each}
    <button type="button" class="add" popovertarget="accounts" popovertargetaction="hide" onclick={add}><Icon name="plus" /><span>Add account</span></button>
  </div>
{/if}

<style>
  .rail { display: flex; flex-direction: column; align-items: center; gap: 0.4rem; width: 4.7rem; padding: 4px; overflow-y: auto; scrollbar-width: none; }
  .rail > .ib { width: 2.7rem; height: 2.7rem; color: var(--dim); }
  .rail button:not(.ib) { position: relative; display: grid; justify-items: center; gap: 0.2rem; width: 100%; padding: 0.35rem 0; border: 0; border-radius: var(--r); background: none; color: var(--dim); font-size: 0.87rem; flex: none; }
  .rail button:not([class*="c"]) { --me: light-dark(#43474f, #d3d6dd); }
  .badge { display: grid; place-items: center; width: 2.7rem; height: 2.7rem; margin: 4px; border-radius: 14px; font-weight: 650; font-size: 1.1rem; background: var(--me); color: light-dark(#fff, #15161a); }
  .name { max-width: 100%; line-height: 1.2; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; }
  .rail button[aria-current="true"] { color: var(--ink); font-weight: 650; }
  .rail button[aria-current="true"] .badge { box-shadow: 0 0 0 2px var(--tone), 0 0 0 4px var(--me); }
  sup { position: absolute; top: 0.1rem; right: 0.35rem; min-width: 1.35rem; height: 1.35rem; padding: 0 0.3rem; border-radius: 9px; background: var(--ink); color: var(--bg); box-shadow: 0 0 0 2px var(--tone); font-size: 0.87rem; line-height: 1.35rem; font-weight: 650; text-align: center; }
  .dot:not([class*="c"]) { background: var(--dim); }
  .t { display: grid; line-height: 1.3; }
  .t > * { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  small { font-size: 0.87rem; font-weight: 400; color: var(--dim); }
  .add { color: var(--dim); }
  .now { display: flex; align-items: center; gap: 0.6rem; max-width: 15rem; min-height: 2.4rem; padding: 0.2rem 0.7rem; border: 0; border-radius: var(--r); background: var(--bg); white-space: nowrap; flex: none; anchor-name: --now; }
  .now:hover { background: color-mix(in oklab, var(--ink) 5%, var(--bg)); }
  .now b { font-weight: 650; overflow: hidden; text-overflow: ellipsis; }
  .now > :global(.i) { width: 1.1rem; height: 1.1rem; color: var(--dim); }
  .stack { display: flex; }
  .stack .dot { width: 0.7rem; height: 0.7rem; margin-right: -0.2rem; box-shadow: 0 0 0 2px var(--bg); }
  .stack .dot:last-child { margin: 0; }
  #accounts { position-anchor: --now; top: anchor(bottom); left: anchor(left); margin-top: 0.3rem; width: min(23rem, calc(100vw - 1.4rem)); }
  #accounts button { display: grid; grid-template-columns: 1.25rem minmax(0, 1fr) auto auto; gap: 0 0.7rem; }
  #accounts .dot { justify-self: center; }
  #accounts b { font-weight: 550; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  #accounts kbd { grid-column: 4; border: 0; padding: 0; color: var(--dim); font-size: 0.87rem; }
  #accounts small { grid-column: 2; overflow: hidden; text-overflow: ellipsis; }
</style>
