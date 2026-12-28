import { invoke } from "@tauri-apps/api/core";

export type Kind = "auth" | "offline" | "tls" | "uncertain" | "other";
export type Fail = { kind: Kind; message: string };
export type Server = { host: string; port: number; tls: "implicit" | "starttls"; user: string };
export type Protocol = "imap" | "pop3";
export type Settings = {
  name: string; from_name: string; email: string; protocol: Protocol;
  /** The service that signs this account in with the browser. */
  provider: string | null;
  leave_on_server: boolean; incoming: Server; outgoing: Server;
};
/** ready: this build has an app ID for the service. */
export type Provider = { id: string; name: string; ready: boolean };
export type Status = { syncing: boolean; synced: boolean; fail: Fail | null };
export type Account = Settings & { id: number; status: Status; color: number; refresh_secs: number };
export type Refused = { incoming: Fail | null; outgoing: Fail | null };
export type Found = { imap: Server | null; pop3: Server | null; outgoing: Server; provider: string | null; needs_oauth: boolean };
export type Seal = { state: "unsigned" | "unchecked" | "broken" } | { state: "trusted" | "unknown"; signer: string };
/** An Apple profile. Its passwords stay in Rust; this only says which ones it has. */
export type Profile = {
  name: string; organization: string; signature: Seal;
  accounts: (Settings & { has_incoming: boolean; has_outgoing: boolean; one_password: boolean; note: string | null })[];
};
export type Answers = { index: number; name: string; from_name: string; email: string; password: string; outgoing_password: string };
export type Box = { key: string; name: string; role: string | null; count: number };
export type List = { ids: number[]; dates: number[]; threads: number[] };
export type Person = { name: string; addr: string };
export type Line = {
  id: number; account: number; from: Person; to: string; subject: string; snippet: string; date: number;
  seen: boolean; flagged: boolean; answered: boolean; files: boolean;
  /** Opens in the composer. A negative id means that it is only on this PC. */
  draft: boolean;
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
  id: number; account: number; to: string; cc: string; bcc: string; subject: string;
  /** html counts when rich, body otherwise. */
  rich: boolean; html: string; body: string;
  reply_to: number | null;
  /** A reply or forward, which has its own default signature. */
  answers: boolean;
  signature: number | null;
};
export type DraftFile = { id: number; name: string; mime: string; size: number; inline: boolean; ready: boolean; url: string };
export type Writing = { draft: Draft; files: DraftFile[] };
export type QuoteOf = { id: number; intro: string; forward: boolean };
export type Waiting = {
  id: number; account: number; state: "held" | "sending" | "data" | "failed" | "uncertain"; error: string; to: string; subject: string;
  /** Milliseconds. */
  due: number;
};
export type Signature = { id: number; account: number; name: string; html: string; for_new: boolean; for_reply: boolean };
export type Prefs = { undo_secs: number; rich: boolean };
export type Left = { held: number; going: number; failed: number };
export type Action = "read" | "unread" | "star" | "unstar" | "archive" | "trash" | "inbox" | "erase";
/** An attachment, or a file in an archive: path has its position at every level. */
export type Spec = { id: number; index: number; path: number[] };
export type Entry = { index: number; path: string; size: number; folder: boolean };
export type Shown = {
  name: string; size: number; kind: "image" | "video" | "audio" | "pdf" | "markdown" | "text" | "code" | "zip" | "other";
  text: string | null; cut: boolean; page: string | null; entries: Entry[]; unsafe_names: number;
};
export type UpdateState = { version: string; ready: string | null; notes: string; refused: boolean };
export type CoreEvent =
  | { type: "changed"; account: number }
  | { type: "status"; account: number; status: Status }
  | { type: "outbox" }
  | { type: "sent"; account: number }
  | { type: "progress"; id: number; part: number }
  | { type: "files"; draft: number }
  | { type: "attaching"; file: number; part: number };

