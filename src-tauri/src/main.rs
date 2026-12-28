// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod compose;
mod creds;
mod db;
mod detect;
mod engine;
mod error;
mod imap;
mod login;
mod message;
mod notify;
mod oauth;
mod pop3;
mod preview;
mod profile;
mod remote;
mod smtp;
mod store;
mod tls;
mod updates;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use engine::{Action, Engine, FileView, Left, Quit, QuoteOf, Refused, Status, Writing};
use error::{Fail, Result};
use login::Keys;
use oauth::Tokens;
use preview::{Shown, Spec, Viewer};
use profile::{Preview, Profile};
use serde::Serialize;
use store::{Box as MailBox, Draft, Line, List, Settings, Signature, Waiting};
use tauri::http::{Request, Response};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, RunEvent, State, Url, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use updates::Updates;
use zeroize::Zeroizing;

type Core<'a> = State<'a, Arc<Engine>>;

#[derive(Serialize)]
struct AccountInfo {
    id: i64,
    #[serde(flatten)]
    settings: Settings,
    status: Status,
    color: u8,
    refresh_secs: u32,
}

#[tauri::command(async)]
fn accounts(core: Core) -> Result<Vec<AccountInfo>> {
    let all = store::accounts(&core.read())?;
    Ok(all
        .into_iter()
        .map(|a| AccountInfo {
            id: a.id,
            status: core.status(a.id),
            settings: a.settings,
            color: a.color,
            refresh_secs: a.refresh_secs,
        })
        .collect())
}

#[tauri::command(async)]
fn boxes(core: Core, account: i64) -> Result<Vec<MailBox>> {
    store::boxes(&core.read(), account)
}

#[tauri::command(async)]
fn unread(core: Core) -> Result<Vec<(i64, i64)>> {
    store::unread(&core.read())
}

#[tauri::command(async)]
fn list(core: Core, account: i64, key: String) -> Result<List> {
    store::list(&core.read(), account, &key)
}

#[tauri::command(async)]
fn search(core: Core, account: i64, key: String, text: String) -> Result<List> {
    store::search(&core.read(), account, &key, &text)
}

#[tauri::command(async)]
fn thread(core: Core, id: i64) -> Result<Vec<Line>> {
    store::thread(&core.read(), id)
}

#[tauri::command(async)]
fn rows(core: Core, ids: Vec<i64>, whole: bool) -> Result<Vec<Line>> {
    store::rows(&core.read(), &ids, whole)
}

#[derive(Serialize)]
struct Opened {
    #[serde(flatten)]
    view: message::View,
    images_allowed: bool,
}

#[tauri::command]
async fn open_message(core: Core<'_>, id: i64) -> Result<Opened> {
    let (view, images_allowed) = core.view(id).await?;
    Ok(Opened {
        view,
        images_allowed,
    })
}

#[tauri::command]
async fn origin(core: Core<'_>, id: i64) -> Result<message::Origin> {
    core.origin(id).await
}

#[tauri::command]
async fn act(core: Core<'_>, ids: Vec<i64>, action: Action, whole: bool) -> Result<()> {
    core.act(&ids, action, whole).await
}

#[tauri::command(async)]
fn refresh(core: Core, account: i64) {
    core.kick(account);
}

/// The network is back.
#[tauri::command(async)]
fn reconnect(core: Core) {
    core.reconnect();
}

#[tauri::command(async)]
fn set_interval(core: Core, account: i64, secs: u32) -> Result<()> {
    core.set_interval(account, secs)
}

#[tauri::command(async)]
fn allow_images(core: Core, sender: String) -> Result<()> {
    store::allow_images(&core.db(), &sender)
}

#[tauri::command]
async fn detect_settings(email: String) -> Option<detect::Found> {
    detect::detect(&email).await
}

