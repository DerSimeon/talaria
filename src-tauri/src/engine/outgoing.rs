//! Drafts, their files, and the outbox. A draft keeps its row until its message was accepted, so
//! taking back, a crash or quitting never has to rebuild anything.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::atomic::Ordering::Relaxed;

use rusqlite::OptionalExtension;

use super::*;
use crate::compose::{self, Part, Quote};
use crate::message::Carried;
use crate::store::{Draft, File};

/// Everything a message carries. No provider takes more, and it has to fit into memory.
const MOST: i64 = 100_000_000;

/// A draft with its files, as the composer needs it.
#[derive(Debug, Serialize)]
pub struct Writing {
    pub draft: Draft,
    pub files: Vec<FileView>,
}

#[derive(Debug, Serialize)]
pub struct FileView {
    #[serde(flatten)]
    pub file: File,
    /// Where the editor finds a picture.
    pub url: String,
}

/// The message a new one starts from.
#[derive(Deserialize)]
pub struct QuoteOf {
    id: i64,
    intro: String,
    forward: bool,
}

#[cfg(test)]
impl QuoteOf {
    pub fn for_test(id: i64, intro: &str, forward: bool) -> Self {
        let intro = intro.into();
        QuoteOf { id, intro, forward }
    }
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quit {
    /// Only if nothing is waiting.
    Ask,
    Send,
    Keep,
}

/// What still keeps Talaria from closing.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Left {
    pub held: usize,
    /// On their way right now.
    pub going: usize,
    pub failed: usize,
}

fn is_picture(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp"
    )
}

impl Engine {
    // ---- drafts

