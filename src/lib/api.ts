import { invoke } from "@tauri-apps/api/core";

export type Kind = "auth" | "offline" | "tls" | "uncertain" | "other";
export type Fail = { kind: Kind; message: string };
export type Server = { host: string; port: number; tls: "implicit" | "starttls"; user: string };
export type Settings = { name: string; from_name: string; email: string; incoming: Server; outgoing: Server };
export type Status = { syncing: boolean; synced: boolean; fail: Fail | null };
export type Account = Settings & { id: number; status: Status; color: number; refresh_secs: number };
export type Refused = { incoming: Fail | null; outgoing: Fail | null };
export type Found = { incoming: Server; outgoing: Server; needs_oauth: boolean };
export type Box = { key: string; name: string; role: string | null; count: number };
export type List = { ids: number[]; dates: number[]; threads: number[] };
export type Person = { name: string; addr: string };
export type Line = {
  id: number; account: number; from: Person; to: string; subject: string; snippet: string; date: number;
  seen: boolean; flagged: boolean; answered: boolean; files: boolean;
  /** Messages in the conversation this line stands for. */
  count: number;
};
export type Opened = {
  subject: string; from: Person; to: Person[]; cc: Person[]; date: number; text: string | null;
  remote_images: boolean; images_allowed: boolean; files: { index: number; name: string; size: number }[];
};
export type Origin = {
  from: Person; reply_to: Person[]; to: Person[]; cc: Person[]; subject: string; date: number; text: string; files: number;
};
export type Draft = {
  account: number; to: string; cc: string; bcc: string; subject: string; body: string; reply_to: number | null;
};
export type Waiting = { id: number; state: "failed" | "uncertain"; error: string; draft: Draft };
export type Action = "read" | "unread" | "star" | "unstar" | "archive" | "trash" | "inbox" | "erase";
export type CoreEvent =
  | { type: "changed"; account: number }
  | { type: "status"; account: number; status: Status }
  | { type: "outbox" };

/** Account 0 stands for all accounts. */
export const api = {
  accounts: () => invoke<Account[]>("accounts"),
  boxes: (account: number) => invoke<Box[]>("boxes", { account }),
  list: (account: number, key: string) => invoke<List>("list", { account, key }),
  /** Pairs of account and unread messages in its inbox. */
  unread: () => invoke<[number, number][]>("unread"),
  search: (account: number, key: string, text: string) => invoke<List>("search", { account, key, text }),
  thread: (id: number) => invoke<Line[]>("thread", { id }),
  /** With whole, each line stands for the conversation of its message. */
  rows: (ids: number[], whole: boolean) => invoke<Line[]>("rows", { ids, whole }),
  open: (id: number) => invoke<Opened>("open_message", { id }),
  origin: (id: number) => invoke<Origin>("origin", { id }),
  act: (ids: number[], action: Action, whole: boolean) => invoke<void>("act", { ids, action, whole }),
  refresh: (account: number) => invoke<void>("refresh", { account }),
  reconnect: () => invoke<void>("reconnect"),
  setInterval: (account: number, secs: number) => invoke<void>("set_interval", { account, secs }),
  allowImages: (sender: string) => invoke<void>("allow_images", { sender }),
  detect: (email: string) => invoke<Found | null>("detect_settings", { email }),
  addAccount: (settings: Settings, password: string) => invoke<number>("add_account", { settings, password }),
  changePassword: (account: number, password: string) => invoke<void>("change_password", { account, password }),
  removeAccount: (account: number) => invoke<void>("remove_account", { account }),
  send: (draft: Draft) => invoke<void>("send", { draft }),
  outbox: () => invoke<Waiting[]>("outbox"),
  resend: (id: number) => invoke<void>("resend", { id }),
  takeBack: (id: number) => invoke<Draft>("take_back", { id }),
  saveAttachment: (id: number, index: number) => invoke<boolean>("save_attachment", { id, index }),
  openLink: (url: string) => invoke<void>("open_link", { url }),
};

/** Rust sends { message }; anything else is a bug worth seeing. */
export const reason = (e: unknown) => (e as Fail)?.message ?? String(e);
/** Pages of the mail: scheme live on a different address per platform. */
export const mailUrl = (path: string) => (navigator.userAgent.includes("Windows") ? "http://mail.localhost/" : "mail://localhost/") + path;
