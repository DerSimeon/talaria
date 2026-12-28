// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Used from phase 2, when accounts can be added.
#[allow(dead_code)]
mod creds;
mod db;

use std::sync::Mutex;

use rusqlite::Connection;
use serde::Serialize;
use tauri::{Manager, State};

// ponytail: one connection behind a lock; add a read-only connection if sync writes delay the UI.
struct Db(Mutex<Connection>);

#[derive(Serialize)]
struct Status {
    schema: i64,
    sqlite: &'static str,
    accounts: i64,
}

#[tauri::command(async)]
fn app_status(db: State<'_, Db>) -> Result<Status, String> {
    let conn = db.0.lock().unwrap_or_else(|e| e.into_inner());
    let one = |sql| {
        conn.query_row(sql, [], |r| r.get(0))
            .map_err(|e| e.to_string())
    };
    Ok(Status {
        schema: one("PRAGMA user_version")?,
        sqlite: rusqlite::version(),
        accounts: one("SELECT count(*) FROM accounts")?,
    })
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            app.manage(Db(Mutex::new(db::open(&dir.join("talaria.db"))?)));
            creds::init()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![app_status])
        .run(tauri::generate_context!())
        .expect("Talaria failed to start");
}
