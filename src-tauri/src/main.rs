// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod creds;
mod db;
mod detect;
mod engine;
mod error;
mod imap;
mod login;
mod message;
mod oauth;
mod pop3;
mod profile;
mod smtp;
mod store;
mod tls;

use std::sync::{Arc, Mutex, MutexGuard};

use engine::{Action, Engine, Refused, Status};
use error::{Fail, Result};
use login::Keys;
use oauth::Tokens;
use profile::{Preview, Profile};
use serde::Serialize;
use store::{Box as MailBox, Draft, Line, List, Settings, Waiting};
use tauri::http::{Request, Response};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, State, Url, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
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
    match event {
        DragDropEvent::Enter { paths, .. } => {
            let _ = app.emit("profile-over", profile(paths).is_some());
        }
        DragDropEvent::Drop { paths, .. } => {
            let _ = app.emit("profile-over", false);
            if let Some(path) = profile(paths) {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = match read_profile(&app, &path) {
                        Ok(p) => app.emit("profile", p),
                        Err(f) => app.emit("profile-refused", f),
                    };
                });
            }
        }
        DragDropEvent::Leave => drop(app.emit("profile-over", false)),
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

#[tauri::command]
async fn send(core: Core<'_>, draft: Draft) -> Result<()> {
    core.send(draft).await
}

#[tauri::command(async)]
fn outbox(core: Core) -> Result<Vec<Waiting>> {
    store::outbox(&core.db())
}

#[tauri::command]
async fn resend(core: Core<'_>, id: i64) -> Result<()> {
    core.resend(id).await
}

#[tauri::command(async)]
fn take_back(core: Core, id: i64) -> Result<Draft> {
    core.take_back(id)
}

/// Returns false when the user closes the dialog.
#[tauri::command]
async fn save_attachment(app: AppHandle, core: Core<'_>, id: i64, index: usize) -> Result<bool> {
    let raw = core.raw(id).await?;
    let (name, bytes) = message::attachment(&raw, index)
        .ok_or_else(|| Fail::other("This attachment could not be read."))?;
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
    std::fs::write(&path, bytes).map_err(unsaved)?;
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
        "mailto" => drop(app.emit("mailto", url.as_str())),
        _ => {}
    }
}

#[tauri::command(async)]
fn open_link(app: AppHandle, url: Url) {
    open_outside(&app, &url);
}

/// Serves message HTML to the reader's frame: /<id>, /<id>?images=1 and /<id>/cid/<hex>.
async fn page(core: &Engine, req: &Request<Vec<u8>>) -> Option<(String, Vec<u8>)> {
    let mut parts = req.uri().path().trim_start_matches('/').split('/');
    let id = parts.next()?.parse().ok()?;
    let raw = core.raw(id).await.ok()?;
    match (parts.next(), parts.next()) {
        (Some("cid"), Some(cid)) => message::inline_image(&raw, &message::decode(cid)?),
        (None, _) => Some((
            "text/html; charset=utf-8".into(),
            message::html_page(id, &raw)?.into_bytes(),
        )),
        _ => None,
    }
}

fn respond(found: Option<(String, Vec<u8>)>, images: bool) -> Response<Vec<u8>> {
    let remote = if images { " https: http:" } else { "" };
    let policy = format!(
        "default-src 'none'; img-src data: mail: http://mail.localhost{remote}; style-src 'unsafe-inline'; \
         sandbox allow-popups; form-action 'none'; base-uri 'none'"
    );
    let (status, (kind, body)) = match found {
        Some(f) => (200, f),
        None => (404, ("text/plain".into(), Vec::new())),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", kind)
        .header("Content-Security-Policy", policy)
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer")
        .header("Cache-Control", "no-store")
        .body(body)
        .expect("valid headers")
}

fn main() {
    let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("mail", |ctx, req, responder| {
            let core = ctx.app_handle().state::<Arc<Engine>>().inner().clone();
            tauri::async_runtime::spawn(async move {
                let images = req.uri().query() == Some("images=1");
                responder.respond(respond(page(&core, &req).await, images));
            });
        })
        .manage(SignIn::default())
        .manage(Importing::default())
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(e) = event {
                dropped(window.app_handle(), e);
            }
        })
        .setup(|app| {
            let mut dir = app.path().app_local_data_dir()?;
            if cfg!(debug_assertions)
                && let Some(test) = std::env::var_os("TALARIA_DATA")
            {
                dir = test.into();
            }
            std::fs::create_dir_all(&dir)?;
            creds::init()?;
            let handle = app.handle().clone();
            let core = Engine::new(&dir.join("talaria.db"), move |event| {
                let _ = handle.emit("core", event);
            })?;
            tauri::async_runtime::block_on(async { core.start() }).map_err(|f| f.message)?;
            app.manage(core);
            let handle = app.handle().clone();
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Talaria")
                .inner_size(1200.0, 780.0)
                .min_inner_size(480.0, 480.0)
                .data_directory(dir)
                // Links in mail land here. No window ever opens inside Talaria.
                .on_new_window(move |url, _| {
                    open_outside(&handle, &url);
                    NewWindowResponse::Deny
                })
                .build()?;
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
            send,
            outbox,
            resend,
            take_back,
            save_attachment,
            open_link
        ])
        .run(tauri::generate_context!())
        .expect("Talaria failed to start");
}
