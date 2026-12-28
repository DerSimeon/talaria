//! Every query on the local cache that is not a migration.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::error::{Fail, Result};
use crate::imap::{Fetched, Flags, Folder, Listing, Mark};
use crate::message::{self, Person};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

macro_rules! words {
    ($name:ident { $($variant:ident = $word:literal),+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub fn word(self) -> &'static str { match self { $(Self::$variant => $word),+ } }
            pub fn from_word(s: &str) -> Option<Self> { match s { $($word => Some(Self::$variant),)+ _ => None } }
        }
    };
}
words!(Role { Inbox = "inbox", Drafts = "drafts", Sent = "sent", Archive = "archive", Trash = "trash", Junk = "junk" });
words!(Protocol { Imap = "imap", Pop3 = "pop3" });
words!(Tls { Implicit = "implicit", Starttls = "starttls" });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub tls: Tls,
    pub user: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// What the account is called in Talaria.
    pub name: String,
    /// The sender name others see.
    pub from_name: String,
    pub email: String,
    pub protocol: Protocol,
    /// Entry in providers.json for accounts that sign in with the browser instead of a password.
    pub provider: Option<String>,
    /// For POP3: whether mail stays on the server once it is here.
    pub leave_on_server: bool,
    pub incoming: Server,
    pub outgoing: Server,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub id: i64,
    pub settings: Settings,
    pub secret: String,
    pub color: u8,
    pub refresh_secs: u32,
}

