import type { Draft, Origin, Person } from "./api";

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

const written = (p: Person) => (p.name ? `"${p.name.replace(/["\\]/g, "")}" <${p.addr}>` : p.addr);
export type ReplyMode = "reply" | "all" | "forward";

export function answer(mode: ReplyMode, o: Origin, id: number, me: { id: number; email: string }): Draft {
  const mine = (p: Person) => p.addr.toLowerCase() === me.email.toLowerCase();
  const prefix = mode === "forward" ? "Fwd: " : "Re: ";
  const known = mode === "forward" ? /^(fwd?|wg)\s*:/i : /^(re|aw)\s*:/i;
  const draft: Draft = {
    account: me.id, to: "", cc: "", bcc: "", reply_to: mode === "forward" ? null : id,
    subject: known.test(o.subject) ? o.subject : prefix + o.subject, body: "",
  };
  const text = o.text.replace(/\r\n/g, "\n").trimEnd();
  if (mode === "forward") {
    draft.body = `\n\n---------- Forwarded message ----------\nFrom: ${written(o.from)}\nDate: ${fullDate(o.date)}\nSubject: ${o.subject}\nTo: ${o.to.map(written).join(", ")}\n\n${text}`;
    return draft;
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
  draft.body = `\n\nOn ${fullDate(o.date)}, ${label(o.from)} wrote:\n${text.split("\n").map((l) => (l.startsWith(">") ? ">" + l : "> " + l)).join("\n")}`;
  return draft;
}

/** mailto: links can carry more than an address, such as bcc; only what the user will see is used. */
export function fromMailto(url: string, account: number): Draft {
  const u = new URL(url);
  const get = (k: string) => u.searchParams.get(k) ?? "";
  return { account, to: decodeURIComponent(u.pathname), cc: get("cc"), bcc: "", subject: get("subject"), body: get("body"), reply_to: null };
}
