<script lang="ts">
  import { tick, untrack } from "svelte";
  import { api, mailUrl, reason, type Account, type Action, type Line, type Opened } from "./api";
  import { fullDate, initials, label, links, size, tone, when, type ReplyMode } from "./format";
  import Icon from "./Icon.svelte";

  type Props = {
    /** The message the list has open. In a conversation, its newest one in this folder. */
    id: number;
    /** Stays the same while the same conversation is open, even when a reply changes `id`. */
    talk: string;
    /** Goes up when mail changed. */
    version: number;
    line: Line | undefined;
    /** Set when there are several accounts. */
    owner: Account | undefined;
    /** The message that is unfolded. */
    shown: number;
    reply: (mode: ReplyMode) => void;
    act: (ids: number[], action: Action, whole?: boolean) => void;
    trash: (ids: number[]) => void;
    back: () => void;
    say: (text: string) => void;
  };
  let { id, talk, version, line, owner, shown = $bindable(), reply, act, trash, back, say }: Props = $props();

  let m = $state.raw<Opened | null>(null);
  let msgs = $state.raw<Line[]>([]);
  /** Unread when the conversation was opened. They stay bold, or nobody could tell what is new. */
  let news = $state.raw(new Set<number>());
  let error = $state("");
  let images = $state(false);
  let unfolded = $state(false);
  let page = $state<HTMLElement>();
  let article = $state<HTMLElement>();

  // The last message stays until the next is ready; a blank in between would flicker.
  let turn = 0;
  async function show(wanted: number) {
    const mine = ++turn;
    error = "";
    try {
      const got = await api.open(wanted);
      if (mine !== turn) return;
      [m, shown, images] = [got, wanted, got.images_allowed];
      await tick();
      if (page) page.scrollTop = 0;
      if (unfolded) article?.scrollIntoView();
    } catch (e) {
      if (mine === turn) [m, error] = [null, reason(e)];
    }
  }
  async function loadThread(first: boolean) {
    const [wanted, of] = [id, talk];
    const got = await api.thread(wanted).catch(() => []);
    if (of !== talk || !got.length) return;
    msgs = got;
    if (first) news = new Set(got.filter((x) => !x.seen).map((x) => x.id));
    else if (shown && !got.some((x) => x.id === shown)) show(wanted);
  }

  let first = true;
  $effect(() => {
    void talk;
    return untrack(() => {
      [unfolded, first] = [false, true];
      loadThread(true);
      show(id);
      // Moving through the list quickly should not mark everything as read.
      const timer = setTimeout(() => {
        first = false;
        if (!line || !line.seen) act([id], "read");
      }, 500);
      return () => clearTimeout(timer);
    });
  });
  $effect(() => {
    void version;
    untrack(() => !first && loadThread(false));
  });
  function unfold(x: Line) {
    show(x.id);
    if (!x.seen) act([x.id], "read", false);
  }

  /** Long conversations show their start and what surrounds the open message. */
  const parts = $derived.by(() => {
    const at = msgs.findIndex((x) => x.id === shown);
    const near = (i: number) => unfolded || i === 0 || (i >= at - 2 && i <= at + 3);
    const hidden = msgs.filter((_, i) => !near(i)).length;
    return hidden < 2 ? { list: msgs, hidden: 0 } : { list: msgs.filter((_, i) => near(i)), hidden };
  });

  async function always() {
    images = true;
    await api.allowImages(m!.from.addr).catch((e) => say(reason(e)));
  }
  const save = (index: number) =>
    api.saveAttachment(shown, index).then((saved) => saved && say("Attachment saved."), (e) => say(reason(e)));
  const everyone = $derived(m ? m.to.length + m.cc.length > 1 : false);
</script>