#[tauri::command]
async fn add_account(
    core: Core<'_>,
    settings: Settings,
    password: String,
) -> std::result::Result<i64, Refused> {
    let keys = Keys::password(&Zeroizing::new(password));
    let id = core.add_account(settings, keys).await?;
    core.watch(id);
    Ok(id)
}

#[tauri::command]
async fn change_password(
    core: Core<'_>,
    account: i64,
    password: String,
) -> std::result::Result<(), Refused> {
    let keys = Keys::password(&Zeroizing::new(password));
    core.change_keys(account, keys).await
}

// ---- sign-in with the browser

/// Dropping the sender ends the sign-in that is waiting for the browser.
#[derive(Default)]
struct SignIn(Mutex<Option<tokio::sync::oneshot::Sender<()>>>);

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command(async)]
fn providers() -> Vec<oauth::Offer> {
    oauth::offers()
}

/// Sends the user to the browser and waits for the result. Only one sign-in runs at a time.
async fn browser(app: &AppHandle, settings: &Settings) -> std::result::Result<Keys, Refused> {
    let run = async {
        let provider = oauth::provider(settings.provider.as_deref().unwrap_or_default())?;
        let (tx, cancelled) = tokio::sync::oneshot::channel();
        *held(&app.state::<SignIn>().0) = Some(tx);
        let open = |url: &str| drop(app.opener().open_url(url, None::<&str>));
        let done = tokio::select! {
            r = oauth::sign_in(provider, &settings.email, open) => r,
            _ = cancelled => Err(Fail::other("The sign-in was cancelled.")),
        };
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_focus();
        }
        let Tokens { access, refresh } = done?;
        Ok(Keys {
            stored: refresh.ok_or_else(|| {
                Fail::other("The provider did not allow Talaria to stay signed in.")
            })?,
            outgoing: None,
            access: Some(access),
        })
    };
    run.await.map_err(|f: Fail| Refused {
        incoming: Some(f),
        outgoing: None,
    })
}

#[tauri::command(async)]
fn cancel_sign_in(sign_in: State<SignIn>) {
    held(&sign_in.0).take();
}

#[tauri::command]
async fn sign_in(
    app: AppHandle,
    core: Core<'_>,
    settings: Settings,
) -> std::result::Result<i64, Refused> {
    let keys = browser(&app, &settings).await?;
    let id = core.add_account(settings, keys).await?;
    core.watch(id);
    Ok(id)
}

#[tauri::command]
async fn sign_in_again(
    app: AppHandle,
    core: Core<'_>,
    account: i64,
) -> std::result::Result<(), Refused> {
    let a = store::account(&core.read(), account).map_err(|f| Refused {
        incoming: Some(f),
        outgoing: None,
    })?;
    let keys = browser(&app, &a.settings).await?;
    core.change_keys(account, keys).await
}

// ---- configuration profiles

/// The profile being imported. Its passwords wait here and never go to the interface.
#[derive(Default)]
struct Importing(Mutex<Option<Profile>>);

fn read_profile(app: &AppHandle, path: &std::path::Path) -> Result<Preview> {
    let profile = profile::read(path)?;
    let preview = profile.preview();
    *held(&app.state::<Importing>().0) = Some(profile);
    Ok(preview)
}

#[tauri::command]
async fn pick_profile(app: AppHandle) -> Result<Option<Preview>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Configuration profile", &["mobileconfig"])
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| Fail::other(e.to_string()))?;
    tauri::async_runtime::spawn_blocking(move || read_profile(&app, &path).map(Some))
        .await
        .map_err(|_| Fail::other("The file could not be read."))?
}

#[tauri::command(async)]
fn close_profile(importing: State<Importing>) {
    held(&importing.0).take();
}

/// What the user filled in for one account of the profile. Empty passwords mean "as in the profile".
#[derive(serde::Deserialize)]
struct Answers {
    index: usize,
    name: String,
    from_name: String,
    email: String,
    password: String,
    outgoing_password: String,
}

