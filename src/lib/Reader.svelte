<script lang="ts">
  import { api, mailUrl, reason, type Action, type Line, type Opened } from "./api";
  import { fullDate, initials, label, links, size, tone, type ReplyMode } from "./format";
  import Icon from "./Icon.svelte";

  type Props = {
    id: number;
    line: Line | undefined;
    reply: (mode: ReplyMode) => void;
    act: (ids: number[], action: Action) => void;
    trash: (ids: number[]) => void;
    back: () => void;
    say: (text: string) => void;
  };
  let { id, line, reply, act, trash, back, say }: Props = $props();

  let m = $state.raw<Opened | null>(null);
  let shown = $state(0);
  let error = $state("");
  let images = $state(false);
  let page = $state<HTMLElement>();

  $effect(() => {
    const wanted = id;
    error = "";
    // The last message stays until the next is ready; a blank in between would flicker.
    api.open(wanted).then(
      (got) => {
        if (wanted !== id) return;
        [m, shown, images] = [got, wanted, got.images_allowed];
        if (page) page.scrollTop = 0;
      },
      (e) => { if (wanted === id) [m, error] = [null, reason(e)]; },
    );
  });
  // Moving through the list quickly should not mark everything as read.
  $effect(() => {
    if (shown !== id || !line || line.seen) return;
    const timer = setTimeout(() => act([id], "read"), 400);
    return () => clearTimeout(timer);
  });

  async function always() {
    images = true;
    await api.allowImages(m!.from.addr).catch((e) => say(reason(e)));
  }
  const save = (index: number) =>
    api.saveAttachment(shown, index).then((saved) => saved && say("Attachment saved."), (e) => say(reason(e)));
  const everyone = $derived(m ? m.to.length + m.cc.length > 1 : false);
</script>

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
        <header>
          <h2>{m.subject || "No subject"}</h2>
          <div class="from">
            <span class="face t{tone(label(m.from))}" aria-hidden="true">{initials(label(m.from))}</span>
            <div>
              <p class="line"><b>{label(m.from)}</b> {#if m.from.name}<span>{m.from.addr}</span>{/if}</p>
              <p class="line"><span>To {m.to.map(label).join(", ") || "nobody"}{m.cc.length ? `, CC ${m.cc.map(label).join(", ")}` : ""}</span></p>
            </div>
            <time>{fullDate(m.date)}</time>
          </div>
          {#if m.remote_images && !images}
            <div class="blocked">
              <Icon name="image" />
              <span>Remote images are blocked, so the sender can’t see that you opened this.</span>
              <button type="button" class="tb" onclick={() => (images = true)}>Load once</button>
              <button type="button" class="tb" onclick={always}>Always for this sender</button>
            </div>
          {/if}
        </header>
        {#if m.text === null}
          <iframe title="Message" sandbox="allow-popups" referrerpolicy="no-referrer" src={mailUrl(shown + (images ? "?images=1" : ""))}></iframe>
        {:else}
          <div class="text">{#each links(m.text) as part}{#if part.url}<button type="button" class="link" onclick={() => api.openLink(part.url!)}>{part.text}</button>{:else}{part.text}{/if}{/each}</div>
        {/if}
        <footer>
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
        </footer>
      </div>
    {/key}
  {/if}
</div>

<style>
  .reader { height: 100%; display: flex; flex-direction: column; }
  .tools { display: flex; align-items: center; gap: 0.15rem; padding: 0.45rem 0.8rem; border-bottom: 1px solid var(--line); }
  .page { flex: 1; min-height: 0; overflow-y: auto; padding: 0 clamp(1rem, 2.6vw, 2.2rem) 2rem; animation: enter 160ms var(--ease); }
  /* HTML mail scrolls inside its own frame, so the frame takes the height that is left. */
  .html { display: flex; flex-direction: column; padding-bottom: 1rem; }
  @keyframes enter { from { opacity: 0; transform: translateY(8px); } }
  h2 { margin: 1.2rem 0 1.1rem; font-size: 1.6rem; line-height: 1.22; font-weight: 650; letter-spacing: -0.02em; text-wrap: balance; overflow-wrap: anywhere; }
  .from { display: grid; grid-template-columns: 2.3rem minmax(0, 1fr) auto; gap: 0 0.75rem; align-items: center; margin-bottom: 1.1rem; }
  .line { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line span, time { color: var(--dim); }
  time { align-self: start; font-size: 0.93rem; }
  .blocked { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem 0.7rem; padding: 0.6rem 0.8rem; margin-bottom: 1rem; background: var(--soft); border-radius: var(--r); }
  .blocked span { flex: 1 1 14rem; }
  .text { max-width: 72ch; white-space: pre-wrap; overflow-wrap: anywhere; }
  .link { display: inline; }
  iframe { flex: 1; min-height: 12rem; width: 100%; border: 0; border-radius: var(--r); background: #fff; color-scheme: light; }
  footer { margin-top: 1.2rem; }
  ul { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-bottom: 1rem; }
  li { max-width: 100%; }
  li .tb { max-width: 100%; }
  li b { font-weight: 550; overflow: hidden; text-overflow: ellipsis; }
  li small { color: var(--dim); font-size: 0.93rem; }
  .replies { display: flex; flex-wrap: wrap; gap: 0.5rem; }
  .backb { display: none; }
  @media (max-width: 1000px) { .backb { display: inline-grid; } }
</style>