{#snippet opened(m: Opened)}
  <article bind:this={article}>
    <div class="from">
      <span class="face t{tone(label(m.from))}" aria-hidden="true">{initials(label(m.from))}</span>
      <div>
        <p class="line"><b>{label(m.from)}</b> {#if m.from.name}<span>{m.from.addr}</span>{/if}</p>
        <p class="line"><span>To {m.to.map(label).join(", ") || "nobody"}{m.cc.length ? `, CC ${m.cc.map(label).join(", ")}` : ""}</span></p>
      </div>
      <div class="meta">
        <time>{fullDate(m.date)}</time>
        {#if owner}<span class="owner"><i class="dot c{owner.color}"></i>{owner.name}</span>{/if}
      </div>
    </div>
    {#if m.remote_images && !images}
      <div class="blocked">
        <Icon name="image" />
        <span>Remote images are blocked, so the sender can’t see that you opened this.</span>
        <button type="button" class="tb" onclick={() => (images = true)}>Load once</button>
        <button type="button" class="tb" onclick={always}>Always for this sender</button>
      </div>
    {/if}
    {#if m.text === null}
      <iframe title="Message" sandbox="allow-popups" referrerpolicy="no-referrer" src={mailUrl(shown + (images ? "?images=1" : ""))}></iframe>
    {:else}
      <div class="text">{#each links(m.text) as part}{#if part.url}<button type="button" class="link" onclick={() => api.openLink(part.url!)}>{part.text}</button>{:else}{part.text}{/if}{/each}</div>
    {/if}
    {#if m.files.length}
      <ul>
        {#each m.files as f (f.index)}
          <li><button type="button" class="tb" title="Save {f.name}" onclick={() => save(f.index)}><Icon name="file" /><b>{f.name}</b><small>{size(f.size)}</small></button></li>
        {/each}
      </ul>
    {/if}
    <div class="replies">
      <button type="button" class="tb main" onclick={() => reply("reply")}><Icon name="reply" />Reply</button>
      {#if everyone}<button type="button" class="tb" onclick={() => reply("all")}><Icon name="all" />Reply all</button>{/if}
      <button type="button" class="tb" onclick={() => reply("forward")}><Icon name="forward" />Forward</button>
    </div>
  </article>
{/snippet}

<div class="reader">
  <div class="tools" role="toolbar" aria-label="Message">
    <button type="button" class="ib backb" title="Back to list (Esc)" aria-label="Back to list" onclick={back}><Icon name="back" /></button>
    <button type="button" class="ib" title="Reply (R)" aria-label="Reply" onclick={() => reply("reply")}><Icon name="reply" /></button>
    <button type="button" class="ib" title="Reply all (A)" aria-label="Reply all" onclick={() => reply("all")}><Icon name="all" /></button>
    <button type="button" class="ib" title="Forward (F)" aria-label="Forward" onclick={() => reply("forward")}><Icon name="forward" /></button>
    <span class="gap"></span>
    <button type="button" class={["ib", line?.flagged && "lit"]} title="Star (S)" aria-label={line?.flagged ? "Remove star" : "Star"} onclick={() => act([id], line?.flagged ? "unstar" : "star")}><Icon name="star" /></button>
    <button type="button" class="ib" title="Archive (E)" aria-label="Archive" onclick={() => act([id], "archive")}><Icon name="archive" /></button>
    <button type="button" class="ib" title="Delete (#)" aria-label="Delete" onclick={() => trash([id])}><Icon name="trash" /></button>
  </div>
  {#if error}
    <div class="empty" role="alert"><h2>This message could not be opened</h2><p>{error}</p></div>
  {:else if m}
    {#key shown}
      <div class={["page", m.text === null && "html"]} bind:this={page}>
        <h2>{m.subject || "No subject"}</h2>
        {#if parts.list.some((x) => x.id === shown)}
          {#each parts.list as x, i (x.id)}
            {#if x.id === shown}
              {@render opened(m)}
            {:else}
              <button type="button" class={["old", (!x.seen || news.has(x.id)) && "new"]} onclick={() => unfold(x)}>
                <b>{label(x.from)}</b><span>{x.snippet}</span>{#if x.files}<Icon name="clip" />{/if}<time>{when(x.date)}</time></button>
            {/if}
            {#if i === 0 && parts.hidden}
              <button type="button" class="old fold" onclick={() => (unfolded = true)}>Show {parts.hidden} more messages</button>
            {/if}
          {/each}
        {:else}
          {@render opened(m)}
        {/if}
      </div>
    {/key}
  {/if}
</div>

<style>
  .reader { height: 100%; display: flex; flex-direction: column; }
  .tools { display: flex; align-items: center; gap: 0.15rem; padding: 0.45rem 0.8rem; border-bottom: 1px solid var(--line); }
  .page { flex: 1; min-height: 0; overflow-y: auto; padding: 0 clamp(1rem, 2.6vw, 2.2rem) 2rem; animation: enter 160ms var(--ease); }
  /* HTML mail scrolls inside its own frame, so the frame takes the height that is left. */
  .html, .html article { display: flex; flex-direction: column; }
  .html { padding-bottom: 1rem; }
  .html article { flex: 1 0 auto; }
  article + .old { margin-top: 1.2rem; }
  .old { display: flex; align-items: center; gap: 0.75rem; width: 100%; min-height: 2.7rem; padding: 0.3rem 0.2rem; border: 0; border-bottom: 1px solid var(--line); background: none; text-align: left; flex: none; }
  .old:hover { background: var(--hover); }
  .old b { flex: 0 1 auto; max-width: 40%; font-weight: 550; }
  .old span { flex: 1; color: var(--dim); }
  .old b, .old span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .old time { flex: none; align-self: center; }
  .old :global(.i) { width: 1rem; height: 1rem; color: var(--dim); }
  .old.new b, .old.new time { font-weight: 680; color: var(--ink); }
  .fold { color: var(--dim); }
  .old + article { padding-top: 1.1rem; }
  @keyframes enter { from { opacity: 0; transform: translateY(8px); } }
  h2 { margin: 1.2rem 0 1.1rem; font-size: 1.6rem; line-height: 1.22; font-weight: 650; letter-spacing: -0.02em; text-wrap: balance; overflow-wrap: anywhere; }
  .from { display: grid; grid-template-columns: 2.3rem minmax(0, 1fr) auto; gap: 0 0.75rem; align-items: center; margin-bottom: 1.1rem; }
  .line { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line span, time { color: var(--dim); }
  time { font-size: 0.93rem; }
  .meta { align-self: start; display: grid; justify-items: end; }
  .owner { display: inline-flex; align-items: center; gap: 0.4rem; font-size: 0.93rem; color: var(--dim); }
  .blocked { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem 0.7rem; padding: 0.6rem 0.8rem; margin-bottom: 1rem; background: var(--soft); border-radius: var(--r); }
  .blocked span { flex: 1 1 14rem; }
  .text { max-width: 72ch; white-space: pre-wrap; overflow-wrap: anywhere; }
  .link { display: inline; }
  iframe { flex: 1; min-height: 18rem; width: 100%; border: 0; border-radius: var(--r); background: #fff; color-scheme: light; }
  ul { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-top: 1.2rem; }
  li { max-width: 100%; }
  li .tb { max-width: 100%; }
  li b { font-weight: 550; overflow: hidden; text-overflow: ellipsis; }
  li small { color: var(--dim); font-size: 0.93rem; }
  .replies { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-top: 1.2rem; }
  .backb { display: none; }
  @media (max-width: 1000px) { .backb { display: inline-grid; } }
</style>