#[tauri::command]
async fn import_account(
    app: AppHandle,
    core: Core<'_>,
    answers: Answers,
) -> std::result::Result<i64, Refused> {
    let (typed, typed_out) = (
        Zeroizing::new(answers.password),
        Zeroizing::new(answers.outgoing_password),
    );
    let found = {
        let state = app.state::<Importing>();
        let held = held(&state.0);
        let found = held.as_ref().and_then(|p| p.accounts.get(answers.index));
        found.map(|f| {
            let mut s = f.settings.clone();
            // The address also stands in for user names the profile leaves open.
            for server in [&mut s.incoming, &mut s.outgoing] {
                if !s.email.is_empty() && server.user == s.email {
                    server.user.clone_from(&answers.email);
                }
            }
            if s.email.is_empty() && s.incoming.user.is_empty() {
                s.incoming.user.clone_from(&answers.email);
            }
            (s.name, s.from_name, s.email) = (answers.name, answers.from_name, answers.email);
            let or = |typed: Zeroizing<String>, kept: &Option<Zeroizing<String>>| {
                if typed.is_empty() {
                    kept.clone()
                } else {
                    Some(typed)
                }
            };
            (s, or(typed, &f.incoming), or(typed_out, &f.outgoing))
        })
    };
    let refused = |text: &str| Refused {
        incoming: Some(Fail::other(text)),
        outgoing: None,
    };
    let (settings, incoming, outgoing) =
        found.ok_or_else(|| refused("The profile is no longer open. Open it again."))?;
    let keys = if settings.provider.is_some() {
        browser(&app, &settings).await?
    } else {
        Keys {
            stored: incoming.ok_or_else(|| refused("Enter the password."))?,
            outgoing,
            access: None,
        }
    };
    let id = core.add_account(settings, keys).await?;
    core.watch(id);
    Ok(id)
}

/// Dropped files are read here, so that the interface never names a path to read.
fn dropped(app: &AppHandle, event: &DragDropEvent) {
    let profile = |paths: &[std::path::PathBuf]| {
        let is = |p: &&std::path::PathBuf| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("mobileconfig"))
        };
        paths.iter().find(is).cloned()
    };
    let core = app.state::<Arc<Engine>>().inner().clone();
    let over = |what: &str| drop(app.emit("over", what));
    match event {
        DragDropEvent::Enter { paths, .. } => over(if core.open_draft().is_some() {
            "files"
        } else if profile(paths).is_some() {
            "profile"
        } else {
            ""
        }),
        DragDropEvent::Drop { paths, .. } => {
            over("");
            if let Some(draft) = core.open_draft() {
                let (app, paths) = (app.clone(), paths.clone());
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(f) = attach_all(&core, draft, &paths, false) {
                        let _ = app.emit("refused", f);
                    }
                });
                return;
            }
            if let Some(path) = profile(paths) {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = match read_profile(&app, &path) {
                        Ok(p) => app.emit("profile", p),
                        Err(f) => app.emit("refused", f),
                    };
                });
            }
        }
        DragDropEvent::Leave => over(""),
        _ => {}
    }
}

#[tauri::command(async)]
fn set_leave_on_server(core: Core, account: i64, on: bool) -> Result<()> {
    core.set_leave_on_server(account, on)
}

#[tauri::command(async)]
fn remove_account(core: Core, account: i64) -> Result<()> {
    core.remove_account(account)
}

// ---- writing

#[derive(Serialize)]
struct Restored {
    /// The draft that was open when Talaria stopped without closing it.
    open: Option<i64>,
    /// Messages that were waiting to be sent and are drafts again.
    held: usize,
}

#[tauri::command(async)]
fn restored(core: Core) -> Result<Restored> {
    let (open, held) = core.restored()?;
    Ok(Restored { open, held })
}

#[tauri::command]
async fn new_draft(core: Core<'_>, draft: Draft, quote: Option<QuoteOf>) -> Result<Writing> {
    core.new_draft(draft, quote).await
}