    /// The draft that was open when Talaria stopped without closing it, and how many messages went
    /// back to the drafts. The count is given out once.
    pub fn restored(&self) -> Result<(Option<i64>, usize)> {
        let open = self
            .db()
            .query_row(
                "SELECT id FROM drafts WHERE open = 1 ORDER BY updated DESC",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok((open, self.restored.swap(0, Relaxed)))
    }

    /// The draft in the composer, where dropped files go.
    pub fn open_draft(&self) -> Option<i64> {
        let db = self.read();
        let id = db.query_row("SELECT id FROM drafts WHERE open = 1", [], |r| r.get(0));
        id.ok()
    }

    pub fn files_of(&self, draft: i64) -> Result<Vec<FileView>> {
        let view = |file: File| FileView {
            url: compose::picture_url(file.id),
            file,
        };
        Ok(store::files(&self.db(), draft)?
            .into_iter()
            .map(view)
            .collect())
    }

    fn writing(&self, id: i64) -> Result<Writing> {
        let draft = store::draft(&self.db(), id)?;
        self.db()
            .execute("UPDATE drafts SET open = 1 WHERE id = ?1", [id])?;
        Ok(Writing {
            draft,
            files: self.files_of(id)?,
        })
    }

    /// Starts a message: puts in the signature and, for replies and forwards, the original.
    pub async fn new_draft(&self, mut d: Draft, of: Option<QuoteOf>) -> Result<Writing> {
        let raw = match &of {
            Some(q) => Some(self.raw(q.id).await?),
            None => None,
        };
        let signature = {
            let db = self.db();
            d.rich = store::setting(&db, "rich")?.as_deref() != Some("0");
            store::add_draft(&db, &mut d, true, None)?;
            store::signatures(&db)?
                .into_iter()
                .find(|s| s.account == d.account && if d.answers { s.for_reply } else { s.for_new })
        };
        let filled = self.fill(&mut d, of.as_ref().zip(raw.as_deref()), signature.as_ref());
        if let Err(f) = filled {
            self.forget(d.id)?;
            return Err(f);
        }
        self.writing(d.id)
    }

    fn fill(
        &self,
        d: &mut Draft,
        of: Option<(&QuoteOf, &[u8])>,
        signature: Option<&store::Signature>,
    ) -> Result<()> {
        let quote = match of {
            None => None,
            Some((q, raw)) => {
                let original = message::origin(raw).ok_or_else(|| {
                    Fail::other("This message is damaged and cannot be answered.")
                })?;
                let mut carried = message::carried(raw);
                carried.retain(|c| q.forward || (d.rich && c.cid.is_some()));
                let html = message::html_of(raw).filter(|_| d.rich);
                let known = self.carry(d.id, carried, html.is_some())?;
                Some(Quote {
                    intro: q.intro.clone(),
                    forward: q.forward,
                    text: original.text,
                    html: html.map(|h| compose::clean(&h, false, move |a| place(&known, a))),
                })
            }
        };
        let signature = signature.map(|s| (s.id, s.html.as_str()));
        compose::begin(d, signature, quote.as_ref());
        store::save_draft(&self.db(), d)
    }

    /// Stores files that come from another message. Returns where the pictures among them are now.
    fn carry(
        &self,
        draft: i64,
        carried: Vec<Carried>,
        pictures: bool,
    ) -> Result<HashMap<String, String>> {
        let mut known = HashMap::new();
        for c in carried {
            let cid = c.cid.filter(|_| pictures && is_picture(&c.mime));
            let id = self
                .attach_bytes(draft, &c.name, &c.mime, cid.is_some(), &c.data)?
                .file
                .id;
            if let Some(cid) = cid {
                known.insert(cid, compose::picture_url(id));
            }
        }
        Ok(known)
    }

    /// Opens a message of the Drafts folder. Negative ids are drafts that are only on this PC.
    pub async fn edit_draft(&self, id: i64) -> Result<Writing> {
        if id < 0 {
            return self.writing(-id);
        }
        let known = self
            .db()
            .query_row("SELECT id FROM drafts WHERE replaces = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(known) = known {
            return self.writing(known);
        }
        let raw = self.raw(id).await?;
        let r = message::reopen(&raw)
            .ok_or_else(|| Fail::other("This draft is damaged and cannot be opened."))?;
        let mut d = {
            let db = self.db();
            let account = store::places(&db, &[id])?
                .pop()
                .filter(|p| p.folder.role == Some(Role::Drafts))
                .ok_or_else(|| Fail::other("This draft is no longer here."))?
                .account;
            let reply_to = db
                .query_row(
                    "SELECT m.id FROM messages m JOIN folders f ON f.id = m.folder_id WHERE f.account_id = ?1 AND m.message_id = ?2",
                    params![account, r.in_reply_to],
                    |r| r.get(0),
                )
                .optional()?;
            let mut d = Draft {
                account,
                to: r.to,
                cc: r.cc,
                bcc: r.bcc,
                subject: r.subject,
                body: r.text,
                rich: r.html.is_some(),
                answers: r.in_reply_to.is_some(),
                reply_to,
                ..Draft::default()
            };
            store::add_draft(&db, &mut d, true, Some(id))?;
            d
        };
        let filled = (|| {
            let known = self.carry(d.id, r.parts, d.rich)?;
            if let Some(h) = r.html {
                d.html = compose::clean(&h, true, move |a| place(&known, a));
            }
            store::save_draft(&self.db(), &d)?;
            // Same as on the server until something is changed.
            self.db()
                .execute("UPDATE drafts SET dirty = 0 WHERE id = ?1", [d.id])?;
            Ok(())
        })();
        if let Err(f) = filled {
            self.forget(d.id)?;
            return Err(f);
        }
        self.writing(d.id)
    }

    pub fn save_draft(&self, d: &Draft) -> Result<()> {
        store::save_draft(&self.db(), d)
    }

    /// The composer closes and the draft stays, here and on the server.
    pub fn close_draft(self: &Arc<Self>, id: i64) -> Result<()> {
        let account = {
            let db = self.db();
            let account = store::draft(&db, id)?.account;
            let same = db.execute(
                "DELETE FROM drafts WHERE id = ?1 AND dirty = 0 AND replaces IS NOT NULL",
                [id],
            )?;
            if same == 0 {
                db.execute("UPDATE drafts SET open = 0 WHERE id = ?1", [id])?;
            }
            account
        };
        self.sweep_files();
        self.changed(account);
        let me = self.clone();
        // Sync tries this again if it fails.
        tokio::spawn(async move { me.file_drafts(account).await });
        Ok(())
    }

    /// Deletes a draft here and its copy on the server.
    pub async fn discard(&self, id: i64) -> Result<()> {
        let account = store::draft(&self.db(), id)?.account;
        let replaces = self.forget(id)?;
        self.changed(account);
        if let Some(copy) = replaces {
            self.erase_copy(copy).await?;
            self.changed(account);
        }
        Ok(())
    }

    /// Returns the message on the server the draft stood for.
    fn forget(&self, id: i64) -> Result<Option<i64>> {
        let replaces = self
            .db()
            .query_row(
                "DELETE FROM drafts WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = drafts.id) RETURNING replaces",
                [id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten();
        self.sweep_files();
        Ok(replaces)
    }

    /// A function of its own, because the lock on the database must be gone before anything waits.
    fn place_of(&self, id: i64) -> Result<Option<store::Place>> {
        Ok(store::places(&self.db(), &[id])?.pop())
    }

    async fn erase_copy(&self, id: i64) -> Result<()> {
        let Some(p) = self.place_of(id)? else {
            return Ok(());
        };
        let live = self.live(p.account);
        let mut slot = live.ops.lock().await;
        let done = self.erase_in(&p, &mut slot).await;
        if done.is_err() {
            *slot = None;
        }
        done
    }

    async fn erase_in(&self, p: &store::Place, slot: &mut Option<Conn>) -> Result<()> {
        if !self.is_pop(p.account)? {
            let conn = self.ready(p.account, slot).await?;
            conn.open(&p.folder.path).await?;
            conn.erase(&p.uids).await?;
        }
        store::remove(&mut self.db(), &p.ids)
    }

    /// Copies finished drafts to the server, where other devices find them. With POP3 they stay here.
    pub(super) async fn file_drafts(&self, account: i64) -> Result<()> {
        if self.is_pop(account)? {
            return Ok(());
        }
        let live = self.live(account);
        let mut slot = live.ops.lock().await;
        let waiting: Vec<(i64, i64, String, Option<i64>)> = {
            let db = self.db();
            let mut q = db.prepare_cached(
                "SELECT id, updated, message_id, replaces FROM drafts d WHERE account_id = ?1 AND open = 0
                   AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = d.id)",
            )?;
            let rows = q.query_map([account], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if waiting.is_empty() {
            return Ok(());
        }
        let done = self.copy_drafts(account, waiting, &mut slot).await;
        if done.is_err() {
            *slot = None;
        }
        self.sweep_files();
        self.changed(account);
        done
    }

    async fn copy_drafts(
        &self,
        account: i64,
        waiting: Vec<(i64, i64, String, Option<i64>)>,
        slot: &mut Option<Conn>,
    ) -> Result<()> {
        let s = store::account(&self.db(), account)?.settings;
        let conn = self.ready(account, slot).await?;
        let folder = self.folder_for(account, conn, Role::Drafts).await?;
        let mut copied = Vec::new();
        for (id, updated, mut message_id, replaces) in waiting {
            // Opened, sent or deleted in the meantime.
            let Ok(d) = store::draft(&self.db(), id) else {
                continue;
            };
            if message_id.is_empty() {
                message_id = new_message_id(&s);
                // Known before the copy exists, so that a lost answer never leads to a second copy.
                self.db().execute(
                    "UPDATE drafts SET message_id = ?2 WHERE id = ?1",
                    params![id, message_id],
                )?;
            }
            let origin = self.origin_of(&d).await;
            // A draft that cannot be put together stays here and must not hold up the others.
            let Ok(raw) = self.parts(id).and_then(|parts| {
                compose::build(&s, &d, parts, origin.as_ref(), &message_id, false)
            }) else {
                continue;
            };
            let conn = self.ready(account, slot).await?;
            conn.save(
                &folder.path,
                &message_id,
                "(\\Seen \\Draft)",
                &compose::with_bcc(&d, &raw),
            )
            .await?;
            // The new copy is safe before the old one goes.
            if let Some(old) = replaces
                && let Some(p) = self.place_of(old)?
            {
                self.erase_in(&p, slot).await?;
            }
            copied.push((id, updated, message_id));
        }
        self.pull(account, &folder, slot).await?;
        for (id, updated, message_id) in copied {
            let orphan = {
                let db = self.db();
                let copy: Option<i64> = db
                    .query_row(
                        "SELECT id FROM messages WHERE folder_id = ?1 AND message_id = ?2",
                        params![folder.id, message_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(copy) = copy else { continue };
                let there = db.execute(
                    "UPDATE drafts SET replaces = ?2, message_id = '', dirty = (updated != ?3) WHERE id = ?1",
                    params![id, copy, updated],
                )?;
                // Unless it was opened, changed or sent while it was being copied.
                db.execute(
                    "DELETE FROM drafts WHERE id = ?1 AND open = 0 AND dirty = 0
                       AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = drafts.id)",
                    [id],
                )?;
                (there == 0).then_some(copy)
            };
            if let Some(copy) = orphan
                && let Some(p) = self.place_of(copy)?
            {
                self.erase_in(&p, slot).await?;
            }
        }
        Ok(())
    }

    // ---- files

    /// Removes the content of files that no draft has any more.
    pub(super) fn sweep_files(&self) {
        let known: Option<HashSet<i64>> = (|| {
            let db = self.db();
            let mut q = db.prepare_cached("SELECT id FROM files").ok()?;
            let ids = q.query_map([], |r| r.get(0)).ok()?;
            ids.collect::<rusqlite::Result<_>>().ok()
        })();
        let (Some(known), Ok(all)) = (known, std::fs::read_dir(&self.files)) else {
            return;
        };
        for entry in all.flatten() {
            let id = entry.file_name().to_str().and_then(|n| n.parse().ok());
            if id.is_some_and(|id: i64| !known.contains(&id)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    fn add_file(
        &self,
        draft: i64,
        name: &str,
        mime: &str,
        inline: bool,
        size: i64,
    ) -> Result<File> {
        if inline && !is_picture(mime) {
            return Err(Fail::other(format!(
                "“{name}” is not a picture that can be shown in the text."
            )));
        }
        let db = self.db();
        let total: i64 = db.query_row(
            "SELECT coalesce(sum(size), 0) FROM files WHERE draft_id = ?1",
            [draft],
            |r| r.get(0),
        )?;
        if total + size > MOST {
            return Err(Fail::other(format!(
                "“{name}” was not attached. All files together may have {} MB at most.",
                MOST / 1_000_000
            )));
        }
        let name = message::file_name(Some(name));
        db.execute(
            "INSERT INTO files (draft_id, name, mime, size, inline) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![draft, name, mime, size, inline],
        )?;
        Ok(File {
            id: db.last_insert_rowid(),
            name,
            mime: mime.into(),
            size,
            inline,
            ready: true,
        })
    }

    /// Copies the content next to the database, so that the message no longer depends on the
    /// original file.
    fn take(&self, draft: i64, mut file: File, mut from: impl Read) -> Result<FileView> {
        (self.emit)(Event::Files { draft });
        let path = self.files.join(file.id.to_string());
        let copied = (|| {
            let mut out = std::fs::File::create(&path)?;
            let mut buf = vec![0; 1 << 20];
            let (mut done, mut told) = (0, std::time::Instant::now());
            loop {
                let n = from.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                done += n as i64;
                if done > MOST {
                    return Err(std::io::Error::other("it is still growing"));
                }
                if told.elapsed().as_millis() > 100 {
                    told = std::time::Instant::now();
                    let part = done as f32 / file.size.max(1) as f32;
                    (self.emit)(Event::Attaching {
                        file: file.id,
                        part: part.min(1.0),
                    });
                }
            }
            out.sync_all()?;
            Ok(done)
        })();
        let kept = copied
            .map_err(|e| Fail::other(format!("“{}” could not be attached: {e}", file.name)))
            .and_then(|size| {
                file.size = size;
                let db = self.db();
                let there = db.execute(
                    "UPDATE files SET ready = 1, size = ?2 WHERE id = ?1",
                    params![file.id, size],
                )?;
                db.execute("UPDATE drafts SET dirty = 1 WHERE id = ?1", [draft])?;
                if there == 0 {
                    return Err(Fail::other(format!("“{}” was removed.", file.name)));
                }
                Ok(())
            });
        if kept.is_err() {
            self.db()
                .execute("DELETE FROM files WHERE id = ?1", [file.id])?;
            let _ = std::fs::remove_file(&path);
        }
        (self.emit)(Event::Files { draft });
        kept.map(|()| FileView {
            url: compose::picture_url(file.id),
            file,
        })
    }

    pub fn attach_path(&self, draft: i64, path: &Path, inline: bool) -> Result<FileView> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let unread = |e: std::io::Error| Fail::other(format!("“{name}” could not be read: {e}"));
        let meta = std::fs::metadata(path).map_err(unread)?;
        if !meta.is_file() {
            return Err(Fail::other(format!(
                "“{name}” is a folder. Put it into a ZIP file to attach it."
            )));
        }
        let from = std::fs::File::open(path).map_err(unread)?;
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let size = i64::try_from(meta.len()).unwrap_or(i64::MAX / 2);
        let file = self.add_file(draft, &name, mime.essence_str(), inline, size)?;
        self.take(draft, file, from)
    }

    pub fn attach_bytes(
        &self,
        draft: i64,
        name: &str,
        mime: &str,
        inline: bool,
        data: &[u8],
    ) -> Result<FileView> {
        let file = self.add_file(draft, name, mime, inline, data.len() as i64)?;
        self.take(draft, file, data)
    }

    pub fn detach(&self, draft: i64, file: i64) -> Result<()> {
        {
            let db = self.db();
            db.execute(
                "DELETE FROM files WHERE id = ?1 AND draft_id = ?2 AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft_id = ?2)",
                [file, draft],
            )?;
            db.execute("UPDATE drafts SET dirty = 1 WHERE id = ?1", [draft])?;
        }
        self.sweep_files();
        (self.emit)(Event::Files { draft });
        Ok(())
    }

    /// A picture for the editor.
    pub fn picture(&self, id: i64) -> Option<(String, Vec<u8>)> {
        let mime: String = self
            .read()
            .query_row(
                "SELECT mime FROM files WHERE id = ?1 AND inline = 1 AND ready = 1",
                [id],
                |r| r.get(0),
            )
            .ok()?;
        let data = std::fs::read(self.files.join(id.to_string())).ok()?;
        is_picture(&mime).then_some((mime, data))
    }

    fn parts(&self, draft: i64) -> Result<Vec<Part>> {
        let mut out = Vec::new();
        for f in store::files(&self.db(), draft)? {
            if !f.ready {
                return Err(Fail::other(format!(
                    "“{}” is still being attached.",
                    f.name
                )));
            }
            let data = std::fs::read(self.files.join(f.id.to_string())).map_err(|e| {
                Fail::other(format!(
                    "The attachment “{}” could not be read: {e}",
                    f.name
                ))
            })?;
            out.push(Part {
                id: f.id,
                name: f.name,
                mime: f.mime,
                inline: f.inline,
                data,
            });
        }
        Ok(out)
    }

    async fn origin_of(&self, d: &Draft) -> Option<Origin> {
        match d.reply_to {
            Some(id) => self.origin(id).await.ok(),
            None => None,
        }
    }

    // ---- the outbox

    /// Puts the message together and holds it back for `delay`. What is wrong with it is said now,
    /// while the composer is still open.
    pub async fn enqueue(&self, draft: i64, delay: Duration) -> Result<(i64, i64)> {
        let d = store::draft(&self.db(), draft)?;
        if compose::recipients(&d)?.is_empty() {
            return Err(Fail::other("Add at least one recipient."));
        }
        let s = store::account(&self.db(), d.account)?.settings;
        let origin = self.origin_of(&d).await;
        let message_id = new_message_id(&s);
        let raw = compose::build(
            &s,
            &d,
            self.parts(draft)?,
            origin.as_ref(),
            &message_id,
            true,
        )?;
        let due = store::millis() + delay.as_millis() as i64;
        let id = {
            let mut db = self.db();
            let tx = db.transaction()?;
            // One entry per draft: a second click cannot send it twice.
            let new = tx.execute(
                "INSERT INTO outbox (draft_id, state, message_id, raw, due) VALUES (?1, 'held', ?2, ?3, ?4) ON CONFLICT (draft_id) DO NOTHING",
                params![draft, message_id, raw, due],
            )?;
            if new == 0 {
                return Err(Fail::other("This message is already being sent."));
            }
            let id = tx.last_insert_rowid();
            tx.execute("UPDATE drafts SET open = 0 WHERE id = ?1", [draft])?;
            tx.commit()?;
            id
        };
        (self.emit)(Event::Outbox);
        self.changed(d.account);
        Ok((id, due))
    }

    /// Sends after the delay set by the user, unless the message is taken back before.
    pub async fn send(self: &Arc<Self>, d: Draft) -> Result<()> {
        self.save_draft(&d)?;
        let secs = self.undo_secs()?;
        let (id, due) = self.enqueue(d.id, Duration::from_secs(secs)).await?;
        let me = self.clone();
        tokio::spawn(async move {
            let left = (due - store::millis()).max(0) as u64;
            sleep(Duration::from_millis(left)).await;
            // Problems are shown from the outbox.
            let _ = me.dispatch(id, true).await;
        });
        Ok(())
    }

    pub fn undo_secs(&self) -> Result<u64> {
        let set = store::setting(&self.db(), "undo_secs")?;
        Ok(set.and_then(|s| s.parse().ok()).unwrap_or(10).min(60))
    }

    /// Sends an entry now: one that is `held`, or one that failed, because the user said so.
    pub async fn dispatch(self: &Arc<Self>, id: i64, held: bool) -> Result<()> {
        if !store::claim(&self.db(), id, held)? {
            return Err(Fail::other("This message is not waiting any more."));
        }
        (self.emit)(Event::Outbox);
        let sent = self.transmit(id).await;
        if let Err(f) = &sent {
            if f.kind == Kind::Uncertain {
                store::set_outbox(&self.db(), id, "uncertain", &f.message)?;
            } else {
                store::outbox_failed(&self.db(), id, &f.message)?;
            }
        }
        (self.emit)(Event::Outbox);
        sent
    }

    /// Stops a message that has not left yet and returns its draft, which is intact.
    pub fn take_back(&self, id: i64) -> Result<i64> {
        let draft: Option<i64> = self
            .db()
            .query_row(
                "DELETE FROM outbox WHERE id = ?1 AND state IN ('held', 'failed', 'uncertain') RETURNING draft_id",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let draft =
            draft.ok_or_else(|| Fail::other("Too late: this message is already on its way."))?;
        (self.emit)(Event::Outbox);
        let account = store::draft(&self.db(), draft)?.account;
        self.changed(account);
        Ok(draft)
    }

    /// The user knows that an uncertain message arrived.
    pub fn arrived(self: &Arc<Self>, id: i64) -> Result<()> {
        let account = {
            let db = self.db();
            db.execute(
                "UPDATE outbox SET state = 'sent' WHERE id = ?1 AND state = 'uncertain'",
                [id],
            )?;
            db.query_row(
                "SELECT d.account_id FROM drafts d JOIN outbox o ON o.draft_id = d.id WHERE o.id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
        };
        (self.emit)(Event::Outbox);
        if let Some(account) = account {
            let me = self.clone();
            tokio::spawn(async move { me.file_sent(account).await });
        }
        Ok(())
    }

    async fn transmit(self: &Arc<Self>, id: i64) -> Result<()> {
        let (draft, raw) = {
            let db = self.db();
            let (draft, raw): (i64, Vec<u8>) = db.query_row(
                "SELECT draft_id, raw FROM outbox WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            (store::draft(&db, draft)?, raw)
        };
        let (s, _, mut login) = self.login(draft.account, false).await?;
        let from = smtp::address(&s.email)?;
        let to = compose::recipients(&draft)?;
        let (mut conn, written) = match smtp::connect_counted(&s.outgoing, &login).await {
            Err(f) if f.kind == Kind::Auth && login.is_token() => {
                login = self.login(draft.account, true).await?.2;
                smtp::connect_counted(&s.outgoing, &login).await?
            }
            r => r?,
        };
        {
            let deliver = smtp::deliver(&mut conn, &s.outgoing.host, &from, &to, &raw, || {
                store::set_outbox(&self.db(), id, "data", "")
            });
            tokio::pin!(deliver);
            loop {
                tokio::select! {
                    sent = &mut deliver => break sent?,
                    () = sleep(Duration::from_millis(200)) => {
                        let part = written.load(Relaxed) as f32 / raw.len().max(1) as f32;
                        (self.emit)(Event::Progress { id, part: part.min(1.0) });
                    }
                }
            }
        }
        store::set_outbox(&self.db(), id, "sent", "")?;
        (self.emit)(Event::Sent {
            account: draft.account,
        });
        let me = self.clone();
        tokio::spawn(async move {
            let _ = conn.quit().await;
            // Sync tries this again if it fails.
            let _ = me.file_sent(draft.account).await;
            if let Some(id) = draft.reply_to {
                let _ = me.mark_answered(id).await;
            }
        });
        Ok(())
    }

    async fn mark_answered(&self, id: i64) -> Result<()> {
        let Some(p) = self.place_of(id)? else {
            return Ok(());
        };
        if !self.is_pop(p.account)? {
            let live = self.live(p.account);
            let mut slot = live.ops.lock().await;
            let conn = self.ready(p.account, &mut slot).await?;
            conn.open(&p.folder.path).await?;
            conn.store(&p.uids, "\\Answered", true).await?;
        }
        store::set_flag(&mut self.db(), &p.ids, "answered", true)?;
        self.changed(p.account);
        Ok(())
    }

    /// Puts accepted messages into the Sent folder. Only then is the draft let go.
    pub(super) async fn file_sent(&self, account: i64) -> Result<()> {
        let live = self.live(account);
        let mut slot = live.ops.lock().await;
        let waiting: Vec<(i64, String, Vec<u8>, Option<i64>)> = {
            let db = self.db();
            let mut q = db.prepare_cached(
                "SELECT d.id, o.message_id, o.raw, d.replaces FROM outbox o JOIN drafts d ON d.id = o.draft_id WHERE d.account_id = ?1 AND o.state = 'sent'",
            )?;
            let rows = q.query_map([account], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if waiting.is_empty() {
            return Ok(());
        }
        let done = self.file_copies(account, waiting, &mut slot).await;
        if done.is_err() {
            *slot = None;
        }
        self.sweep_files();
        self.changed(account);
        done
    }

    async fn file_copies(
        &self,
        account: i64,
        waiting: Vec<(i64, String, Vec<u8>, Option<i64>)>,
        slot: &mut Option<Conn>,
    ) -> Result<()> {
        if self.is_pop(account)? {
            for (id, _, raw, _) in waiting {
                let d = store::draft(&self.db(), id)?;
                let seen = imap::Flags {
                    seen: true,
                    ..imap::Flags::default()
                };
                let copy = imap::Fetched::new(0, seen, store::now(), compose::with_bcc(&d, &raw));
                store::keep_sent(&mut self.db(), account, id, copy)?;
            }
            return Ok(());
        }
        let saved_by_server =
            files_sent_mail(&store::account(&self.db(), account)?.settings.outgoing);
        let conn = self.ready(account, slot).await?;
        let folder = self.folder_for(account, conn, Role::Sent).await?;
        for (id, message_id, raw, replaces) in waiting {
            if !saved_by_server {
                let d = store::draft(&self.db(), id)?;
                let conn = self.ready(account, slot).await?;
                conn.save(
                    &folder.path,
                    &message_id,
                    "(\\Seen)",
                    &compose::with_bcc(&d, &raw),
                )
                .await?;
            }
            if let Some(old) = replaces
                && let Some(p) = self.place_of(old)?
            {
                self.erase_in(&p, slot).await?;
            }
            self.db()
                .execute("DELETE FROM drafts WHERE id = ?1", [id])?;
        }
        self.pull(account, &folder, slot).await
    }

    // ---- quitting

    fn left(&self) -> Result<Left> {
        let mut left = Left::default();
        for w in store::outbox(&self.db())? {
            match w.state.as_str() {
                "held" => left.held += 1,
                "failed" | "uncertain" => left.failed += 1,
                _ => left.going += 1,
            }
        }
        Ok(left)
    }

    /// Settles what is waiting. Talaria may close when nothing is held or on its way any more.
    pub async fn quit(self: &Arc<Self>, how: Quit) -> Result<Left> {
        match how {
            Quit::Ask => return self.left(),
            Quit::Keep => {
                store::release_held(&self.db())?;
            }
            Quit::Send => {
                for w in store::outbox(&self.db())? {
                    if w.state == "held" {
                        let me = self.clone();
                        tokio::spawn(async move { me.dispatch(w.id, true).await });
                    }
                }
            }
        }
        (self.emit)(Event::Outbox);
        loop {
            let left = self.left()?;
            if left.held + left.going == 0 {
                return Ok(left);
            }
            sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Where a picture of the original is now.
fn place(known: &HashMap<String, String>, address: &str) -> Option<String> {
    match address.strip_prefix("cid:") {
        Some(cid) => known.get(cid).cloned(),
        None => compose::plain_picture(address),
    }
}

fn new_message_id(s: &Settings) -> String {
    let domain = s.email.rsplit('@').next().unwrap_or("localhost");
    format!("{}@{domain}", random())
}
