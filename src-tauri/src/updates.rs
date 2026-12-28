//! Finds, downloads and installs new versions. Nothing is installed while Talaria is in use: it
//! happens at the very end of quitting, after drafts are saved and waiting mail is settled.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::preview;

const FIRST: Duration = Duration::from_secs(15);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Default)]
pub struct Updates(Mutex<State>);

#[derive(Default)]
struct State {
    /// Downloaded, with a valid signature.
    ready: Option<(Update, Vec<u8>)>,
    refused: bool,
    /// Open Talaria again afterwards.
    restart: bool,
    /// The user is quitting. When Windows shuts down, there is no time to replace the app.
    leaving: bool,
}

#[derive(Serialize)]
pub struct Shown {
    version: String,
    ready: Option<String>,
    /// Release notes as a page for a frame without scripts.
    notes: String,
    refused: bool,
}

fn state(app: &AppHandle) -> MutexGuard<'_, State> {
    let updates = app.state::<Updates>().inner();
    updates.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// Off until tauri.conf.json has an address and a key. See docs/releasing.md.
fn configured(app: &AppHandle) -> bool {
    let all = &app.config().plugins.0;
    let set = |key: &str| {
        let value = all.get("updater").and_then(|u| u.get(key));
        value.is_some_and(|v| {
            v.as_str().is_some_and(|s| !s.is_empty()) || v.as_array().is_some_and(|a| !a.is_empty())
        })
    };
    set("endpoints") && set("pubkey")
}

pub fn watch(app: &AppHandle) {
    if !configured(app) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            // Without a network or a server, the next round tries again.
            match look(&app).await {
                Ok(false) | Err(Error::Reqwest(_) | Error::Network(_) | Error::ReleaseNotFound) => {
                }
                result => {
                    state(&app).refused = result.is_err();
                    let _ = app.emit("update", ());
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

/// True if there is something new to say.
async fn look(app: &AppHandle) -> Result<bool, Error> {
    let updater = app.updater_builder().timeout(Duration::from_secs(900));
    let Some(update) = updater.build()?.check().await? else {
        return Ok(false);
    };
    let known = |(u, _): &(Update, _)| u.version == update.version;
    if state(app).ready.as_ref().is_some_and(known) {
        return Ok(false);
    }
    // Fails if the signature is wrong or was made for another version.
    let bytes = update.download(|_, _| {}, || {}).await?;
    state(app).ready = Some((update, bytes));
    Ok(true)
}

pub fn shown(app: &AppHandle) -> Shown {
    let s = state(app);
    let update = s.ready.as_ref().map(|(u, _)| u);
    let notes = update.and_then(|u| u.body.clone()).unwrap_or_default();
    Shown {
        version: app.package_info().version.to_string(),
        ready: update.map(|u| u.version.clone()),
        notes: preview::markdown(&notes),
        refused: s.refused,
    }
}

/// Decides what happens after the next quit. Closing the window normally does not open it again.
pub fn restart_after(app: &AppHandle, restart: bool) {
    state(app).restart = restart;
}

/// The only way out of the app. Everything that needs saving has been saved.
pub fn leave(app: &AppHandle) {
    state(app).leaving = true;
    app.exit(0);
}

/// Runs as the last thing. On Windows a successful install ends the process.
pub fn install(app: &AppHandle) {
    let (ready, restart) = {
        let mut s = state(app);
        if !s.leaving {
            return;
        }
        (s.ready.take(), s.restart)
    };
    if let Some((update, bytes)) = ready {
        let failed = update
            .restart_after_install(restart)
            .install(bytes)
            .is_err();
        if restart && (failed || !cfg!(windows)) {
            tauri::process::restart(&app.env());
        }
    }
}
