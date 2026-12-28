<script lang="ts">
  import { onMount } from "svelte";
  import { api, mailUrl, reason, type Shown } from "./api";
  import { size, tree } from "./format";
  import { passKeys } from "./frame";
  import Icon from "./Icon.svelte";
  import Tree from "./Tree.svelte";

  type Props = { id: number; index: number; name: string; close: () => void; say: (text: string) => void };
  let { id, index, name, close, say }: Props = $props();

  /** Where we are in archives: position and name at every level. */
  let trail = $state.raw<{ index: number; name: string }[]>([]);
  let shown = $state.raw<Shown | null>(null);
  let error = $state("");
  let real = $state(false);
  let box = $state<HTMLDialogElement>();
  const spec = $derived({ id, index, path: trail.map((t) => t.index) });
  const url = $derived(mailUrl(`file/${id}/${index}/${spec.path.join(".")}`));
  const here = $derived(trail.at(-1)?.name ?? name);
  const root = $derived(shown?.kind === "zip" ? tree(shown.entries) : null);

  let turn = 0;
  async function go(to: typeof trail) {
    const mine = ++turn;
    [trail, shown, error, real] = [to, null, "", false];
    try {
      const got = await api.showFile(spec);
      if (mine === turn) shown = got;
    } catch (e) {
      if (mine === turn) error = reason(e);
    }
  }
  onMount(() => {
    box?.showModal();
    go([]);
    return () => void api.closeFile();
  });
  const save = () => api.saveFile(spec).then((saved) => saved && say("Attachment saved."), (e) => (error = reason(e)));
  const back = () => (trail.length ? go(trail.slice(0, -1)) : box?.close());
  const lost = (what: string) => (error = `This ${what} cannot be played here. Save it to open it in another app.`);

  function pdf(at: HTMLElement) {
    let stop = () => {};
    let gone = false;
    Promise.all([import("./pdf"), api.fileBytes(spec)]).then(
      ([{ showPdf }, data]) => { if (!gone) stop = showPdf(data, at, (e) => (error = (e as Error)?.name === "PasswordException" ? "This PDF is protected with a password. Save it to open it in another app." : "This PDF is damaged and cannot be shown.")); },
      (e) => (error = reason(e)),
    );
    return () => { gone = true; stop(); };
  }
</script>