#[tauri::command]
async fn edit_draft(core: Core<'_>, id: i64) -> Result<Writing> {
    core.edit_draft(id).await
}

#[tauri::command(async)]
fn save_draft(core: Core, draft: Draft) -> Result<()> {
    core.save_draft(&draft)
}

#[tauri::command]
async fn close_draft(core: Core<'_>, id: i64, keep: bool) -> Result<()> {
    if keep {
        core.close_draft(id)
    } else {
        core.discard(id).await
    }
}

/// Pasted text from anywhere, made safe for the editor.
#[tauri::command(async)]
fn clean_html(html: String) -> String {
    compose::clean(&html, false, compose::plain_picture)
}

#[tauri::command(async)]
fn html_to_text(html: String) -> String {
    compose::to_text(&html)
}

#[tauri::command(async)]
fn text_to_html(text: String) -> String {
    compose::to_html(&text)
}

#[tauri::command(async)]
fn files_of(core: Core, draft: i64) -> Result<Vec<FileView>> {
    core.files_of(draft)
}

/// Attaches one after the other. The first problem is reported, the other files are still attached.
fn attach_all(core: &Engine, draft: i64, paths: &[PathBuf], inline: bool) -> Result<Vec<FileView>> {
    let (mut added, mut problem) = (Vec::new(), None);
    for path in paths {
        match core.attach_path(draft, path, inline) {
            Ok(f) => added.push(f),
            Err(f) => drop(problem.get_or_insert(f)),
        }
    }
    match problem {
        // Pictures are put into the text by the caller, which has to hear about those that worked.
        Some(f) if added.is_empty() || !inline => Err(f),
        _ => Ok(added),
    }
}

#[tauri::command]
async fn pick_files(
    app: AppHandle,
    core: Core<'_>,
    draft: i64,
    inline: bool,
) -> Result<Vec<FileView>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file();
    if inline {
        dialog = dialog.add_filter("Pictures", &["png", "jpg", "jpeg", "gif", "webp", "bmp"]);
    }
    dialog.pick_files(move |paths| {
        let _ = tx.send(paths);
    });
    let paths: Vec<PathBuf> = rx
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || attach_all(&core, draft, &paths, inline))
        .await
        .map_err(|_| Fail::other("The files could not be attached."))?
}

/// Pasted content. It arrives as plain bytes, described in the headers.
#[tauri::command(async)]
fn attach_bytes(core: Core, request: tauri::ipc::Request<'_>) -> Result<FileView> {
    let header = |name| {
        let value = request.headers().get(name).and_then(|v| v.to_str().ok());
        value.unwrap_or_default().to_owned()
    };
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err(Fail::other("Nothing was pasted."));
    };
    let draft = header("x-draft")
        .parse()
        .map_err(|_| Fail::other("This draft is no longer here."))?;
    let name = message::decode(&header("x-name")).unwrap_or_default();
    core.attach_bytes(
        draft,
        &name,
        &header("x-type"),
        header("x-inline") == "1",
        data,
    )
}

#[tauri::command(async)]
fn detach(core: Core, draft: i64, file: i64) -> Result<()> {
    core.detach(draft, file)
}

#[tauri::command]
async fn send(core: Core<'_>, draft: Draft) -> Result<()> {
    core.send(draft).await
}

#[tauri::command(async)]
fn outbox(core: Core) -> Result<Vec<Waiting>> {
    store::outbox(&core.read())
}

#[tauri::command]
async fn resend(core: Core<'_>, id: i64) -> Result<()> {
    core.dispatch(id, false).await
}

#[tauri::command(async)]
fn take_back(core: Core, id: i64) -> Result<i64> {
    core.take_back(id)
}

#[tauri::command]
async fn arrived(core: Core<'_>, id: i64) -> Result<()> {
    core.arrived(id)
}

#[tauri::command(async)]
fn signatures(core: Core) -> Result<Vec<Signature>> {
    store::signatures(&core.read())
}

