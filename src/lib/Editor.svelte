<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "./api";
  import { sameSignature, signed } from "./format";
  import Icon, { type IconName } from "./Icon.svelte";

  type Props = {
    html: string;
    label: string;
    disabled?: boolean;
    changed: () => void;
    /** Lets the user choose pictures and returns their addresses. */
    choose: () => Promise<string[]>;
    /** Takes pasted files. Returns addresses of those that belong into the text. */
    pasted: (files: File[]) => Promise<string[]>;
    failed: (e: unknown) => void;
  };
  let { html, label, disabled = false, changed, choose, pasted, failed }: Props = $props();

  // The text may quote mail from anyone. In a frame of its own, without scripts, its styles cannot
  // touch the app. ponytail: WebKit does not deliver events from such frames to the app, so macOS
  // and Linux will need another way in.
  let frame = $state<HTMLIFrameElement>();
  let on = $state<Record<string, boolean>>({});
  let linking = $state(false);
  let address = $state("");
  let saved: Range | null = null;
  /** Until then the frame shows an empty page that is about to be replaced. */
  let loaded = $state(false);
  const doc = () => (loaded ? (frame?.contentDocument ?? null) : null);
  const page = untrack(() => `<!DOCTYPE html><html lang=""><head><meta charset="utf-8"><style>
    html{height:100%;color-scheme:light}body{box-sizing:border-box;min-height:100%;margin:0;padding:14px 18px;background:#fff;color:#1d1e20;font:15px/1.5 "Segoe UI",system-ui,sans-serif;overflow-wrap:anywhere;outline:0}
    img{max-width:100%;height:auto}a{color:#2461c4}blockquote{margin:0 0 0 .8ex;border-left:2px solid #ccc;padding-left:1ex}</style></head><body>${html}</body></html>`);

  function ready() {
    loaded = true;
    const d = doc();
    if (!d) return;
    d.body.contentEditable = "true";
    d.body.setAttribute("role", "textbox");
    d.body.setAttribute("aria-multiline", "true");
    d.body.setAttribute("aria-label", label);
    d.execCommand("defaultParagraphSeparator", false, "div");
    d.addEventListener("input", changed);
    d.addEventListener("selectionchange", look);
    d.addEventListener("paste", paste);
    d.addEventListener("click", (e) => { if ((e.target as Element).closest?.("a")) e.preventDefault(); });
    d.addEventListener("keydown", (e) => {
      if (e.ctrlKey && e.key.toLowerCase() === "k") { e.preventDefault(); return link(); }
      // The app's own keys work here as well.
      if (["Escape", "F5"].includes(e.key) || (e.ctrlKey && ["enter", "r"].includes(e.key.toLowerCase())))
        if (!window.dispatchEvent(new KeyboardEvent("keydown", { key: e.key, ctrlKey: e.ctrlKey, cancelable: true }))) e.preventDefault();
    });
    if (wanted) focus();
  }
  $effect(() => { const d = doc(); if (d?.body) d.body.contentEditable = disabled ? "false" : "true"; });

  let wanted = false;
  /** Puts the cursor at the start, above signature and quote. */
  export function focus() {
    const d = doc();
    wanted = !d;
    if (!d) return;
    frame!.focus();
    d.body.focus();
    d.getSelection()?.collapse(d.body.firstChild ?? d.body, 0);
  }
  export const get = () => doc()?.body.innerHTML ?? html;
  /** Replaces the signature. If the user wrote into it, their words stay and the new one follows. */
  export function sign(text: string, all: { html: string }[]) {
    const d = doc();
    if (!d) return;
    let at = signed(d);
    if (!at || (at.textContent?.trim() && !sameSignature(at, all))) {
      const next = Object.assign(d.createElement("div"), { className: "signature" });
      at?.removeAttribute("class");
      if (at) at.after(next);
      else d.body.append(next);
      at = next;
    }
    at.innerHTML = text && `<br>${text}`;
    changed();
  }

  const STATES = ["bold", "italic", "underline", "insertUnorderedList", "insertOrderedList"];
  function look() {
    const d = doc();
    if (d) on = Object.fromEntries(STATES.map((s) => [s, d.queryCommandState(s)]));
  }
  // ponytail: execCommand is old but every webview has it. Its successor does not exist yet; an
  // editor library is the way out if one of them drops it.
  function run(command: string, value?: string) {
    const d = doc();
    if (!d) return;
    frame!.focus();
    d.execCommand(command, false, value);
    look();
    changed();
  }
  function quote() {
    const at = doc()?.getSelection()?.anchorNode;
    const inside = (at instanceof Element ? at : at?.parentElement)?.closest("blockquote") ?? (at?.nodeType === 3 ? at.parentElement?.closest("blockquote") : null);
    run(inside ? "outdent" : "formatBlock", inside ? undefined : "blockquote");
  }
  function link() {
    const s = doc()?.getSelection();
    saved = s?.rangeCount ? s.getRangeAt(0).cloneRange() : null;
    const at = s?.anchorNode?.parentElement?.closest("a");
    address = at?.getAttribute("href") ?? "";
    linking = true;
  }
  function setLink() {
    linking = false;
    const s = doc()?.getSelection();
    frame!.focus();
    if (saved && s) { s.removeAllRanges(); s.addRange(saved); }
    const to = address.trim();
    if (!to) return run("unlink");
    const url = /^(https?:|mailto:|tel:)/i.test(to) ? to : to.includes("@") && !to.includes("/") ? `mailto:${to}` : `https://${to}`;
    if (!URL.canParse(url)) return failed({ message: "This is not a complete web address." });
    if (s?.isCollapsed) {
      const a = Object.assign(document.createElement("a"), { href: url, textContent: to });
      run("insertHTML", a.outerHTML);
    } else run("createLink", url);
  }
  function show(urls: string[]) {
    if (!urls.length) return;
    run("insertHTML", urls.map((u) => Object.assign(document.createElement("img"), { src: u, alt: "" }).outerHTML).join(" "));
  }
  const picture = () => choose().then(show, failed);
  async function paste(e: ClipboardEvent) {
    const files = [...(e.clipboardData?.files ?? [])];
    const rich = e.clipboardData?.getData("text/html");
    // Office programs offer a picture of the text along with the text.
    if (!rich && !files.length) return; // plain text needs no help
    e.preventDefault();
    try {
      if (files.length && (!rich || !e.clipboardData?.getData("text/plain"))) show(await pasted(files));
      else run("insertHTML", await api.cleanHtml(rich!));
    } catch (e) {
      failed(e);
    }
  }
