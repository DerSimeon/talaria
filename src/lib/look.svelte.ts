import { invoke } from "@tauri-apps/api/core";
import type { IconName } from "./Icon.svelte";

/** Everything the user can choose from, with the default first. Also decides what a saved value may be. */
export const CHOICES = {
  accounts: [["rail", "Buttons"], ["list", "List"], ["menu", "Menu"]],
  folders: [["tabs", "Tabs"], ["names", "Sidebar"], ["icons", "Icons"]],
  mail: [["right", "Split"], ["below", "Stacked"], ["full", "Full"]],
  theme: [["system", "System"], ["light", "Light"], ["dark", "Dark"]],
  accent: [["graphite", "Graphite"], ["blue", "Blue"], ["iris", "Iris"], ["teal", "Teal"], ["rust", "Rust"]],
  density: [["regular", "Regular"], ["compact", "Compact"], ["roomy", "Roomy"]],
  font: [["onest", "Onest"], ["system", "System font"], ["serif", "Serif"], ["wide", "Verdana"]],
  size: [["15", "Medium"], ["14", "Small"], ["17", "Large"], ["19", "Very large"]],
  motion: [["full", "Full"], ["less", "Fades only"], ["off", "Off"]],
  swipeRight: [["read", "Read or unread"], ["archive", "Archive"], ["trash", "Delete"], ["star", "Star"], ["none", "Nothing"]],
  swipeLeft: [["archive", "Archive"], ["trash", "Delete"], ["read", "Read or unread"], ["star", "Star"], ["none", "Nothing"]],
} as const;
type Choices = typeof CHOICES;
type Picked = { -readonly [K in keyof Choices]: Choices[K][number][0] };
export type Quick = "archive" | "trash" | "read" | "star";
export const QUICK: Record<Quick, { name: string; icon: IconName; key: Shortcut }> = {
  archive: { name: "Archive", icon: "archive", key: "archive" },
  trash: { name: "Delete", icon: "trash", key: "trash" },
  read: { name: "Read or unread", icon: "mail", key: "read" },
  star: { name: "Star", icon: "star", key: "star" },
};
export const SHORTCUTS = {
  next: ["j", "Next message"], prev: ["k", "Previous message"], write: ["c", "Write a message"], reply: ["r", "Reply"], all: ["a", "Reply all"],
  forward: ["f", "Forward"], archive: ["e", "Archive"], trash: ["#", "Delete"], read: ["u", "Mark as read or unread"], star: ["s", "Star"],
  select: ["x", "Select"], search: ["/", "Search"], keys: ["?", "Show shortcuts"],
} as const;
export type Shortcut = keyof typeof SHORTCUTS;

type Look = Picked & {
  /** The accent follows the open account. */
  tint: boolean;
  faces: boolean; snip: boolean; notify: boolean;
  hover: Quick[];
  /** Only those that differ from the default. */
  keys: Partial<Record<Shortcut, string>>;
};
const first = (): Look => ({
  ...(Object.fromEntries(Object.entries(CHOICES).map(([k, all]) => [k, all[0][0]])) as Picked),
  tint: true, faces: true, snip: true, notify: true, hover: ["archive", "trash", "read"], keys: {},
});

export const usable = (key: string) => [...key].length === 1 && key.trim() !== "" && key === key.toLowerCase();

/** Takes over what still makes sense. Settings may come from another version of Talaria. */
export function read(saved: unknown): Look {
  const out = first();
  if (typeof saved !== "object" || !saved) return out;
  const from = saved as Record<string, unknown>;
  for (const k of Object.keys(CHOICES) as (keyof Choices)[]) if (CHOICES[k].some(([v]) => v === from[k])) Object.assign(out, { [k]: from[k] });
  for (const k of ["tint", "faces", "snip", "notify"] as const) if (typeof from[k] === "boolean") out[k] = from[k];
  if (Array.isArray(from.hover)) out.hover = (Object.keys(QUICK) as Quick[]).filter((q) => (from.hover as unknown[]).includes(q));
  if (typeof from.keys === "object" && from.keys)
    for (const [k, v] of Object.entries(from.keys)) if (k in SHORTCUTS && typeof v === "string" && usable(v)) out.keys[k as Shortcut] = v;
  return out;
}

declare global { interface Window { __LOOK__?: unknown } }
export const look = $state(read(typeof window === "undefined" ? null : window.__LOOK__));
let timer = 0;
export function set(change: Partial<Look>) {
  Object.assign(look, change);
  clearTimeout(timer);
  timer = window.setTimeout(() => invoke("save_look", { look: $state.snapshot(look) }), 200);
}
/** Shortcuts have their own reset. */
export const reset = () => set({ ...first(), keys: { ...look.keys } });

export const keyOf = (s: Shortcut) => look.keys[s] ?? SHORTCUTS[s][0];
export const shortcutFor = (key: string) => (Object.keys(SHORTCUTS) as Shortcut[]).find((s) => keyOf(s) === key.toLowerCase());
/** Whoever had the key gets the old one, so that nothing ever loses its shortcut. */
export function setKey(s: Shortcut, key: string) {
  const other = shortcutFor(key);
  const keys = { ...look.keys, [s]: key };
  if (other && other !== s) keys[other] = keyOf(s);
  set({ keys });
}
export const tip = (text: string, s: Shortcut) => `${text} (${keyOf(s).toUpperCase()})`;

const view = $state({ width: typeof window === "undefined" ? 1200 : innerWidth, calm: false });
if (typeof window !== "undefined") {
  addEventListener("resize", () => (view.width = innerWidth));
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  view.calm = calm.matches;
  calm.addEventListener("change", () => (view.calm = calm.matches));
}
/** What fits. The saved choice is kept and returns when the window is wide enough. */
export const fit = () => ({
  accounts: view.width < 760 && look.accounts === "list" ? "menu" : look.accounts,
  folders: view.width < 760 && look.folders === "names" ? "tabs" : look.folders,
  mail: view.width <= 1000 ? "full" : look.mail,
  rows: (view.width > 1000 ? look.mail === "right" : view.width < 900) ? "two" : "one",
} as const);
/** Rows are placed by calculation, so their height has to be a number. */
export const rowHeight = () => Math.round(({ two: { compact: 50, regular: 58, roomy: 70 }, one: { compact: 34, regular: 42, roomy: 52 } }[fit().rows][look.density] * +look.size) / 15);

/** How things go away. The system's wish for less motion always wins. */
export const leave = (_: Element, { y = 8 } = {}) => ({
  duration: look.motion === "off" || view.calm ? 0 : 140,
  css: (t: number) => `opacity:${t};${look.motion === "full" ? `transform:translateY(${(1 - t) * y}px)` : ""}`,
});