#[tauri::command(async)]
fn save_signature(core: Core, mut signature: Signature) -> Result<i64> {
    signature.html = compose::clean(&signature.html, false, compose::plain_picture);
    store::save_signature(&mut core.db(), &signature)
}

#[tauri::command(async)]
fn delete_signature(core: Core, id: i64) -> Result<()> {
    core.db()
        .execute("DELETE FROM signatures WHERE id = ?1", [id])?;
    Ok(())
}

#[derive(Serialize)]
struct Prefs {
    undo_secs: u64,
    rich: bool,
}

#[tauri::command(async)]
fn prefs(core: Core) -> Result<Prefs> {
    Ok(Prefs {
        undo_secs: core.undo_secs()?,
        rich: store::setting(&core.read(), "rich")?.as_deref() != Some("0"),
    })
}

#[tauri::command(async)]
fn set_pref(core: Core, key: String, value: u32) -> Result<()> {
    if !matches!(
        (key.as_str(), value),
        ("undo_secs", 0..=60) | ("rich", 0..=1)
    ) {
        return Err(Fail::other("This setting does not exist."));
    }
    store::set_setting(&core.db(), &key, &value.to_string())
}

/// The window asked whether it may close. Without an answer from the interface it closes anyway,
/// and what is waiting becomes a draft.
#[derive(Default)]
struct Closing(AtomicBool);

fn closing(app: &AppHandle) {
    let state = app.state::<Closing>();
    state.0.store(false, SeqCst);
    let _ = app.emit("closing", ());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(4)).await;
        if !app.state::<Closing>().0.load(SeqCst) {
            let core = app.state::<Arc<Engine>>().inner().clone();
            let _ = core.quit(Quit::Keep).await;
            updates::leave(&app);
        }
    });
}

#[tauri::command]
async fn quit(app: AppHandle, core: Core<'_>, how: Quit) -> Result<Left> {
    app.state::<Closing>().0.store(true, SeqCst);
    let left = core.quit(how).await?;
    let stay = left.held + left.going > 0 || (how == Quit::Send && left.failed > 0);
    if !stay {
        updates::leave(&app);
    }
    Ok(left)
}

// ---- attachments

#[tauri::command]
async fn show_file(core: Core<'_>, viewer: State<'_, Viewer>, file: Spec) -> Result<Shown> {
    let found = viewer.get(&core, &file).await?;
    tauri::async_runtime::spawn_blocking(move || preview::show(&found))
        .await
        .map_err(|_| Fail::other("This file could not be shown."))?
}

/// For PDF, which is drawn by the interface.
#[tauri::command]
async fn file_bytes(
    core: Core<'_>,
    viewer: State<'_, Viewer>,
    file: Spec,
) -> Result<tauri::ipc::Response> {
    let found = viewer.get(&core, &file).await?;
    Ok(tauri::ipc::Response::new(found.bytes.clone()))
}

#[tauri::command(async)]
fn close_file(viewer: State<Viewer>) {
    viewer.close();
}

#[tauri::command]
async fn message_html(core: Core<'_>, id: i64, images: bool) -> Result<String> {
    let raw = core.raw(id).await?;
    let prefix = images.then(remote::prefix);
    message::html_page(id, &raw, prefix.as_deref())
        .ok_or_else(|| Fail::other("This message is damaged and cannot be shown."))
}

/// Returns false when the user closes the dialog.
#[tauri::command]
async fn save_file(
    app: AppHandle,
    core: Core<'_>,
    viewer: State<'_, Viewer>,
    file: Spec,
) -> Result<bool> {
    let found = viewer.get(&core, &file).await?;
    let name = found.name.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(name)
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = rx.await.ok().flatten() else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| Fail::other(e.to_string()))?;
    let unsaved = |e: std::io::Error| Fail::other(format!("The file could not be saved: {e}"));
    std::fs::write(&path, &found.bytes).map_err(unsaved)?;
    mark_as_from_internet(&path);
    Ok(true)
}

