//! Every query on the local cache that is not a migration.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::error::{Fail, Result};
use crate::imap::{Fetched, Flags, Folder, Listed};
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
    pub incoming: Server,
    pub outgoing: Server,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub id: i64,
    pub settings: Settings,
    pub secret: String,
}

pub fn accounts(db: &Connection) -> Result<Vec<Account>> {
    let mut q = db.prepare_cached(
        "SELECT id, name, from_name, email, in_host, in_port, in_tls, in_user, out_host, out_port, out_tls, out_user, secret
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
                incoming: server(r, 4)?,
                outgoing: server(r, 8)?,
            },
            secret: r.get(12)?,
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

pub fn add_account(db: &Connection, s: &Settings, secret: &str) -> Result<i64> {
    db.execute(
        "INSERT INTO accounts (name, from_name, email, auth, in_protocol, in_host, in_port, in_tls, in_user, out_host, out_port, out_tls, out_user, secret)
         VALUES (?1, ?2, ?3, 'password', 'imap', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            s.name, s.from_name, s.email,
            s.incoming.host, s.incoming.port, s.incoming.tls.word(), s.incoming.user,
            s.outgoing.host, s.outgoing.port, s.outgoing.tls.word(), s.outgoing.user,
            secret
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

/// Brings the cache in line with what the server lists. Returns what is still to be downloaded as
/// (uid, size), newest first, and whether anything visible changed. Comparing whole sets, instead of
/// asking for "newer than", means a sync that was cut short repairs itself.
pub fn apply_listing(
    db: &mut Connection,
    folder: i64,
    validity: u32,
    listed: &[Listed],
) -> Result<(Vec<(u32, u32)>, bool)> {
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
            "UPDATE folders SET uid_validity = ?2 WHERE id = ?1",
            params![folder, validity],
        )?;
    }
    let mut local: HashMap<u32, (i64, Flags)> = {
        let mut q = tx.prepare_cached(
            "SELECT uid, id, seen, flagged, answered FROM messages WHERE folder_id = ?1",
        )?;
        let rows = q.query_map([folder], |r| {
            let flags = Flags {
                seen: r.get(2)?,
                flagged: r.get(3)?,
                answered: r.get(4)?,
                deleted: false,
            };
            Ok((r.get(0)?, (r.get(1)?, flags)))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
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
    for m in mail {
        let s = message::summarize(&m.raw);
        // A date in the future would pin the message to the top of the list for good.
        let date = s
            .date
            .filter(|d| *d > 0 && *d < now() + 86_400)
            .unwrap_or(if m.received > 0 { m.received } else { now() });
        let whole = size.is_none();
        let bytes = size
            .and_then(|s| s.get(&m.uid).copied())
            .unwrap_or(m.raw.len() as u32);
        let added = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO messages (folder_id, uid, message_id, subject, from_name, from_addr, to_text, date, seen, flagged, answered, has_files, size, snippet)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?
            .execute(params![
                folder, m.uid, s.message_id, s.subject, s.from.name, s.from.addr, s.to_text, date,
                m.flags.seen, m.flags.flagged, m.flags.answered,
                // Only files make a message this large.
                s.has_files || !whole, bytes, s.snippet
            ])?;
        if added == 1 {
            let id = tx.last_insert_rowid();
            if whole {
                tx.prepare_cached("INSERT INTO sources (message_id, raw) VALUES (?1, ?2)")?
                    .execute(params![id, m.raw])?;
            }
            index(&tx, id, &s)?;
        }
    }
    Ok(tx.commit()?)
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

/// The standard folders always exist here; on the server they are created when first needed.
pub fn boxes(db: &Connection, account: i64) -> Result<Vec<Box>> {
    let mut q = db.prepare_cached(
        "SELECT f.id, f.name, f.role, (SELECT count(*) FROM messages m WHERE m.folder_id = f.id AND (m.seen = 0 OR f.role = 'drafts'))
         FROM folders f WHERE f.account_id = ?1 ORDER BY f.name COLLATE NOCASE",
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
        let at = found.iter().position(|b| b.key == key);
        let count = at.map_or(0, |i| found.remove(i).count);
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

#[derive(Debug, Default, Serialize)]
pub struct List {
    pub ids: Vec<i64>,
    pub dates: Vec<i64>,
}

/// Ids and dates only: small enough to send whole for 50,000 messages, so the list can be laid out
/// at once and load its visible rows with `rows`.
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
        "SELECT m.id, m.date FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE f.account_id = ?1 AND {filter} ORDER BY m.date DESC, m.id DESC"
    ))?;
    let mut out = List::default();
    let mut rows = q.query(params![account, value])?;
    while let Some(r) = rows.next()? {
        out.ids.push(r.get(0)?);
        out.dates.push(r.get(1)?);
    }
    Ok(out)
}

#[derive(Debug, Serialize)]
pub struct Line {
    pub id: i64,
    pub from: Person,
    pub to: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub files: bool,
}

pub fn rows(db: &Connection, ids: &[i64]) -> Result<Vec<Line>> {
    let mut q = db.prepare_cached(
        "SELECT id, from_name, from_addr, to_text, subject, snippet, date, seen, flagged, answered, has_files
         FROM messages WHERE id = ?1",
    )?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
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
            })
        });
        out.extend(line.optional()?);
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

/// What the composer edits. Kept with the outbox entry so that nothing typed is ever lost.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Draft {
    pub account: i64,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    /// The message this one answers.
    pub reply_to: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Waiting {
    pub id: i64,
    pub state: String,
    pub error: String,
    pub draft: Draft,
}

pub fn outbox(db: &Connection) -> Result<Vec<Waiting>> {
    let mut q = db.prepare_cached(
        "SELECT id, state, error, draft FROM outbox WHERE state IN ('failed', 'uncertain') ORDER BY id",
    )?;
    let rows = q.query_map([], |r| {
        Ok(Waiting {
            id: r.get(0)?,
            state: r.get(1)?,
            error: r.get(2)?,
            draft: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn set_outbox(db: &Connection, id: i64, state: &str, error: &str) -> Result<()> {
    db.execute(
        "UPDATE outbox SET state = ?2, error = ?3 WHERE id = ?1",
        params![id, state, error],
    )?;
    Ok(())
}

/// Run once at start: whatever was in flight when Talaria last stopped is not in flight now.
pub fn recover_outbox(db: &Connection) -> Result<()> {
    db.execute_batch(
        "UPDATE outbox SET state = 'uncertain', error = 'Talaria stopped while this message was being sent.' WHERE state = 'data';
         UPDATE outbox SET state = 'failed', error = 'Talaria stopped before this message was sent.' WHERE state = 'sending';",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        Fetched {
            uid,
            flags: Flags::default(),
            received: 1000,
            raw: format!("Subject: s{uid}\r\n{date}\r\nhello").into_bytes(),
        }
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
            &[listed(1, false), listed(2, false), listed(3, false)],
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
            &[listed(1, false), listed(2, false), listed(3, false)],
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
        let (missing, changed) = apply_listing(&mut db, f, 7, &[gone, listed(3, true)]).unwrap();
        assert!(missing.is_empty() && changed);
        let left = rows(&db, &list(&db, 1, "inbox").unwrap().ids).unwrap();
        assert_eq!(
            (left.len(), left[0].subject.as_str(), left[0].seen),
            (1, "s3", true)
        );

        // The server renumbered: the same uid is another message now.
        let (missing, changed) = apply_listing(&mut db, f, 8, &[listed(3, false)]).unwrap();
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

    #[test]
    fn a_crash_never_leads_to_a_second_send() {
        let (_dir, db) = db();
        for state in ["sending", "data", "sent"] {
            db.execute("INSERT INTO outbox (account_id, state, message_id, draft, raw, created) VALUES (1, ?1, 'm', '{}', x'', 0)", [state]).unwrap();
        }
        recover_outbox(&db).unwrap();
        let states: Vec<_> = outbox(&db).unwrap().into_iter().map(|w| w.state).collect();
        assert_eq!(
            states,
            ["failed", "uncertain"],
            "nothing is left that would be sent without asking"
        );
    }
}