pub fn accounts(db: &Connection) -> Result<Vec<Account>> {
    let mut q = db.prepare_cached(
        "SELECT id, name, from_name, email, in_host, in_port, in_tls, in_user, out_host, out_port, out_tls, out_user, secret, color, refresh_secs, in_protocol, provider, leave_on_server
         FROM accounts ORDER BY position, id",
    )?;
    let server = |r: &Row, at: usize| {
        Ok::<_, rusqlite::Error>(Server {
            host: r.get(at)?,
            port: r.get(at + 1)?,
            tls: Tls::from_word(&r.get::<_, String>(at + 2)?).unwrap_or(Tls::Implicit),
            user: r.get(at + 3)?,
        })
    };
    let rows = q.query_map([], |r| {
        Ok(Account {
            id: r.get(0)?,
            settings: Settings {
                name: r.get(1)?,
                from_name: r.get(2)?,
                email: r.get(3)?,
                protocol: Protocol::from_word(&r.get::<_, String>(15)?).unwrap_or(Protocol::Imap),
                provider: r.get(16)?,
                leave_on_server: r.get(17)?,
                incoming: server(r, 4)?,
                outgoing: server(r, 8)?,
            },
            secret: r.get(12)?,
            color: r.get(13)?,
            refresh_secs: r.get(14)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn account(db: &Connection, id: i64) -> Result<Account> {
    accounts(db)?
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| Fail::other("This account no longer exists."))
}

/// How many account colours app.css defines.
const COLORS: u8 = 6;

pub fn add_account(db: &Connection, s: &Settings, secret: &str) -> Result<i64> {
    let used: Vec<u8> = accounts(db)?.iter().map(|a| a.color).collect();
    let color = (0..COLORS)
        .min_by_key(|c| used.iter().filter(|u| *u == c).count())
        .unwrap_or(0);
    db.execute(
        "INSERT INTO accounts (name, from_name, email, auth, in_protocol, in_host, in_port, in_tls, in_user, out_host, out_port, out_tls, out_user, secret, color, provider, leave_on_server)
         VALUES (?1, ?2, ?3, ?14, ?15, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?16, ?17)",
        params![
            s.name, s.from_name, s.email,
            s.incoming.host, s.incoming.port, s.incoming.tls.word(), s.incoming.user,
            s.outgoing.host, s.outgoing.port, s.outgoing.tls.word(), s.outgoing.user,
            secret, color,
            if s.provider.is_some() { "oauth" } else { "password" }, s.protocol.word(), s.provider, s.leave_on_server
        ],
    )?;
    Ok(db.last_insert_rowid())
}

#[derive(Clone, Debug)]
pub struct StoredFolder {
    pub id: i64,
    pub path: String,
    pub role: Option<Role>,
}

/// Replaces the folder list, keeping the mail of folders that still exist.
pub fn save_folders(
    db: &mut Connection,
    account: i64,
    found: &[Folder],
) -> Result<Vec<StoredFolder>> {
    let tx = db.transaction()?;
    tx.execute(
        "UPDATE folders SET role = NULL WHERE account_id = ?1",
        [account],
    )?;
    for f in found {
        tx.execute(
            "INSERT INTO folders (account_id, path, name, role) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_id, path) DO UPDATE SET name = excluded.name, role = excluded.role",
            params![account, f.path, f.name, f.role.map(Role::word)],
        )?;
    }
    for old in folders(&tx, account)? {
        if !found.iter().any(|f| f.path == old.path) {
            tx.execute("DELETE FROM folders WHERE id = ?1", [old.id])?;
        }
    }
    let out = folders(&tx, account)?;
    tx.commit()?;
    Ok(out)
}

/// In the order they are worth syncing.
pub fn folders(db: &Connection, account: i64) -> Result<Vec<StoredFolder>> {
    let mut q = db.prepare_cached(
        "SELECT id, path, role FROM folders WHERE account_id = ?1
         ORDER BY CASE role WHEN 'inbox' THEN 0 WHEN 'sent' THEN 1 WHEN 'drafts' THEN 2 WHEN 'archive' THEN 3
                  WHEN 'trash' THEN 5 WHEN 'junk' THEN 6 ELSE 4 END, name COLLATE NOCASE",
    )?;
    let rows = q.query_map([account], |r| {
        Ok(StoredFolder {
            id: r.get(0)?,
            path: r.get(1)?,
            role: r
                .get::<_, Option<String>>(2)?
                .and_then(|s| Role::from_word(&s)),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What `Conn::listing` compares with: the folder's mark and the number of messages in the cache.
pub fn mark(db: &Connection, folder: i64) -> Result<Option<(Mark, u32)>> {
    Ok(db
        .prepare_cached(
            "SELECT uid_validity, uid_next, mod_seq, hidden, (SELECT count(*) FROM messages WHERE folder_id = ?1)
             FROM folders WHERE id = ?1 AND uid_validity IS NOT NULL AND uid_next IS NOT NULL",
        )?
        .query_row([folder], |r| {
            let mark = Mark {
                validity: r.get(0)?,
                uid_next: r.get(1)?,
                mod_seq: r.get::<_, Option<i64>>(2)?.map(|n| n as u64),
                hidden: r.get(3)?,
            };
            Ok((mark, r.get(4)?))
        })
        .optional()?)
}

/// Only once everything the listing named is downloaded: a sync that is cut short must look again.
pub fn set_mark(db: &Connection, folder: i64, m: &Mark) -> Result<()> {
    db.execute(
        "UPDATE folders SET uid_next = ?2, mod_seq = ?3, hidden = ?4 WHERE id = ?1 AND uid_validity = ?5",
        params![folder, m.uid_next, m.mod_seq.map(|n| n as i64), m.hidden, m.validity],
    )?;
    Ok(())
}

/// Brings the cache in line with what the server lists. Returns what is still to be downloaded as
/// (uid, size), newest first, and whether anything visible changed.
pub fn apply_listing(
    db: &mut Connection,
    folder: i64,
    validity: u32,
    listing: &Listing,
) -> Result<(Vec<(u32, u32)>, bool)> {
    let (listed, all) = match listing {
        Listing::Same => return Ok((Vec::new(), false)),
        Listing::Changes(l) => (l, false),
        Listing::All(l) => (l, true),
    };
    let tx = db.transaction()?;
    let mut changed = false;
    let known: Option<u32> = tx
        .query_row(
            "SELECT uid_validity FROM folders WHERE id = ?1",
            [folder],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    if known != Some(validity) {
        // The server renumbered its messages, so the stored uids mean nothing now.
        changed |= tx.execute("DELETE FROM messages WHERE folder_id = ?1", [folder])? > 0;
        tx.execute(
            "UPDATE folders SET uid_validity = ?2, uid_next = NULL WHERE id = ?1",
            params![folder, validity],
        )?;
    }
    let read = |r: &Row| {
        let flags = Flags {
            seen: r.get(2)?,
            flagged: r.get(3)?,
            answered: r.get(4)?,
            deleted: false,
        };
        Ok((r.get::<_, u32>(0)?, (r.get::<_, i64>(1)?, flags)))
    };
    let mut local: HashMap<u32, (i64, Flags)> = HashMap::new();
    if all {
        let mut q = tx.prepare_cached(
            "SELECT uid, id, seen, flagged, answered FROM messages WHERE folder_id = ?1",
        )?;
        for row in q.query_map([folder], read)? {
            local.extend([row?]);
        }
    } else {
        let mut q = tx.prepare_cached(
            "SELECT uid, id, seen, flagged, answered FROM messages WHERE folder_id = ?1 AND uid = ?2",
        )?;
        for m in listed {
            local.extend(q.query_row(params![folder, m.uid], read).optional()?);
        }
    }
    let mut missing = Vec::new();
    for m in listed.iter().filter(|m| !m.flags.deleted) {
        match local.remove(&m.uid) {
            None => missing.push((m.uid, m.size)),
            Some((_, flags)) if flags == m.flags => {}
            Some((id, _)) => {
                changed = true;
                tx.execute(
                    "UPDATE messages SET seen = ?2, flagged = ?3, answered = ?4 WHERE id = ?1",
                    params![id, m.flags.seen, m.flags.flagged, m.flags.answered],
                )?;
            }
        }
    }
    for (id, _) in local.values() {
        changed = true;
        tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
    }
    tx.commit()?;
    missing.sort_unstable_by(|a, b| b.cmp(a));
    Ok((missing, changed))
}

/// `size` is set for large messages of which only the headers were downloaded.
pub fn add_messages(
    db: &mut Connection,
    folder: i64,
    mail: &[Fetched],
    size: Option<&HashMap<u32, u32>>,
) -> Result<()> {
    let tx = db.transaction()?;
    let account: i64 = tx.query_row(
        "SELECT account_id FROM folders WHERE id = ?1",
        [folder],
        |r| r.get(0),
    )?;
    for m in mail {
        let whole_size = size.map(|s| s.get(&m.uid).copied().unwrap_or(m.raw.len() as u32));
        insert(&tx, account, folder, m, whole_size)?;
    }
    Ok(tx.commit()?)
}

/// `headers_of` is the size of a message of which only the headers are here.
fn insert(
    db: &Connection,
    account: i64,
    folder: i64,
    m: &Fetched,
    headers_of: Option<u32>,
) -> Result<()> {
    let s = &m.summary;
    // A date in the future would pin the message to the top of the list for good.
    let date = s
        .date
        .filter(|d| *d > 0 && *d < now() + 86_400)
        .unwrap_or(if m.received > 0 { m.received } else { now() });
    let whole = headers_of.is_none();
    let bytes = headers_of.unwrap_or(m.raw.len() as u32);
    let added = db
        .prepare_cached(
            "INSERT OR IGNORE INTO messages (folder_id, uid, message_id, subject, from_name, from_addr, to_text, date, seen, flagged, answered, has_files, size, snippet, thread)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        )?
        .execute(params![
            folder, m.uid, s.message_id, s.subject, s.from.name, s.from.addr, s.to_text, date,
            m.flags.seen, m.flags.flagged, m.flags.answered,
            // Only files make a message this large.
            s.has_files || !whole, bytes, s.snippet, thread_of(db, account, s)?
        ])?;
    if added == 1 {
        let id = db.last_insert_rowid();
        if whole {
            db.prepare_cached("INSERT INTO sources (message_id, raw) VALUES (?1, ?2)")?
                .execute(params![id, m.raw])?;
        }
        index(db, id, s)?;
    }
    Ok(())
}

// ---- folders that exist only on this PC, for POP3

/// Finds the folder with this role or makes it. Also returns the next free uid in it.
fn local_folder(db: &Connection, account: i64, role: Role) -> Result<(i64, u32)> {
    let name = match role {
        Role::Inbox => "Inbox",
        Role::Drafts => "Drafts",
        Role::Sent => "Sent",
        Role::Archive => "Archive",
        Role::Trash => "Trash",
        Role::Junk => "Junk",
    };
    db.execute(
        "INSERT OR IGNORE INTO folders (account_id, path, name, role) VALUES (?1, ?2, ?3, ?2)",
        params![account, role.word(), name],
    )?;
    Ok(db.query_row(
        "SELECT f.id, (SELECT coalesce(max(m.uid), 0) + 1 FROM messages m WHERE m.folder_id = f.id)
         FROM folders f WHERE f.account_id = ?1 AND f.role = ?2",
        params![account, role.word()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

pub fn pop_seen(db: &Connection, account: i64) -> Result<HashSet<String>> {
    let mut q = db.prepare_cached("SELECT uidl FROM pop_seen WHERE account_id = ?1")?;
    let rows = q.query_map([account], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Saves a downloaded message and that it was downloaded, both or neither. Once this returns, the
/// server's copy may go.
pub fn keep_popped(db: &mut Connection, account: i64, uidl: &str, mut m: Fetched) -> Result<()> {
    let tx = db.transaction()?;
    let (folder, uid) = local_folder(&tx, account, Role::Inbox)?;
    m.uid = uid;
    insert(&tx, account, folder, &m, None)?;
    tx.execute(
        "INSERT INTO pop_seen (account_id, uidl) VALUES (?1, ?2)",
        params![account, uidl],
    )?;
    Ok(tx.commit()?)
}

pub fn last_id(db: &Connection) -> Result<i64> {
    Ok(
        db.query_row("SELECT coalesce(max(id), 0) FROM messages", [], |r| {
            r.get(0)
        })?,
    )
}

/// Unread mail in the inbox that was stored after `before`, oldest first.
pub fn arrived(db: &Connection, account: i64, before: i64) -> Result<Vec<i64>> {
    let mut q = db.prepare_cached(
        "SELECT m.id FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE f.account_id = ?1 AND f.role = 'inbox' AND m.id > ?2 AND m.seen = 0 ORDER BY m.date",
    )?;
    let rows = q.query_map([account, before], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Puts a sent message into the local Sent folder and lets go of its draft.
pub fn keep_sent(db: &mut Connection, account: i64, draft: i64, mut m: Fetched) -> Result<()> {
    let tx = db.transaction()?;
    let (folder, uid) = local_folder(&tx, account, Role::Sent)?;
    m.uid = uid;
    insert(&tx, account, folder, &m, None)?;
    tx.execute("DELETE FROM drafts WHERE id = ?1", [draft])?;
    Ok(tx.commit()?)
}

pub fn move_local(db: &mut Connection, account: i64, ids: &[i64], role: Role) -> Result<()> {
    let tx = db.transaction()?;
    for id in ids {
        let (folder, uid) = local_folder(&tx, account, role)?;
        tx.execute(
            "UPDATE messages SET folder_id = ?2, uid = ?3 WHERE id = ?1 AND folder_id != ?2",
            params![id, folder, uid],
        )?;
    }
    Ok(tx.commit()?)
}

/// Finds the conversation of a message by the Message-IDs it names. Mail arrives newest first, so a
/// message can turn out to be the link between conversations that looked separate: they are joined.
fn thread_of(db: &Connection, account: i64, s: &message::Summary) -> Result<i64> {
    let ids: Vec<&String> = s.message_id.iter().chain(&s.refs).collect();
    let mut known: Vec<i64> = Vec::new();
    for id in &ids {
        known.extend(
            db.prepare_cached("SELECT thread FROM thread_refs WHERE account_id = ?1 AND ref = ?2")?
                .query_row(params![account, id], |r| r.get::<_, i64>(0))
                .optional()?,
        );
    }
    known.sort_unstable();
    known.dedup();
    let thread = match known.first() {
        Some(t) => *t,
        None => {
            db.prepare_cached("INSERT INTO threads (account_id) VALUES (?1)")?
                .execute([account])?;
            db.last_insert_rowid()
        }
    };
    for old in known.iter().skip(1) {
        for sql in [
            "UPDATE messages SET thread = ?1 WHERE thread = ?2",
            "UPDATE thread_refs SET thread = ?1 WHERE thread = ?2",
        ] {
            db.prepare_cached(sql)?.execute([thread, *old])?;
        }
        db.execute("DELETE FROM threads WHERE id = ?1", [old])?;
    }
    for id in ids {
        db.prepare_cached(
            "INSERT OR IGNORE INTO thread_refs (account_id, ref, thread) VALUES (?1, ?2, ?3)",
        )?
        .execute(params![account, id, thread])?;
    }
    Ok(thread)
}

fn index(db: &Connection, id: i64, s: &message::Summary) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO search (rowid, subject, sender, recipients, body) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        id,
        s.subject,
        format!("{} {}", s.from.name, s.from.addr),
        s.recipients,
        s.body
    ])?;
    Ok(())
}

pub fn source(db: &Connection, id: i64) -> Result<Option<Vec<u8>>> {
    Ok(db
        .prepare_cached("SELECT raw FROM sources WHERE message_id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?)
}

/// Stores the text of a large message once it has been opened.
pub fn add_source(db: &mut Connection, id: i64, raw: &[u8]) -> Result<()> {
    let s = message::summarize(raw);
    let tx = db.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO sources (message_id, raw) VALUES (?1, ?2)",
        params![id, raw],
    )?;
    tx.execute(
        "UPDATE messages SET snippet = ?2, has_files = ?3 WHERE id = ?1",
        params![id, s.snippet, s.has_files],
    )?;
    tx.execute("DELETE FROM search WHERE rowid = ?1", [id])?;
    index(&tx, id, &s)?;
    Ok(tx.commit()?)
}

#[derive(Debug, Serialize)]
pub struct Box {
    /// What `list` takes: a role, "starred" or "f:<id>".
    pub key: String,
    pub name: String,
    pub role: Option<Role>,
    pub count: i64,
}

/// Account 0 stands for all accounts, here and in `list` and `search`.
/// The standard folders always exist here; on the server they are created when first needed.
pub fn boxes(db: &Connection, account: i64) -> Result<Vec<Box>> {
    let mut q = db.prepare_cached(
        "SELECT f.id, f.name, f.role, (SELECT count(*) FROM messages m WHERE m.folder_id = f.id AND (m.seen = 0 OR f.role = 'drafts'))
         FROM folders f WHERE f.account_id = ?1 OR (?1 = 0 AND f.role IS NOT NULL) ORDER BY f.name COLLATE NOCASE",
    )?;
    let rows = q.query_map([account], |r| {
        let role = r
            .get::<_, Option<String>>(2)?
            .and_then(|s| Role::from_word(&s));
        Ok(Box {
            key: role.map_or(format!("f:{}", r.get::<_, i64>(0)?), |r| r.word().into()),
            name: r.get(1)?,
            role,
            count: r.get(3)?,
        })
    })?;
    let mut found: Vec<Box> = rows.collect::<rusqlite::Result<_>>()?;
    let local = local_drafts(db, account)?;
    let extra = local.iter().filter(|d| d.2.is_none()).count() as i64;
    let mut out = Vec::new();
    for (key, name) in [
        ("inbox", "Inbox"),
        ("starred", "Starred"),
        ("drafts", "Drafts"),
        ("sent", "Sent"),
        ("archive", "Archive"),
        ("trash", "Trash"),
        ("junk", "Junk"),
    ] {
        let mut count: i64 = found.iter().filter(|b| b.key == key).map(|b| b.count).sum();
        if key == "drafts" {
            count += extra;
        }
        found.retain(|b| b.key != key);
        out.push(Box {
            key: key.into(),
            name: name.into(),
            role: Role::from_word(key),
            count,
        });
    }
    out.extend(found);
    Ok(out)
}

/// Unread messages in the inbox of every account that has any.
pub fn unread(db: &Connection) -> Result<Vec<(i64, i64)>> {
    let mut q = db.prepare_cached(
        "SELECT f.account_id, count(*) FROM folders f JOIN messages m ON m.folder_id = f.id
         WHERE f.role = 'inbox' AND m.seen = 0 GROUP BY f.account_id",
    )?;
    let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Newest first. `threads` runs alongside, so that an open conversation can be followed when a new
/// reply takes its place in the list.
#[derive(Debug, Default, Serialize)]
pub struct List {
    pub ids: Vec<i64>,
    pub dates: Vec<i64>,
    pub threads: Vec<i64>,
}

/// One entry per conversation: its newest message in this folder. Drafts are listed one by one.
/// Numbers only: small enough to send whole for 50,000 messages, so the list can be laid out at
/// once and load its visible rows with `rows`.
pub fn list(db: &Connection, account: i64, key: &str) -> Result<List> {
    let (filter, value) = match key.strip_prefix("f:") {
        Some(id) => ("m.folder_id = CAST(?2 AS INTEGER)", id),
        None if key == "starred" => (
            "m.flagged = 1 AND coalesce(f.role, '') NOT IN ('trash', 'junk') AND ?2 != ''",
            key,
        ),
        None => ("f.role = ?2", key),
    };
    let mut q = db.prepare_cached(&format!(
        "SELECT m.id, m.date, m.thread FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE (?1 = 0 OR f.account_id = ?1) AND {filter} ORDER BY m.date DESC, m.uid DESC"
    ))?;
    let mut out = List::default();
    let mut seen = HashSet::new();
    let local = if key == "drafts" {
        local_drafts(db, account)?
    } else {
        Vec::new()
    };
    let replaced: HashSet<i64> = local.iter().filter_map(|d| d.2).collect();
    let mut local = local.into_iter().peekable();
    let mut add_local = |out: &mut List, newer_than: i64| {
        while let Some((id, date, _)) = local.next_if(|d| d.1 >= newer_than) {
            out.ids.push(-id);
            out.dates.push(date);
            out.threads.push(-id);
        }
    };
    let mut rows = q.query(params![account, value])?;
    while let Some(r) = rows.next()? {
        let (id, date, thread) = (r.get(0)?, r.get(1)?, r.get(2)?);
        if key == "drafts" {
            add_local(&mut out, date);
            if replaced.contains(&id) {
                continue;
            }
        } else if !seen.insert(thread) {
            continue;
        }
        out.ids.push(id);
        out.dates.push(date);
        out.threads.push(thread);
    }
    add_local(&mut out, i64::MIN);
    Ok(out)
}

/// Every message containing all the words, or words starting with them. Trash and Junk are searched
/// only when `key` says one of them is open.
pub fn search(db: &Connection, account: i64, key: &str, text: &str) -> Result<List> {
    // Quoted, so that nothing typed is read as search syntax.
    let words: Vec<String> = text
        .split_whitespace()
        .filter(|w| w.contains(char::is_alphanumeric))
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    let mut out = List::default();
    if words.is_empty() {
        return Ok(out);
    }
    let apart = if matches!(key, "trash" | "junk") {
        key
    } else {
        ""
    };
    let mut q = db.prepare_cached(
        "SELECT m.id, m.date, m.thread, f.account_id, m.message_id
         FROM search s JOIN messages m ON m.id = s.rowid JOIN folders f ON f.id = m.folder_id
         WHERE search MATCH ?1 AND (?2 = 0 OR f.account_id = ?2)
           AND CASE WHEN ?3 = '' THEN coalesce(f.role, '') NOT IN ('trash', 'junk') ELSE f.role = ?3 END
         ORDER BY m.date DESC, f.role = 'inbox' DESC, m.uid DESC",
    )?;
    // Some services list one message in several folders.
    let mut seen: HashSet<(i64, String)> = HashSet::new();
    let mut rows = q.query(params![words.join(" "), account, apart])?;
    while let Some(r) = rows.next()? {
        if let Some(id) = r.get::<_, Option<String>>(4)?
            && !seen.insert((r.get(3)?, id))
        {
            continue;
        }
        out.ids.push(r.get(0)?);
        out.dates.push(r.get(1)?);
        out.threads.push(r.get(2)?);
    }
    Ok(out)
}

pub struct Member {
    pub id: i64,
    pub folder: i64,
    pub seen: bool,
    pub flagged: bool,
    message_id: Option<String>,
}

/// The conversation as seen from one of its messages, oldest first. Trash, Junk and Drafts stay
/// apart: from outside they are left out, and inside Trash or Junk only that folder counts.
pub fn members(db: &Connection, id: i64) -> Result<Vec<Member>> {
    let mut q = db.prepare_cached(
        "SELECT m.id, m.folder_id, m.seen, m.flagged, m.message_id
         FROM messages me JOIN folders mine ON mine.id = me.folder_id
         JOIN messages m ON m.thread = me.thread JOIN folders f ON f.id = m.folder_id
         WHERE me.id = ?1 AND CASE coalesce(mine.role, '')
             WHEN 'drafts' THEN m.id = me.id
             WHEN 'trash' THEN f.id = mine.id
             WHEN 'junk' THEN f.id = mine.id
             ELSE coalesce(f.role, '') NOT IN ('trash', 'junk', 'drafts') END
         ORDER BY m.date, m.uid",
    )?;
    let rows = q.query_map([id], |r| {
        Ok(Member {
            id: r.get(0)?,
            folder: r.get(1)?,
            seen: r.get(2)?,
            flagged: r.get(3)?,
            message_id: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Leaves out second copies, such as the one in Sent of a message to oneself. The copy in the folder
/// of `id` stays.
fn distinct(all: Vec<Member>, id: i64) -> Vec<Member> {
    let home = all.iter().find(|m| m.id == id).map(|m| m.folder);
    let mut best: HashMap<String, i64> = HashMap::new();
    for m in &all {
        if let Some(key) = &m.message_id {
            let kept = best.entry(key.clone()).or_insert(m.id);
            if m.id == id || (Some(m.folder) == home && *kept != id) {
                *kept = m.id;
            }
        }
    }
    all.into_iter()
        .filter(|m| m.message_id.as_ref().is_none_or(|k| best[k] == m.id))
        .collect()
}

/// The messages of the conversation around `id`, oldest first.
pub fn thread(db: &Connection, id: i64) -> Result<Vec<Line>> {
    let ids: Vec<i64> = distinct(members(db, id)?, id)
        .iter()
        .map(|m| m.id)
        .collect();
    rows(db, &ids, false)
}

#[derive(Debug, Serialize)]
pub struct Line {
    pub id: i64,
    pub account: i64,
    pub from: Person,
    pub to: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub files: bool,
    /// Opens in the composer.
    pub draft: bool,
    /// Messages in the conversation. 1 when single messages are listed.
    pub count: usize,
}

/// With `whole`, each line stands for the conversation of its message.
pub fn rows(db: &Connection, ids: &[i64], whole: bool) -> Result<Vec<Line>> {
    let mut q = db.prepare_cached(
        "SELECT m.id, m.from_name, m.from_addr, m.to_text, m.subject, m.snippet, m.date, m.seen, m.flagged, m.answered, m.has_files, f.account_id, coalesce(f.role, '') = 'drafts'
         FROM messages m JOIN folders f ON f.id = m.folder_id WHERE m.id = ?1",
    )?;
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if id < 0 {
            out.extend(draft_line(db, -id)?);
            continue;
        }
        let line = q.query_row([id], |r| {
            Ok(Line {
                id: r.get(0)?,
                from: Person {
                    name: r.get(1)?,
                    addr: r.get(2)?,
                },
                to: r.get(3)?,
                subject: r.get(4)?,
                snippet: r.get(5)?,
                date: r.get(6)?,
                seen: r.get(7)?,
                flagged: r.get(8)?,
                answered: r.get(9)?,
                files: r.get(10)?,
                account: r.get(11)?,
                draft: r.get(12)?,
                count: 1,
            })
        });
        let Some(mut line) = line.optional()? else {
            continue;
        };
        if whole {
            let all = members(db, id)?;
            line.seen = all.iter().all(|m| m.seen);
            line.flagged = all.iter().any(|m| m.flagged);
            line.count = distinct(all, id).len();
        }
        out.push(line);
    }
    Ok(out)
}

pub struct Place {
    pub account: i64,
    pub folder: StoredFolder,
    pub ids: Vec<i64>,
    pub uids: Vec<u32>,
}

/// Where the messages live, one entry per folder. Messages that are already gone are left out.
pub fn places(db: &Connection, ids: &[i64]) -> Result<Vec<Place>> {
    let mut q = db.prepare_cached(
        "SELECT f.account_id, f.id, f.path, f.role, m.uid FROM messages m JOIN folders f ON f.id = m.folder_id WHERE m.id = ?1",
    )?;
    let mut out: Vec<Place> = Vec::new();
    for &id in ids {
        let found = q
            .query_row([id], |r| {
                let folder = StoredFolder {
                    id: r.get(1)?,
                    path: r.get(2)?,
                    role: r
                        .get::<_, Option<String>>(3)?
                        .and_then(|s| Role::from_word(&s)),
                };
                Ok((r.get::<_, i64>(0)?, folder, r.get::<_, u32>(4)?))
            })
            .optional()?;
        let Some((account, folder, uid)) = found else {
            continue;
        };
        match out.iter_mut().find(|p| p.folder.id == folder.id) {
            Some(p) => {
                p.ids.push(id);
                p.uids.push(uid);
            }
            None => out.push(Place {
                account,
                folder,
                ids: vec![id],
                uids: vec![uid],
            }),
        }
    }
    Ok(out)
}

pub fn set_flag(db: &mut Connection, ids: &[i64], column: &'static str, on: bool) -> Result<()> {
    let tx = db.transaction()?;
    for id in ids {
        tx.execute(
            &format!("UPDATE messages SET {column} = ?2 WHERE id = ?1"),
            params![id, on],
        )?;
    }
    Ok(tx.commit()?)
}

pub fn remove(db: &mut Connection, ids: &[i64]) -> Result<()> {
    let tx = db.transaction()?;
    for id in ids {
        tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
    }
    Ok(tx.commit()?)
}

pub fn images_allowed(db: &Connection, addr: &str) -> Result<bool> {
    let addr = addr.to_lowercase();
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM image_senders WHERE addr = ?1 AND addr != '')",
        [addr],
        |r| r.get(0),
    )?)
}

pub fn allow_images(db: &Connection, addr: &str) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO image_senders (addr) VALUES (?1)",
        [addr.to_lowercase()],
    )?;
    Ok(())
}

/// What the composer edits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub id: i64,
    pub account: i64,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    /// The text of a message without formatting.
    pub body: String,
    /// Whether `html` counts instead of `body`.
    pub rich: bool,
    pub html: String,
    /// The message this one answers.
    pub reply_to: Option<i64>,
    /// A reply or forward, which has its own default signature.
    pub answers: bool,
    pub signature: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct File {
    pub id: i64,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub inline: bool,
    /// Copied completely.
    pub ready: bool,
}

pub fn millis() -> i64 {
    let now = std::time::SystemTime::now();
    let since = now.duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

fn json(d: &Draft) -> Result<String> {
    serde_json::to_string(d).map_err(|e| Fail::other(e.to_string()))
}

pub fn add_draft(db: &Connection, d: &mut Draft, open: bool, replaces: Option<i64>) -> Result<()> {
    db.execute(
        "INSERT INTO drafts (account_id, draft, updated, open, dirty, replaces) VALUES (?1, '{}', ?2, ?3, ?4 IS NULL, ?4)",
        params![d.account, millis(), open, replaces],
    )?;
    d.id = db.last_insert_rowid();
    db.execute(
        "UPDATE drafts SET draft = ?2 WHERE id = ?1",
        params![d.id, json(d)?],
    )?;
    Ok(())
}

/// Refuses when the message is on its way, so that nothing sent differs from what is stored.
pub fn save_draft(db: &Connection, d: &Draft) -> Result<()> {
    let n = db.execute(
        "UPDATE drafts SET draft = ?2, account_id = ?3, updated = ?4, dirty = dirty OR draft != ?2
         WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = drafts.id)",
        params![d.id, json(d)?, d.account, millis()],
    )?;
    if n == 0 {
        return Err(Fail::other("This draft is no longer here."));
    }
    Ok(())
}

pub fn draft(db: &Connection, id: i64) -> Result<Draft> {
    let text: Option<String> = db
        .query_row("SELECT draft FROM drafts WHERE id = ?1", [id], |r| r.get(0))
        .optional()?;
    let text = text.ok_or_else(|| Fail::other("This draft is no longer here."))?;
    let mut d: Draft = serde_json::from_str(&text).map_err(|e| Fail::other(e.to_string()))?;
    d.id = id; // drafts from before migration 5 do not know theirs
    Ok(d)
}

pub fn files(db: &Connection, draft: i64) -> Result<Vec<File>> {
    let mut q = db.prepare_cached(
        "SELECT id, name, mime, size, inline, ready FROM files WHERE draft_id = ?1 ORDER BY id",
    )?;
    let rows = q.query_map([draft], |r| {
        Ok(File {
            id: r.get(0)?,
            name: r.get(1)?,
            mime: r.get(2)?,
            size: r.get(3)?,
            inline: r.get(4)?,
            ready: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A draft in the list of messages. Its id is negative, so that it is never taken for one on a server.
fn draft_line(db: &Connection, id: i64) -> Result<Option<Line>> {
    let found = db
        .prepare_cached(
            "SELECT d.draft, d.updated, a.id, a.from_name, a.email, EXISTS (SELECT 1 FROM files f WHERE f.draft_id = d.id AND f.inline = 0)
             FROM drafts d JOIN accounts a ON a.id = d.account_id WHERE d.id = ?1",
        )?
        .query_row([id], |r| {
            let d: Draft = serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default();
            let text = if d.rich {
                crate::compose::to_text(&d.html)
            } else {
                d.body
            };
            Ok(Line {
                id: -id,
                account: r.get(2)?,
                from: Person {
                    name: r.get(3)?,
                    addr: r.get(4)?,
                },
                to: d.to,
                subject: d.subject,
                snippet: text.split_whitespace().take(40).collect::<Vec<_>>().join(" "),
                date: r.get::<_, i64>(1)? / 1000,
                seen: true,
                flagged: false,
                answered: false,
                files: r.get(5)?,
                draft: true,
                count: 1,
            })
        });
    Ok(found.optional()?)
}

/// Drafts that are only on this PC, newest first, and the messages they stand in for.
fn local_drafts(db: &Connection, account: i64) -> Result<Vec<(i64, i64, Option<i64>)>> {
    let mut q = db.prepare_cached(
        "SELECT id, updated / 1000, replaces FROM drafts d WHERE (?1 = 0 OR account_id = ?1)
           AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = d.id) ORDER BY updated DESC",
    )?;
    let rows = q.query_map([account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Serialize)]
pub struct Waiting {
    pub id: i64,
    pub account: i64,
    pub state: String,
    pub error: String,
    pub to: String,
    pub subject: String,
    /// When it will be sent, in milliseconds.
    pub due: i64,
}

pub fn outbox(db: &Connection) -> Result<Vec<Waiting>> {
    let mut q = db.prepare_cached(
        "SELECT o.id, d.account_id, o.state, o.error, d.draft, o.due FROM outbox o JOIN drafts d ON d.id = o.draft_id
         WHERE o.state != 'sent' ORDER BY o.id",
    )?;
    let rows = q.query_map([], |r| {
        let d: Draft = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
        Ok(Waiting {
            id: r.get(0)?,
            account: r.get(1)?,
            state: r.get(2)?,
            error: r.get(3)?,
            to: d.to,
            subject: d.subject,
            due: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn set_outbox(db: &Connection, id: i64, state: &str, error: &str) -> Result<()> {
    db.execute(
        "UPDATE outbox SET state = ?2, error = ?3, doubt = doubt OR ?2 = 'uncertain' WHERE id = ?1",
        params![id, state, error],
    )?;
    Ok(())
}

/// Takes an entry for sending. Only one caller can succeed, and none after it was taken back.
pub fn claim(db: &Connection, id: i64, held: bool) -> Result<bool> {
    let states = if held {
        "('held')"
    } else {
        "('failed', 'uncertain')"
    };
    let n = db.execute(
        &format!(
            "UPDATE outbox SET state = 'sending', error = '' WHERE id = ?1 AND state IN {states}"
        ),
        [id],
    )?;
    Ok(n == 1)
}

/// Not sent. If an earlier attempt may have arrived, that is still so.
pub fn outbox_failed(db: &Connection, id: i64, error: &str) -> Result<()> {
    db.execute(
        "UPDATE outbox SET state = iif(doubt, 'uncertain', 'failed'), error = ?2 WHERE id = ?1",
        params![id, error],
    )?;
    Ok(())
}

/// Messages that are still waiting become drafts again. Returns how many.
pub fn release_held(db: &Connection) -> Result<usize> {
    Ok(db.execute("DELETE FROM outbox WHERE state = 'held'", [])?)
}

/// Run once at start: whatever was in flight when Talaria last stopped is not in flight now.
/// Returns how many messages went back to being drafts.
pub fn recover_outbox(db: &Connection) -> Result<usize> {
    db.execute_batch(
        "UPDATE outbox SET state = 'uncertain', doubt = 1, error = 'Talaria stopped while this message was being sent.' WHERE state = 'data';
         UPDATE outbox SET state = 'uncertain', error = 'Talaria stopped before it was sent again.' WHERE state = 'sending' AND doubt = 1;
         UPDATE outbox SET state = 'held' WHERE state = 'sending';
         DELETE FROM files WHERE ready = 0;",
    )?;
    release_held(db)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Signature {
    /// 0 for a new one.
    pub id: i64,
    pub account: i64,
    pub name: String,
    pub html: String,
    pub for_new: bool,
    pub for_reply: bool,
}

pub fn signatures(db: &Connection) -> Result<Vec<Signature>> {
    let mut q = db.prepare_cached(
        "SELECT id, account_id, name, html, for_new, for_reply FROM signatures ORDER BY name COLLATE NOCASE, id",
    )?;
    let rows = q.query_map([], |r| {
        Ok(Signature {
            id: r.get(0)?,
            account: r.get(1)?,
            name: r.get(2)?,
            html: r.get(3)?,
            for_new: r.get(4)?,
            for_reply: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn save_signature(db: &mut Connection, s: &Signature) -> Result<i64> {
    let tx = db.transaction()?;
    // One default of each kind per account.
    tx.execute(
        "UPDATE signatures SET for_new = for_new AND NOT ?2, for_reply = for_reply AND NOT ?3 WHERE account_id = ?1",
        params![s.account, s.for_new, s.for_reply],
    )?;
    let id = (s.id != 0).then_some(s.id);
    tx.execute(
        "INSERT INTO signatures (id, account_id, name, html, for_new, for_reply) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (id) DO UPDATE SET name = ?3, html = ?4, for_new = ?5, for_reply = ?6",
        params![id, s.account, s.name, s.html, s.for_new, s.for_reply],
    )?;
    let id = id.unwrap_or_else(|| tx.last_insert_rowid());
    tx.commit()?;
    Ok(id)
}

pub fn setting(db: &Connection, key: &str) -> Result<Option<String>> {
    Ok(db
        .prepare_cached("SELECT value FROM settings WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()?)
}

pub fn set_setting(db: &Connection, key: &str, value: &str) -> Result<()> {
    db.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
        params![key, value],
    )?;
    Ok(())
}

pub fn set_color(db: &Connection, account: i64, color: u8) -> Result<()> {
    db.execute(
        "UPDATE accounts SET color = ?2 WHERE id = ?1",
        params![account, color],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imap::Listed;

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("t.db")).unwrap();
        let server = |port| Server {
            host: "h".into(),
            port,
            tls: Tls::Implicit,
            user: "u".into(),
        };
        let s = Settings {
            name: "A".into(),
            from_name: "Ann".into(),
            email: "a@example.test".into(),
            protocol: Protocol::Imap,
            provider: None,
            leave_on_server: true,
            incoming: server(993),
            outgoing: server(465),
        };
        assert_eq!(add_account(&db, &s, "k").unwrap(), 1);
        assert_eq!(account(&db, 1).unwrap().settings, s);
        (dir, db)
    }

    fn listed(uid: u32, seen: bool) -> Listed {
        Listed {
            uid,
            size: 10,
            flags: Flags {
                seen,
                ..Flags::default()
            },
        }
    }

    fn mail(uid: u32, date: &str) -> Fetched {
        let raw = format!("Subject: s{uid}\r\n{date}\r\nhello").into_bytes();
        Fetched::new(uid, Flags::default(), 1000, raw)
    }

    #[test]
    fn sync_state_follows_the_server() {
        let (_dir, mut db) = db();
        let inbox = [Folder {
            path: "INBOX".into(),
            name: "Inbox".into(),
            role: Some(Role::Inbox),
        }];
        let f = save_folders(&mut db, 1, &inbox).unwrap()[0].id;

        let (missing, _) = apply_listing(
            &mut db,
            f,
            7,
            &Listing::All(vec![listed(1, false), listed(2, false), listed(3, false)]),
        )
        .unwrap();
        assert_eq!(missing, [(3, 10), (2, 10), (1, 10)], "newest first");
        // Cut short after one download: the rest is still missing next time, and nothing is stored twice.
        add_messages(&mut db, f, &[mail(3, "")], None).unwrap();
        add_messages(&mut db, f, &[mail(3, "")], None).unwrap();
        let (missing, changed) = apply_listing(
            &mut db,
            f,
            7,
            &Listing::All(vec![listed(1, false), listed(2, false), listed(3, false)]),
        )
        .unwrap();
        assert_eq!((missing.len(), changed), (2, false));
        add_messages(&mut db, f, &[mail(1, ""), mail(2, "")], None).unwrap();

        // Read elsewhere, deleted elsewhere, marked as deleted by a program that does not expunge.
        let gone = Listed {
            flags: Flags {
                deleted: true,
                ..Flags::default()
            },
            ..listed(2, false)
        };
        let (missing, changed) =
            apply_listing(&mut db, f, 7, &Listing::All(vec![gone, listed(3, true)])).unwrap();
        assert!(missing.is_empty() && changed);
        let left = rows(&db, &list(&db, 1, "inbox").unwrap().ids, true).unwrap();
        assert_eq!(
            (left.len(), left[0].subject.as_str(), left[0].seen),
            (1, "s3", true)
        );

        // The server renumbered: the same uid is another message now.
        let (missing, changed) =
            apply_listing(&mut db, f, 8, &Listing::All(vec![listed(3, false)])).unwrap();
        assert_eq!((missing.len(), changed), (1, true));

        // A folder that disappears takes its mail with it.
        add_messages(&mut db, f, &[mail(3, "")], None).unwrap();
        save_folders(&mut db, 1, &[]).unwrap();
        let hits: i64 = db.query_row("SELECT (SELECT count(*) FROM messages) + (SELECT count(*) FROM search WHERE search MATCH 'hello')", [], |r| r.get(0)).unwrap();
        assert_eq!(hits, 0);
    }

    #[test]
    fn dates_from_the_future_are_not_believed() {
        let (_dir, mut db) = db();
        let inbox = [Folder {
            path: "INBOX".into(),
            name: "Inbox".into(),
            role: Some(Role::Inbox),
        }];
        let f = save_folders(&mut db, 1, &inbox).unwrap()[0].id;
        add_messages(
            &mut db,
            f,
            &[mail(1, "Date: Mon, 1 Jan 2099 00:00:00 +0000\r\n")],
            None,
        )
        .unwrap();
        assert_eq!(list(&db, 1, "inbox").unwrap().dates, [1000]);
    }

    /// Folders of account 1: 1 inbox, 2 sent, 3 trash.
    fn three(db: &mut Connection) -> [i64; 3] {
        let f = |path: &str, role| Folder {
            path: path.into(),
            name: path.into(),
            role: Some(role),
        };
        let all = [
            f("INBOX", Role::Inbox),
            f("Sent", Role::Sent),
            f("Trash", Role::Trash),
        ];
        let got = save_folders(db, 1, &all).unwrap();
        [got[0].id, got[1].id, got[2].id]
    }

    fn talk(uid: u32, head: &str) -> Fetched {
        let date = format!("Date: Mon, 5 Jan 2026 10:{uid:02}:00 +0000\r\n{head}");
        mail(uid, &date)
    }

    #[test]
    fn conversations_form_in_any_order() {
        let (_dir, mut db) = db();
        let [inbox, sent, trash] = three(&mut db);
        // Newest first, as sync delivers. 4 and 1 share nothing until 2 links them.
        add_messages(
            &mut db,
            inbox,
            &[talk(4, "Message-ID: <d@x>\r\nIn-Reply-To: <c@x>\r\n")],
            None,
        )
        .unwrap();
        add_messages(&mut db, inbox, &[talk(1, "Message-ID: <a@x>\r\n")], None).unwrap();
        add_messages(
            &mut db,
            inbox,
            &[talk(5, "Subject: other\r\n"), talk(6, "")],
            None,
        )
        .unwrap();
        assert_eq!(list(&db, 1, "inbox").unwrap().ids.len(), 4);
        add_messages(
            &mut db,
            sent,
            &[talk(2, "Message-ID: <c@x>\r\nReferences: <a@x>\r\n")],
            None,
        )
        .unwrap();
        let l = list(&db, 1, "inbox").unwrap();
        assert_eq!(
            l.ids.len(),
            3,
            "messages without a Message-ID stay on their own"
        );
        let head = rows(&db, &l.ids[2..], true).unwrap().remove(0);
        assert_eq!(
            (head.subject.as_str(), head.count, head.seen),
            ("s4", 3, false)
        );
        let subjects = |id| -> Vec<String> {
            thread(&db, id)
                .unwrap()
                .into_iter()
                .map(|m| m.subject)
                .collect()
        };
        assert_eq!(subjects(head.id), ["s1", "s2", "s4"]);

        // A second copy of one message counts once, and Trash stays apart.
        add_messages(&mut db, sent, &[talk(4, "Message-ID: <d@x>\r\n")], None).unwrap();
        add_messages(&mut db, trash, &[talk(9, "In-Reply-To: <a@x>\r\n")], None).unwrap();
        let again = rows(&db, &[head.id], true).unwrap().remove(0);
        assert_eq!(again.count, 3);
        assert_eq!(
            thread(&db, head.id).unwrap()[2].id,
            head.id,
            "the copy that is open stays"
        );
        let binned = list(&db, 1, "trash").unwrap().ids;
        assert_eq!(thread(&db, binned[0]).unwrap().len(), 1);
    }

    #[test]
    fn accounts_share_a_list_but_not_conversations() {
        let (_dir, mut db) = db();
        let s = account(&db, 1).unwrap().settings;
        assert_eq!(add_account(&db, &s, "k2").unwrap(), 2);
        assert_eq!(accounts(&db).unwrap()[1].color, 1, "a colour of its own");
        let [inbox, ..] = three(&mut db);
        let other = [Folder {
            path: "INBOX".into(),
            name: "Inbox".into(),
            role: Some(Role::Inbox),
        }];
        let second = save_folders(&mut db, 2, &other).unwrap()[0].id;
        for f in [inbox, second] {
            add_messages(&mut db, f, &[talk(1, "Message-ID: <a@x>\r\n")], None).unwrap();
        }
        assert_eq!(list(&db, 0, "inbox").unwrap().ids.len(), 2);
        assert_eq!(list(&db, 2, "inbox").unwrap().ids.len(), 1);
        assert_eq!(boxes(&db, 0).unwrap()[0].count, 2);
        assert_eq!(unread(&db).unwrap(), [(1, 1), (2, 1)]);
        assert_eq!(search(&db, 0, "inbox", "hello").unwrap().ids.len(), 2);
        assert_eq!(search(&db, 2, "inbox", "hello").unwrap().ids.len(), 1);
    }

    #[test]
    fn search_takes_words_literally() {
        let (_dir, mut db) = db();
        let [inbox, _, trash] = three(&mut db);
        let from = "From: Zoë Müller <zoe.m@example.test>\r\n";
        add_messages(&mut db, inbox, &[talk(1, from), talk(2, "")], None).unwrap();
        add_messages(&mut db, trash, &[talk(3, from)], None).unwrap();
        let hits = |key: &str, q: &str| search(&db, 1, key, q).unwrap().ids.len();
        assert_eq!(
            hits("inbox", "zoe"),
            1,
            "accents do not matter, Trash is left out"
        );
        assert_eq!(hits("trash", "zoe"), 1);
        assert_eq!(
            hits("inbox", "hel mül"),
            1,
            "beginnings of words, all of them"
        );
        assert_eq!(hits("inbox", "zoe.m@example.test"), 1);
        for odd in [
            "\"", "hello\"", "NOT", "a OR", "subject:", "*", "(", "-", "hello -", "",
        ] {
            assert!(search(&db, 1, "inbox", odd).is_ok(), "{odd}");
        }
        assert_eq!(
            hits("inbox", "hello NOT zoe"),
            0,
            "NOT is a word like any other"
        );
    }

    /// cargo test many -- --ignored --nocapture
    /// With TALARIA_MANY=<file>, the database is kept there, to measure the app with it.
    #[test]
    #[ignore = "a measurement"]
    fn many_messages() {
        use std::time::Instant;
        let (dir, mut db) = db();
        let [inbox, ..] = three(&mut db);
        let word = |n: u32| format!("w{}", n.wrapping_mul(2_654_435_761) >> 19);
        for start in (0..50_000u32).step_by(1000) {
            let batch: Vec<Fetched> = (start..start + 1000)
                .map(|n| {
                    let body: Vec<String> = (0..80).map(|i| word(n * 80 + i)).collect();
                    let raw = format!(
                        "Message-ID: <{n}@x>\r\nReferences: <{}@x>\r\nFrom: P{} <p@x.test>\r\nSubject: Report {n}\r\n\r\nhello {}",
                        n - n % 3, n % 300, body.join(" ")
                    );
                    Fetched::new(n + 1, Flags::default(), 1_600_000_000 + i64::from(n) * 600, raw.into_bytes())
                })
                .collect();
            add_messages(&mut db, inbox, &batch, None).unwrap();
        }
        if let Some(to) = std::env::var_os("TALARIA_MANY") {
            db.execute("VACUUM INTO ?1", [to.to_string_lossy()])
                .unwrap();
            return;
        }
        let db = crate::db::open_reader(&dir.path().join("t.db")).unwrap();
        let time = |what: &str, f: &dyn Fn() -> usize| {
            f();
            let mut runs: Vec<_> = (0..9)
                .map(|_| {
                    let t = Instant::now();
                    f();
                    t.elapsed().as_micros()
                })
                .collect();
            runs.sort_unstable();
            println!(
                "{what}: {} hits, median {} us, worst {} us",
                f(),
                runs[4],
                runs[8]
            );
        };
        time("list", &|| list(&db, 0, "inbox").unwrap().ids.len());
        for q in ["w77", "report 499", "w1", "w", "hello", "h"] {
            time(q, &|| search(&db, 0, "inbox", q).unwrap().ids.len());
        }
        let ids = list(&db, 0, "inbox").unwrap().ids;
        time("30 rows", &|| rows(&db, &ids[..30], true).unwrap().len());
        time("boxes", &|| boxes(&db, 0).unwrap().len());
        time("unread", &|| unread(&db).unwrap().len());
    }
}
