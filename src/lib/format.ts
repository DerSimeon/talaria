import type { Draft, Entry, Origin, Person, QuoteOf } from "./api";

const DAY = 86_400_000;
const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
const short = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const dated = new Intl.DateTimeFormat(undefined, { day: "2-digit", month: "2-digit", year: "2-digit" });
const month = new Intl.DateTimeFormat("en-GB", { month: "long", year: "numeric" });
const weekday = new Intl.DateTimeFormat("en-GB", { weekday: "long" });
const full = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

const daysAgo = (secs: number, now: number) => Math.round((midnight(new Date(now)) - midnight(new Date(secs * 1000))) / DAY);

/** Heading a message is listed under. */
export function group(secs: number, now = Date.now()) {
  const days = daysAgo(secs, now);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  return days < 7 ? weekday.format(secs * 1000) : month.format(secs * 1000);
}
export function when(secs: number, now = Date.now()) {
  if (daysAgo(secs, now) < 7) return time.format(secs * 1000);
  return (new Date(secs * 1000).getFullYear() === new Date(now).getFullYear() ? short : dated).format(secs * 1000);
}
export const fullDate = (secs: number) => (secs ? full.format(secs * 1000) : "");

export const label = (p: Person) => p.name || p.addr || "Unknown sender";
export const initials = (s: string) =>
  s.split(/[\s@._-]+/).filter((w) => /[\p{L}\p{N}]/u.test(w)).slice(0, 2).map((w) => [...w.replace(/^[^\p{L}\p{N}]+/u, "")][0]).join("").toUpperCase() || "?";
export const tone = (s: string) => [...s].reduce((a, c) => a + c.charCodeAt(0), 0) % 6;

export function size(bytes: number) {
  if (bytes < 1000) return `${bytes} B`;
  return bytes < 1_000_000 ? `${Math.round(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** Splits plain text so that web addresses can become links. No HTML is ever built from mail text. */
export function links(text: string) {
  const out: { text: string; url?: string }[] = [];
  let at = 0;
  for (const m of text.matchAll(/https?:\/\/[^\s<>"]+/g)) {
    const url = m[0].replace(/[.,;:!?'\])]+$/, "");
    if (!URL.canParse(url)) continue;
    out.push({ text: text.slice(at, m.index) }, { text: url, url });
    at = m.index + url.length;
  }
  out.push({ text: text.slice(at) });
  return out;
}

export type Folder = { name: string; folders: Folder[]; files: { index: number; name: string; size: number }[] };
/** An archive only lists paths. Folders may be missing or come after their files. */
export function tree(entries: Entry[]): Folder {
  const root: Folder = { name: "", folders: [], files: [] };
  const known = new Map([["", root]]);
  const at = (path: string): Folder => {
    const there = known.get(path);
    if (there) return there;
    const cut = path.lastIndexOf("/");
    const made: Folder = { name: path.slice(cut + 1), folders: [], files: [] };
    known.set(path, made);
    at(path.slice(0, Math.max(0, cut))).folders.push(made);
    return made;
  };
  for (const e of entries) {
    if (e.folder) { at(e.path); continue; }
    const cut = e.path.lastIndexOf("/");
    at(e.path.slice(0, Math.max(0, cut))).files.push({ index: e.index, name: e.path.slice(cut + 1), size: e.size });
  }
  const byName = new Intl.Collator(undefined, { numeric: true });
  for (const f of known.values()) for (const list of [f.folders, f.files]) list.sort((a, b) => byName.compare(a.name, b.name));
  return root;
}

const written = (p: Person) => (p.name ? `"${p.name.replace(/["\\]/g, "")}" <${p.addr}>` : p.addr);
export type ReplyMode = "reply" | "all" | "forward";

/** The block of my signature. One inside a quoted message is somebody else's. */
export const signed = (page: Document) => [...page.querySelectorAll<HTMLElement>(".signature")].find((x) => !x.closest("blockquote"));
/** The saved signature a block still shows unchanged. Anything else holds words of the user and must stay. */
export const sameSignature = <T extends { html: string }>(block: HTMLElement | undefined, all: T[]) =>
  block && all.find((s) => block.innerHTML === new DOMParser().parseFromString(`<br>${s.html}`, "text/html").body.innerHTML);

export const blank = (account: number): Draft => ({
  id: 0, account, to: "", cc: "", bcc: "", subject: "", rich: true, html: "", body: "", reply_to: null, answers: false, signature: null,
});

/** Who an answer goes to and how it introduces the original. The original itself is added in Rust. */
export function answer(mode: ReplyMode, o: Origin, id: number, me: { id: number; email: string }): { draft: Draft; quote: QuoteOf } {
  const mine = (p: Person) => p.addr.toLowerCase() === me.email.toLowerCase();
  const forward = mode === "forward";
  const known = forward ? /^(fwd?|wg)\s*:/i : /^(re|aw)\s*:/i;
  const draft: Draft = {
    ...blank(me.id), answers: true, reply_to: forward ? null : id,
    subject: known.test(o.subject) ? o.subject : (forward ? "Fwd: " : "Re: ") + o.subject,
  };
  if (forward) {
    const cc = o.cc.length ? `\nCC: ${o.cc.map(written).join(", ")}` : "";
    const intro = `---------- Forwarded message ----------\nFrom: ${written(o.from)}\nDate: ${fullDate(o.date)}\nSubject: ${o.subject}\nTo: ${o.to.map(written).join(", ")}${cc}`;
    return { draft, quote: { id, intro, forward } };
  }
  // Answering a message I sent continues the conversation with the people it went to.
  const back = o.reply_to.length ? o.reply_to : [o.from];
  const to = back.every(mine) ? o.to : back;
  draft.to = to.map(written).join(", ");
  if (mode === "all") {
    const seen = new Set([me.email, ...to.map((p) => p.addr)].map((a) => a.toLowerCase()));
    const rest = [...o.to, ...o.cc].filter((p) => p.addr && !seen.has(p.addr.toLowerCase()) && seen.add(p.addr.toLowerCase()));
    draft.cc = rest.map(written).join(", ");
  }
  return { draft, quote: { id, intro: `On ${fullDate(o.date)}, ${label(o.from)} wrote:`, forward } };
}

/** mailto: links can carry more than an address, such as bcc; only what the user will see is used. */
export function fromMailto(url: string, account: number): Draft {
  const u = new URL(url);
  const get = (k: string) => u.searchParams.get(k) ?? "";
  return { ...blank(account), to: decodeURIComponent(u.pathname), cc: get("cc"), subject: get("subject"), body: get("body") };
}