/** Headers carry only plain letters. */
const hex = (s: string) => [...new TextEncoder().encode(s)].map((b) => b.toString(16).padStart(2, "0")).join("");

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
  providers: () => invoke<Provider[]>("providers"),
  signIn: (settings: Settings) => invoke<number>("sign_in", { settings }),
  signInAgain: (account: number) => invoke<void>("sign_in_again", { account }),
  cancelSignIn: () => invoke<void>("cancel_sign_in"),
  pickProfile: () => invoke<Profile | null>("pick_profile"),
  closeProfile: () => invoke<void>("close_profile"),
  importAccount: (answers: Answers) => invoke<number>("import_account", { answers }),
  setLeaveOnServer: (account: number, on: boolean) => invoke<void>("set_leave_on_server", { account, on }),
  removeAccount: (account: number) => invoke<void>("remove_account", { account }),
  restored: () => invoke<{ open: number | null; held: number }>("restored"),
  newDraft: (draft: Draft, quote: QuoteOf | null) => invoke<Writing>("new_draft", { draft, quote }),
  editDraft: (id: number) => invoke<Writing>("edit_draft", { id }),
  saveDraft: (draft: Draft) => invoke<void>("save_draft", { draft }),
  /** Without keep, the draft is deleted. */
  closeDraft: (id: number, keep: boolean) => invoke<void>("close_draft", { id, keep }),
  cleanHtml: (html: string) => invoke<string>("clean_html", { html }),
  htmlToText: (html: string) => invoke<string>("html_to_text", { html }),
  textToHtml: (text: string) => invoke<string>("text_to_html", { text }),
  filesOf: (draft: number) => invoke<DraftFile[]>("files_of", { draft }),
  /** inline: only pictures, to be shown in the text. */
  pickFiles: (draft: number, inline: boolean) => invoke<DraftFile[]>("pick_files", { draft, inline }),
  attachBytes: async (draft: number, file: File, inline: boolean) =>
    invoke<DraftFile>("attach_bytes", new Uint8Array(await file.arrayBuffer()), {
      headers: { "x-draft": `${draft}`, "x-name": hex(file.name), "x-type": file.type || "application/octet-stream", "x-inline": inline ? "1" : "0" },
    }),
  detach: (draft: number, file: number) => invoke<void>("detach", { draft, file }),
  send: (draft: Draft) => invoke<void>("send", { draft }),
  outbox: () => invoke<Waiting[]>("outbox"),
  resend: (id: number) => invoke<void>("resend", { id }),
  /** Returns the draft. */
  takeBack: (id: number) => invoke<number>("take_back", { id }),
  arrived: (id: number) => invoke<void>("arrived", { id }),
  signatures: () => invoke<Signature[]>("signatures"),
  saveSignature: (signature: Signature) => invoke<number>("save_signature", { signature }),
  deleteSignature: (id: number) => invoke<void>("delete_signature", { id }),
  prefs: () => invoke<Prefs>("prefs"),
  setPref: (key: "undo_secs" | "rich", value: number) => invoke<void>("set_pref", { key, value }),
  /** Closes Talaria unless something still has to be decided or finished. */
  quit: (how: "ask" | "send" | "keep") => invoke<Left>("quit", { how }),
  /** The HTML of a message, already sanitized, for a frame without scripts. */
  html: (id: number, images: boolean) => invoke<string>("message_html", { id, images }),
  showFile: (file: Spec) => invoke<Shown>("show_file", { file }),
  fileBytes: (file: Spec) => invoke<ArrayBuffer>("file_bytes", { file }),
  /** The mailto: address Talaria was opened with. Only once. */
  openedWith: () => invoke<string | null>("opened_with"),
  updateState: () => invoke<UpdateState>("update_state"),
  restartToUpdate: () => invoke<void>("restart_to_update"),
  closeFile: () => invoke<void>("close_file"),
  saveFile: (file: Spec) => invoke<boolean>("save_file", { file }),
  setColor: (account: number, color: number) => invoke<void>("set_color", { account, color }),
  openLink: (url: string) => invoke<void>("open_link", { url }),
};

/** Rust sends { message }; anything else is a bug worth seeing. */
export const reason = (e: unknown) => (e as Fail)?.message ?? String(e);
/** Setup commands say which server refused. */
export const refusal = (e: unknown): Refused => {
  const r = e as Refused;
  return r?.incoming || r?.outgoing ? r : { incoming: { kind: "other", message: reason(e) }, outgoing: null };
};
/** Pages of the mail: scheme live on a different address per platform. */
export const mailUrl = (path: string) => (navigator.userAgent.includes("Windows") ? "http://mail.localhost/" : "mail://localhost/") + path;