/// Lets Windows warn before a saved attachment is run, as it does for browser downloads.
fn mark_as_from_internet(path: &std::path::Path) {
    if cfg!(windows) {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

fn open_outside(app: &AppHandle, url: &Url) {
    match url.scheme() {
        "http" | "https" => drop(app.opener().open_url(url.as_str(), None::<&str>)),
        "mailto" => mailto(app, url.as_str()),
        _ => {}
    }
}

/// The mailto: address Talaria was opened with, until the interface takes it.
#[derive(Default)]
struct OpenedWith(Mutex<Option<String>>);

fn mailto(app: &AppHandle, url: &str) {
    let opened = app.state::<OpenedWith>().inner();
    *opened.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.to_owned());
    let _ = app.emit("mailto", ());
}

#[tauri::command(async)]
fn opened_with(opened: State<OpenedWith>) -> Option<String> {
    opened.0.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Windows starts another Talaria for a mailto: link or a second click on the icon. It hands over
/// what it was started with and ends.
fn opened_again(app: &AppHandle, args: &[String]) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    if let Some(url) = address(args) {
        mailto(app, url);
    }
}

fn address(args: &[String]) -> Option<&str> {
    let first = args.get(1)?;
    let start = first.get(..7)?;
    start.eq_ignore_ascii_case("mailto:").then_some(first)
}

// ---- updates

#[tauri::command(async)]
fn update_state(app: AppHandle) -> updates::Shown {
    updates::shown(&app)
}

/// Quits like closing the window does, with the same questions.
#[tauri::command]
async fn restart_to_update(app: AppHandle) {
    updates::restart_after(&app, true);
    closing(&app);
}

#[tauri::command(async)]
fn open_link(app: AppHandle, url: Url) {
    open_outside(&app, &url);
}

/// What the mail: scheme answers with. `part` is the position of the body in the whole file.
struct Page {
    kind: String,
    body: Vec<u8>,
    part: Option<(usize, usize)>,
}

/// Serves pictures and players: /<id>/cid/<hex> from the text of a message, /draft/<file> for the
/// editor, /file/<id>/<index>/<path> for previews and /remote/<token>/<hex> from the internet.
async fn page(app: &AppHandle, req: &Request<Vec<u8>>) -> Option<Page> {
    let core = app.state::<Arc<Engine>>().inner().clone();
    let parts: Vec<&str> = req
        .uri()
        .path()
        .trim_start_matches('/')
        .split('/')
        .collect();
    let whole = |(kind, body)| Page {
        kind,
        body,
        part: None,
    };
    match parts[..] {
        ["draft", file] => core.picture(file.parse().ok()?).map(whole),
        ["remote", token, url] if token == remote::token() => {
            remote::picture(&message::decode(url)?).await.map(whole)
        }
        ["file", id, index, path] => {
            let path = path.split('.').filter(|p| !p.is_empty());
            let spec = Spec {
                id: id.parse().ok()?,
                index: index.parse().ok()?,
                path: path.map(|p| p.parse().ok()).collect::<Option<_>>()?,
            };
            let file = app.state::<Viewer>().get(&core, &spec).await.ok()?;
            let kind = preview::media(&file)?.to_owned();
            let asked = req.headers().get("range").and_then(|v| v.to_str().ok());
            let Some((from, to)) = asked.and_then(|r| preview::range(r, file.bytes.len())) else {
                return Some(whole((kind, file.bytes.clone())));
            };
            Some(Page {
                kind,
                body: file.bytes[from..to].to_vec(),
                part: Some((from, file.bytes.len())),
            })
        }
        [id, "cid", cid] => {
            let raw = core.raw(id.parse().ok()?).await.ok()?;
            message::inline_image(&raw, &message::decode(cid)?).map(whole)
        }
        _ => None,
    }
}

fn respond(found: Option<Page>) -> Response<Vec<u8>> {
    let status = match &found {
        Some(p) if p.part.is_some() => 206,
        Some(_) => 200,
        None => 404,
    };
    let page = found.unwrap_or_else(|| Page {
        kind: "text/plain".into(),
        body: Vec::new(),
        part: None,
    });
    let mut answer = Response::builder()
        .status(status)
        .header("Content-Type", page.kind)
        // For whoever opens such an address as a page: nothing in it may load or run.
        .header(
            "Content-Security-Policy",
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        )
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .header("Accept-Ranges", "bytes");
    if let Some((from, all)) = page.part {
        let last = from + page.body.len() - 1;
        answer = answer.header("Content-Range", format!("bytes {from}-{last}/{all}"));
    }
    answer.body(page.body).expect("valid headers")
}

// ---- new mail

/// Says that mail arrived, unless the user is looking at Talaria anyway.
fn announce(app: &AppHandle, ids: &[i64]) {
    let core = app.state::<Arc<Engine>>();
    let window = app.get_webview_window("main");
    let looking = window.is_some_and(|w| w.is_focused().unwrap_or(false));
    if looking || saved_look(&core).get("notify") == Some(&false.into()) {
        return;
    }
    let Ok(lines) = store::rows(&core.read(), ids, false) else {
        return;
    };
    let Some(last) = lines.iter().max_by_key(|l| l.date) else {
        return;
    };
    let name = |l: &Line| match l.from.name.as_str() {
        "" => l.from.addr.clone(),
        name => name.to_owned(),
    };
    let (title, text) = if lines.len() == 1 {
        let subject = match last.subject.as_str() {
            "" => "No subject",
            s => s,
        };
        (name(last), subject.to_owned())
    } else {
        let mut names: Vec<String> = lines.iter().map(name).collect();
        names.sort();
        names.dedup();
        let more = names.len().saturating_sub(3);
        names.truncate(3);
        let rest = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        (
            format!("{} new messages", lines.len()),
            format!("From {}{rest}", names.join(", ")),
        )
    };
    let wanted = serde_json::json!({ "account": last.account, "id": last.id });
    let handle = app.clone();
    notify::show(&app.config().identifier, &title, &text, move || {
        if let Some(w) = handle.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        let _ = handle.emit("arrived", wanted.clone());
    });
}

// ---- appearance

/// Layout, colours and shortcuts. Only the interface knows what they mean.
fn saved_look(core: &Engine) -> serde_json::Value {
    let saved = store::setting(&core.read(), "look").ok().flatten();
    saved
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

#[tauri::command(async)]
fn save_look(core: Core, look: serde_json::Map<String, serde_json::Value>) -> Result<()> {
    let text = serde_json::Value::Object(look).to_string();
    if text.len() > 20_000 {
        return Err(Fail::other("These settings are too large to save."));
    }
    store::set_setting(&core.db(), "look", &text)
}

#[tauri::command(async)]
fn set_color(core: Core, account: i64, color: u8) -> Result<()> {
    store::set_color(&core.db(), account, color.min(5))
}

fn main() {
    let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
    let args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // The installer starts the new file once, so that Windows checks it then and not at the first
    // real start, where it would take most of a second.
    if args.get(1).is_some_and(|a| a == "--installed") {
        return;
    }
    // Has its own data folder and may run next to a real Talaria.
    let testing = cfg!(debug_assertions) && std::env::var_os("TALARIA_DATA").is_some();
    let mut builder = tauri::Builder::default();
    if !testing {
        let again = |app: &AppHandle, args: Vec<String>, _| opened_again(app, &args);
        builder = builder.plugin(tauri_plugin_single_instance::init(again));
    }
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("mail", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                responder.respond(respond(page(&app, &req).await));
            });
        })
        .manage(SignIn::default())
        .manage(Importing::default())
        .manage(Closing::default())
        .manage(Viewer::default())
        .manage(Updates::default())
        .manage(OpenedWith(Mutex::new(address(&args).map(str::to_owned))))
        .on_window_event(|window, event| match event {
            WindowEvent::DragDrop(e) => dropped(window.app_handle(), e),
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                updates::restart_after(window.app_handle(), false);
                closing(window.app_handle());
            }
            _ => {}
        })
        .setup(move |app| {
            let mut dir = app.path().app_local_data_dir()?;
            if cfg!(debug_assertions)
                && let Some(test) = std::env::var_os("TALARIA_DATA")
            {
                dir = test.into();
            }
            // The uninstaller asks for this before it deletes the data folder, which knows the names.
            if args.get(1).is_some_and(|a| a == "--forget-passwords") {
                creds::init()?;
                forget_passwords(&dir.join("talaria.db"));
                std::process::exit(0);
            }
            std::fs::create_dir_all(&dir)?;
            creds::init()?;
            let handle = app.handle().clone();
            let core = Engine::new(&dir.join("talaria.db"), move |event| {
                if let engine::Event::Arrived { ids } = event {
                    let app = handle.clone();
                    tauri::async_runtime::spawn_blocking(move || announce(&app, &ids));
                } else {
                    let _ = handle.emit("core", event);
                }
            })?;
            tauri::async_runtime::block_on(async { core.start() }).map_err(|f| f.message)?;
            // Known before the first frame, so the window never flashes in the wrong colours.
            let look = format!("window.__LOOK__ = {};", saved_look(&core));
            app.manage(core);
            let handle = app.handle().clone();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Talaria")
                .inner_size(1200.0, 780.0)
                .min_inner_size(480.0, 480.0)
                .data_directory(dir)
                .initialization_script(look)
                // Links in mail land here. No window ever opens inside Talaria.
                .on_new_window(move |url, _| {
                    open_outside(&handle, &url);
                    NewWindowResponse::Deny
                })
                .build()?;
            updates::watch(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            accounts,
            boxes,
            unread,
            list,
            search,
            thread,
            rows,
            open_message,
            origin,
            act,
            refresh,
            reconnect,
            set_interval,
            allow_images,
            detect_settings,
            add_account,
            change_password,
            providers,
            sign_in,
            sign_in_again,
            cancel_sign_in,
            pick_profile,
            close_profile,
            import_account,
            set_leave_on_server,
            remove_account,
            restored,
            new_draft,
            edit_draft,
            save_draft,
            close_draft,
            clean_html,
            html_to_text,
            text_to_html,
            files_of,
            pick_files,
            attach_bytes,
            detach,
            send,
            outbox,
            resend,
            take_back,
            arrived,
            signatures,
            save_signature,
            delete_signature,
            prefs,
            set_pref,
            quit,
            show_file,
            file_bytes,
            close_file,
            save_file,
            message_html,
            save_look,
            set_color,
            open_link,
            opened_with,
            update_state,
            restart_to_update
        ])
        .build(tauri::generate_context!())
        .expect("Talaria failed to start")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                updates::install(app);
            }
        });
}

fn forget_passwords(db: &std::path::Path) {
    let Some(db) = db.exists().then(|| db::open_reader(db).ok()).flatten() else {
        return;
    };
    for account in store::accounts(&db).unwrap_or_default() {
        let _ = engine::forget_keys(&account.secret);
    }
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn only_mail_addresses_are_taken_from_the_command_line() {
        let start = |arg: &str| address(&["talaria.exe".into(), arg.into()]).map(str::to_owned);
        assert_eq!(start("MAILTO:a@x.test"), Some("MAILTO:a@x.test".into()));
        for other in [
            "--flag",
            "https://x.test",
            "mailt",
            "",
            "\u{e9}\u{e9}\u{e9}\u{e9}",
        ] {
            assert_eq!(start(other), None, "{other}");
        }
        assert_eq!(address(&["talaria.exe".into()]), None);
    }
}