<dialog bind:this={box} aria-label="Preview of {here}" onclose={close} oncancel={(e) => { if (trail.length) { e.preventDefault(); back(); } }}
  onkeydown={(e) => { if (e.key === "Escape" && !e.isTrusted) back(); }}>
  <header>
    {#if trail.length}<button type="button" class="ib" title="Back to {trail.at(-2)?.name ?? name} (Esc)" aria-label="Back to {trail.at(-2)?.name ?? name}" onclick={back}><Icon name="back" /></button>{/if}
    <h2 title={[name, ...trail.map((t) => t.name)].join(" / ")}>{here}</h2>
    {#if shown}<span class="hint">{size(shown.size)}</span>{/if}
    <span class="gap"></span>
    <button type="button" class="tb" onclick={save}><Icon name="save" />Save as</button>
    <button type="button" class="ib" title="Close (Esc)" aria-label="Close" onclick={() => box?.close()}><Icon name="close" /></button>
  </header>
  {#if shown?.cut}<p class="note">Only the beginning is shown. Save the file to see everything.</p>{/if}
  {#if shown?.unsafe_names}<p class="note">{shown.unsafe_names > 1 ? `${shown.unsafe_names} files are` : "One file is"} hidden, because {shown.unsafe_names > 1 ? "their names point" : "its name points"} outside the archive.</p>{/if}
  {#if error}
    <div class="empty" role="alert"><h2>No preview</h2><p>{error}</p><button type="button" class="tb main" onclick={save}>Save as</button></div>
  {:else if !shown}
    <div class="body wait" role="status" aria-label="Opening"></div>
  {:else if shown.kind === "image"}
    <button type="button" class={["body image", real && "real"]} title={real ? "Fit to window" : "Show at full size"} aria-label={real ? "Fit to window" : "Show at full size"} onclick={() => (real = !real)}><img src={url} alt={here} onerror={() => (error = "This picture is damaged or of a kind that cannot be shown.")} /></button>
  {:else if shown.kind === "video"}
    <!-- svelte-ignore a11y_media_has_caption -->
    <div class="body image"><video src={url} controls onerror={() => lost("video")}></video></div>
  {:else if shown.kind === "audio"}
    <div class="body image"><audio src={url} controls onerror={() => lost("recording")}></audio></div>
  {:else if shown.kind === "pdf"}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="body pdf" role="document" tabindex="0" {@attach pdf}></div>
  {:else if shown.page !== null}
    <iframe class="body" title={here} sandbox="allow-same-origin allow-popups" srcdoc={shown.page} onload={(e) => passKeys(e.currentTarget as HTMLIFrameElement)}></iframe>
  {:else if shown.text !== null}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class={["body text", shown.kind === "code" && "code"]} role="document" tabindex="0">
      {#if shown.kind === "code"}<pre class="lines" aria-hidden="true">{shown.text.split("\n").map((_, i) => i + 1).join("\n")}</pre>{/if}
      <pre>{shown.text}</pre>
    </div>
  {:else if root}
    <div class="body">
      {#if root.files.length || root.folders.length}<Tree folder={root} top open={(i, n) => go([...trail, { index: i, name: n }])} />{:else}<div class="empty"><h2>This archive is empty</h2></div>{/if}
    </div>
  {:else}
    <div class="empty"><h2>No preview for this kind of file</h2><p>Save it to open it in another app. Only open files from people you trust.</p><button type="button" class="tb main" onclick={save}>Save as</button></div>
  {/if}
</dialog>

<style>
  dialog { width: min(64rem, calc(100vw - 32px)); height: calc(100vh - 48px); max-width: none; max-height: none; padding: 0; overflow: hidden; }
  dialog[open] { display: flex; flex-direction: column; animation: rise 160ms var(--ease); }
  @keyframes rise { from { opacity: 0; transform: translateY(calc(10px * var(--rise))); } }
  header { display: flex; align-items: center; gap: 0.7rem; padding: 0.55rem 0.6rem 0.55rem 1.1rem; border-bottom: 1px solid var(--line); }
  header h2 { margin: 0; font-size: 1.05rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  header .hint { white-space: nowrap; }
  .note { padding: 0.5rem 1.1rem; background: var(--warn); color: var(--warnink); }
  .body { flex: 1; min-height: 0; width: 100%; overflow: auto; border: 0; }
  .body:focus-visible { outline-offset: -3px; }
  .image { display: grid; place-items: center; padding: 1rem; background: var(--soft); cursor: default; }
  button.image { cursor: zoom-in; }
  .image :is(img, video) { max-width: 100%; max-height: calc(100vh - 9rem); }
  .image img { background: repeating-conic-gradient(#0000 0 25%, #8882 0 50%) 0 / 16px 16px; }
  .image.real { place-items: start; cursor: zoom-out; }
  .image.real img { max-width: none; max-height: none; }
  audio { width: min(32rem, 100%); }
  iframe { background: #fff; color-scheme: light; }
  .text { display: flex; padding: 1rem 1.2rem; }
  pre { margin: 0; font: 0.93rem/1.55 "Cascadia Mono", Consolas, monospace; tab-size: 4; }
  .text:not(.code) pre { white-space: pre-wrap; overflow-wrap: anywhere; }
  .lines { flex: none; padding-right: 1.1rem; text-align: right; color: var(--dim); user-select: none; }
  .pdf { background: var(--soft); padding: 1rem 0; }
  .pdf :global(.sheet) { position: relative; margin: 0 auto 1rem; background: #fff; color: #1d1e20; overflow: hidden; }
  .pdf :global(canvas) { display: block; width: 100%; height: 100%; }
  .pdf :global(.textLayer) { position: absolute; inset: 0; overflow: clip; line-height: 1; text-size-adjust: none; transform-origin: 0 0; --min-font-size: 1; --text-scale-factor: calc(var(--total-scale-factor) * var(--min-font-size)); --min-font-size-inv: calc(1 / var(--min-font-size)); }
  .pdf :global(.textLayer :is(span, br)) { position: absolute; color: transparent; white-space: pre; cursor: text; transform-origin: 0% 0%; min-width: auto; }
  .pdf :global(.textLayer > :not(.markedContent)), .pdf :global(.textLayer .markedContent span:not(.markedContent)) { --font-height: 0; --scale-x: 1; --rotate: 0deg; font-size: calc(var(--text-scale-factor) * var(--font-height)); transform: rotate(var(--rotate)) scaleX(var(--scale-x)) scale(var(--min-font-size-inv)); }
  .pdf :global(.textLayer .markedContent) { display: contents; }
  .pdf :global(.textLayer ::selection) { background: #2461c455; }
  .wait { animation: pulse 1s ease-in-out 200ms infinite alternate both; background: var(--soft); }
  @keyframes pulse { from { opacity: 0.3; } }
</style>