</script>

{#snippet tool(command: string, title: string, icon: IconName)}
  <button type="button" class={["ib", on[command] && "on"]} {title} aria-label={title} aria-pressed={!!on[command]} onclick={() => run(command)}><Icon name={icon} /></button>
{/snippet}

<div class="editor">
  <div class="tools" role="toolbar" aria-label="Formatting" inert={disabled}>
    <button type="button" class={["ib letter", on["bold"] && "on"]} title="Bold (Ctrl B)" aria-label="Bold" aria-pressed={!!on["bold"]} onclick={() => run("bold")}><b>B</b></button>
    <button type="button" class={["ib letter", on["italic"] && "on"]} title="Italic (Ctrl I)" aria-label="Italic" aria-pressed={!!on["italic"]} onclick={() => run("italic")}><i>I</i></button>
    <button type="button" class={["ib letter", on["underline"] && "on"]} title="Underline (Ctrl U)" aria-label="Underline" aria-pressed={!!on["underline"]} onclick={() => run("underline")}><u>U</u></button>
    {@render tool("insertUnorderedList", "Bulleted list", "list")}
    {@render tool("insertOrderedList", "Numbered list", "numbers")}
    <button type="button" class="ib" title="Quote" aria-label="Quote" onclick={quote}><Icon name="quote" /></button>
    <button type="button" class="ib" title="Link (Ctrl K)" aria-label="Link" onclick={link}><Icon name="link" /></button>
    <button type="button" class="ib" title="Picture in the text" aria-label="Picture in the text" onclick={picture}><Icon name="image" /></button>
    <button type="button" class="ib" title="Remove formatting" aria-label="Remove formatting" onclick={() => run("removeFormat")}><Icon name="clear" /></button>
  </div>
  {#if linking}
    <div class="linking">
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={address} autofocus aria-label="Web address" placeholder="Web address" spellcheck="false" autocomplete="off"
        onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); setLink(); } else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); linking = false; frame?.focus(); } }} />
      <button type="button" class="tb" onclick={setLink}>{address.trim() ? "Set link" : "Remove link"}</button>
    </div>
  {/if}
  <iframe bind:this={frame} sandbox="allow-same-origin" srcdoc={page} title={label} onload={ready}></iframe>
</div>

<style>
  .editor { flex: 1; min-height: 9rem; display: flex; flex-direction: column; }
  .tools { display: flex; flex-wrap: wrap; gap: 0.1rem; padding: 0.3rem 0.8rem; }
  .letter { font-size: 1.05rem; }
  .letter :is(b, i, u) { font-family: Georgia, serif; }
  .on { background: var(--pick); }
  .linking { display: flex; gap: 0.5rem; padding: 0 1.2rem 0.5rem; }
  .linking input { flex: 1; min-width: 0; height: 2.3rem; padding: 0 0.7rem; border: 1px solid light-dark(#85888f, #7b7f88); border-radius: var(--r); background: var(--bg); }
  iframe { flex: 1; width: 100%; min-height: 0; border: 0; border-block: 1px solid var(--line); background: #fff; color-scheme: light; }
</style>
