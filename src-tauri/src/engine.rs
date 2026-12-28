//! Connects the servers to the local cache. Everything that touches the network runs here.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};

use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address as Header;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Fail, Kind, Result};
use crate::imap::{self, Conn};
use crate::message::{self, Origin, View};
use crate::store::{self, Draft, Role, Server, Settings, StoredFolder};
use crate::{creds, smtp};

/// Larger messages are listed by their headers and downloaded when opened.
const WHOLE: u32 = 2_000_000;
const BATCH_COUNT: usize = 50;
const BATCH_BYTES: u32 = 8_000_000;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    /// Folders, counts or messages of this account changed.
    Changed {
        account: i64,
    },
    Status {
        account: i64,
        status: Status,
    },
    Outbox,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub syncing: bool,
    pub fail: Option<Fail>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Read,
    Unread,
    Star,
    Unstar,
    Archive,
    Trash,
    Inbox,
    Erase,
}

/// Result of the connection test, one entry per server.
#[derive(Debug, Serialize)]
pub struct Refused {
    pub incoming: Option<Fail>,
    pub outgoing: Option<Fail>,
}

#[derive(Default)]
struct Live {
    syncing: tokio::sync::Mutex<()>,
    again: AtomicBool,
    status: Mutex<Status>,
    /// The connection for what the user does. Sync has its own, so a click never waits for a long
    /// download. Sync also takes this lock while it reads flags: otherwise an old listing could undo
    /// a change made a moment later.
    ops: Arc<tokio::sync::Mutex<Option<Conn>>>,
}

pub struct Engine {
    db: Mutex<Connection>,
    live: Mutex<HashMap<i64, Arc<Live>>>,
    emit: Box<dyn Fn(Event) + Send + Sync>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Unique, not secret.
fn random() -> String {
    let part = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", part(), part())
}

/// These services file sent mail themselves; saving a second copy would show it twice.
fn files_sent_mail(outgoing: &Server) -> bool {
    let host = outgoing.host.to_lowercase();
    [
        "gmail.com",
        "googlemail.com",
        "office365.com",
        "outlook.com",
    ]
    .iter()
    .any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

impl Engine {
    pub fn new(db: Connection, emit: impl Fn(Event) + Send + Sync + 'static) -> Result<Arc<Self>> {
        store::recover_outbox(&db)?;
        Ok(Arc::new(Engine {
            db: Mutex::new(db),
            live: Mutex::default(),
            emit: Box::new(emit),
        }))
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        lock(&self.db)
    }

    fn live(&self, account: i64) -> Arc<Live> {
        lock(&self.live).entry(account).or_default().clone()
    }

    pub fn status(&self, account: i64) -> Status {
        lock(&self.live(account).status).clone()
    }

    fn set_status(&self, account: i64, status: Status) {
        *lock(&self.live(account).status) = status.clone();
        (self.emit)(Event::Status { account, status });
    }

    fn changed(&self, account: i64) {
        (self.emit)(Event::Changed { account });
    }

    fn login(&self, account: i64) -> Result<(Settings, Zeroizing<String>)> {
        let a = store::account(&self.db(), account)?;
        let password = creds::get(&a.secret)?.ok_or_else(|| {
            Fail::new(
                Kind::Auth,
                "The password for this account is not on this PC. Enter it again.",
            )
        })?;
        Ok((a.settings, password))
    }

    // ---- accounts

    /// Signs in to both servers. Nothing is saved unless both accept.
    pub async fn check(s: &Settings, password: &str) -> std::result::Result<(), Refused> {
        let incoming = async {
            imap::connect(&s.incoming, password).await?.logout().await;
            Ok::<_, Fail>(())
        };
        let outgoing = async {
            let mut conn = smtp::connect(&s.outgoing, password).await?;
            let _ = conn.quit().await;
            Ok::<_, Fail>(())
        };
        match tokio::join!(incoming, outgoing) {
            (Ok(()), Ok(())) => Ok(()),
            (a, b) => Err(Refused {
                incoming: a.err(),
                outgoing: b.err(),
            }),
        }
    }

    pub async fn add_account(
        self: &Arc<Self>,
        s: Settings,
        password: &str,
    ) -> std::result::Result<i64, Refused> {
        Self::check(&s, password).await?;
        let refused = |f: Fail| Refused {
            incoming: Some(f),
            outgoing: None,
        };
        let secret = format!("account/{}", random());
        creds::set(&secret, password).map_err(|e| refused(e.into()))?;
        let id = store::add_account(&self.db(), &s, &secret).map_err(|e| {
            let _ = creds::delete(&secret);
            refused(e)
        })?;
        Ok(id)
    }

    pub async fn change_password(
        &self,
        account: i64,
        password: &str,
    ) -> std::result::Result<(), Refused> {
        let refused = |f: Fail| Refused {
            incoming: Some(f),
            outgoing: None,
        };
        let a = store::account(&self.db(), account).map_err(refused)?;
        Self::check(&a.settings, password).await?;
        creds::set(&a.secret, password).map_err(|e| refused(e.into()))?;
        *self.live(account).ops.lock().await = None;
        Ok(())
    }

    pub fn remove_account(&self, account: i64) -> Result<()> {
        let a = store::account(&self.db(), account)?;
        creds::delete(&a.secret)?;
        self.db()
            .execute("DELETE FROM accounts WHERE id = ?1", [account])?;
        lock(&self.live).remove(&account);
        self.changed(account);
        Ok(())
    }

    // ---- sync

    /// Runs one sync at a time per account. A request during a sync causes one more afterwards.
    pub async fn refresh(&self, account: i64) {
        let live = self.live(account);
        live.again.store(true, SeqCst);
        while live.again.load(SeqCst) {
            let Ok(_running) = live.syncing.try_lock() else {
                return;
            };
            while live.again.swap(false, SeqCst) {
                self.set_status(
                    account,
                    Status {
                        syncing: true,
                        fail: None,
                    },
                );
                let fail = self.sync(account, &live).await.err();
                self.set_status(
                    account,
                    Status {
                        syncing: false,
                        fail,
                    },
                );
            }
        }
    }

    async fn sync(&self, account: i64, live: &Live) -> Result<()> {
        let (s, password) = self.login(account)?;
        let mut conn = imap::connect(&s.incoming, &password).await?;
        let found = conn.folders().await?;
        let folders = store::save_folders(&mut self.db(), account, &found)?;
        self.changed(account);
        for f in &folders {
            let missing = {
                let _quiet = live.ops.lock().await;
                self.compare(account, &mut conn, f).await?
            };
            self.download(account, &mut conn, f, &missing).await?;
        }
        conn.logout().await;
        self.file_sent(account).await
    }

    async fn compare(
        &self,
        account: i64,
        conn: &mut Conn,
        f: &StoredFolder,
    ) -> Result<Vec<(u32, u32)>> {
        let (validity, listed) = conn.listing(&f.path).await?;
        let (missing, changed) = store::apply_listing(&mut self.db(), f.id, validity, &listed)?;
        if changed {
            self.changed(account);
        }
        Ok(missing)
    }

    /// The folder must be the one `compare` just opened.
    async fn download(
        &self,
        account: i64,
        conn: &mut Conn,
        f: &StoredFolder,
        missing: &[(u32, u32)],
    ) -> Result<()> {
        let mut rest = missing;
        while !rest.is_empty() {
            let mut bytes = 0;
            let fits = |&&(_, size): &&(u32, u32)| {
                bytes += size.min(WHOLE);
                bytes <= BATCH_BYTES
            };
            let n = rest
                .iter()
                .take(BATCH_COUNT)
                .take_while(fits)
                .count()
                .max(1);
            let (batch, tail) = rest.split_at(n);
            rest = tail;
            let (large, small): (Vec<_>, Vec<_>) =
                batch.iter().partition(|(_, size)| *size > WHOLE);
            let uids = |v: &[(u32, u32)]| v.iter().map(|(uid, _)| *uid).collect::<Vec<_>>();
            let mail = conn.fetch(&uids(&small), false).await?;
            store::add_messages(&mut self.db(), f.id, &mail, None)?;
            if !large.is_empty() {
                let mail = conn.fetch(&uids(&large), true).await?;
                let sizes = large.iter().copied().collect();
                store::add_messages(&mut self.db(), f.id, &mail, Some(&sizes))?;
            }
            self.changed(account);
        }
        Ok(())
    }

    /// Reuses the open connection if it still answers.
    async fn ready<'a>(&self, account: i64, slot: &'a mut Option<Conn>) -> Result<&'a mut Conn> {
        if let Some(mut conn) = slot.take()
            && conn.alive().await
        {
            *slot = Some(conn);
        }
        if slot.is_none() {
            let (s, password) = self.login(account)?;
            *slot = Some(imap::connect(&s.incoming, &password).await?);
        }
        Ok(slot.as_mut().expect("just filled"))
    }

    /// Finds the folder with this role, creating it on the server when there is none.
    async fn folder_for(&self, account: i64, conn: &mut Conn, role: Role) -> Result<StoredFolder> {
        let find = |all: &[StoredFolder]| all.iter().find(|f| f.role == Some(role)).cloned();
        let known = store::folders(&self.db(), account)?;
        if let Some(f) = find(&known) {
            return Ok(f);
        }
        let name = match role {
            Role::Sent => "Sent",
            Role::Archive => "Archive",
            Role::Trash => "Trash",
            Role::Drafts => "Drafts",
            Role::Junk => "Junk",
            Role::Inbox => "INBOX",
        };
        // Some servers keep every folder below the inbox.
        let prefix = known
            .iter()
            .find_map(|f| {
                ["INBOX.", "INBOX/"]
                    .into_iter()
                    .find(|p| f.path.starts_with(p))
            })
            .unwrap_or_default();
        conn.create(&format!("{prefix}{name}")).await?;
        let found = conn.folders().await?;
        find(&store::save_folders(&mut self.db(), account, &found)?)
            .ok_or_else(|| Fail::other(format!("The server did not create the folder {name}.")))
    }

    // ---- what the user does with messages

    pub async fn act(self: &Arc<Self>, ids: &[i64], action: Action) -> Result<()> {
        let places = store::places(&self.db(), ids)?;
        for p in places {
            let mut slot = self.live(p.account).ops.clone().lock_owned().await;
            let done = self.act_in(&p, action, &mut slot).await;
            if done.is_err() {
                *slot = None;
            }
            let target = done?;
            self.changed(p.account);
            if let Some(f) = target {
                // Fetches the moved messages under their new uids. Failing here loses nothing.
                let me = self.clone();
                tokio::spawn(async move {
                    if me.pull(p.account, &f, &mut slot).await.is_err() {
                        *slot = None;
                    }
                });
            }
        }
        Ok(())
    }

    async fn pull(&self, account: i64, f: &StoredFolder, slot: &mut Option<Conn>) -> Result<()> {
        let conn = self.ready(account, slot).await?;
        let missing = self.compare(account, conn, f).await?;
        self.download(account, conn, f, &missing).await
    }

    async fn act_in(
        &self,
        p: &store::Place,
        action: Action,
        slot: &mut Option<Conn>,
    ) -> Result<Option<StoredFolder>> {
        let conn = self.ready(p.account, slot).await?;
        let flag = match action {
            Action::Read => Some(("\\Seen", "seen", true)),
            Action::Unread => Some(("\\Seen", "seen", false)),
            Action::Star => Some(("\\Flagged", "flagged", true)),
            Action::Unstar => Some(("\\Flagged", "flagged", false)),
            _ => None,
        };
        if let Some((name, column, on)) = flag {
            conn.open(&p.folder.path).await?;
            conn.store(&p.uids, name, on).await?;
            store::set_flag(&mut self.db(), &p.ids, column, on)?;
            return Ok(None);
        }
        let role = match action {
            Action::Archive => Role::Archive,
            Action::Trash => Role::Trash,
            Action::Inbox => Role::Inbox,
            _ => {
                conn.open(&p.folder.path).await?;
                conn.erase(&p.uids).await?;
                store::remove(&mut self.db(), &p.ids)?;
                return Ok(None);
            }
        };
        if p.folder.role == Some(role) {
            return Ok(None);
        }
        let target = self.folder_for(p.account, conn, role).await?;
        conn.open(&p.folder.path).await?;
        conn.move_to(&p.uids, &target.path).await?;
        store::remove(&mut self.db(), &p.ids)?;
        Ok(Some(target))
    }

    /// The raw message, downloaded first if only its headers are here.
    pub async fn raw(&self, id: i64) -> Result<Vec<u8>> {
        if let Some(raw) = store::source(&self.db(), id)? {
            return Ok(raw);
        }
        let gone = || Fail::other("This message is no longer in the folder.");
        let p = store::places(&self.db(), &[id])?.pop().ok_or_else(gone)?;
        let live = self.live(p.account);
        let mut slot = live.ops.lock().await;
        let got = async {
            let conn = self.ready(p.account, &mut slot).await?;
            conn.open(&p.folder.path).await?;
            conn.fetch(&p.uids, false).await
        }
        .await;
        if got.is_err() {
            *slot = None;
        }
        let raw = got?.pop().ok_or_else(gone)?.raw;
        store::add_source(&mut self.db(), id, &raw)?;
        self.changed(p.account);
        Ok(raw)
    }

    pub async fn view(&self, id: i64) -> Result<(View, bool)> {
        let view = message::view(&self.raw(id).await?)
            .ok_or_else(|| Fail::other("This message is damaged and cannot be shown."))?;
        let allowed = store::images_allowed(&self.db(), &view.from.addr)?;
        Ok((view, allowed))
    }

    pub async fn origin(&self, id: i64) -> Result<Origin> {
        message::origin(&self.raw(id).await?)
            .ok_or_else(|| Fail::other("This message is damaged and cannot be answered."))
    }

    // ---- sending

    /// Returns once the server has accepted the message. On any error other than Uncertain the
    /// message was not sent and the caller still has the draft.
    pub async fn send(self: &Arc<Self>, draft: Draft) -> Result<()> {
        let a = store::account(&self.db(), draft.account)?;
        let origin = match draft.reply_to {
            Some(id) => self.origin(id).await.ok(),
            None => None,
        };
        let domain = a.settings.email.rsplit('@').next().unwrap_or("localhost");
        let message_id = format!("{}@{domain}", random());
        let raw = build(&a.settings, &draft, origin.as_ref(), &message_id)?;
        let id = {
            let db = self.db();
            db.execute(
                "INSERT INTO outbox (account_id, state, message_id, draft, raw, created) VALUES (?1, 'sending', ?2, ?3, ?4, ?5)",
                params![draft.account, message_id, serde_json::to_string(&draft).map_err(|e| Fail::other(e.to_string()))?, raw, store::now()],
            )?;
            db.last_insert_rowid()
        };
        let sent = self.transmit(id, &draft, &raw).await;
        if let Err(f) = &sent
            && f.kind != Kind::Uncertain
        {
            self.db()
                .execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        }
        sent
    }

    /// Sends an entry of the outbox again, because the user said so.
    pub async fn resend(self: &Arc<Self>, id: i64) -> Result<()> {
        let (draft, raw) = {
            let db = self.db();
            let taken = db.execute(
                "UPDATE outbox SET state = 'sending', error = '' WHERE id = ?1 AND state IN ('failed', 'uncertain')",
                [id],
            )?;
            if taken == 0 {
                return Err(Fail::other("This message is already being sent."));
            }
            db.query_row("SELECT draft, raw FROM outbox WHERE id = ?1", [id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })?
        };
        let draft: Draft = serde_json::from_str(&draft).map_err(|e| Fail::other(e.to_string()))?;
        let sent = self.transmit(id, &draft, &raw).await;
        if let Err(f) = &sent
            && f.kind != Kind::Uncertain
        {
            store::set_outbox(&self.db(), id, "failed", &f.message)?;
        }
        (self.emit)(Event::Outbox);
        sent
    }

    /// Removes an entry and returns its draft.
    pub fn take_back(&self, id: i64) -> Result<Draft> {
        let db = self.db();
        let draft: String = db
            .query_row(
                "DELETE FROM outbox WHERE id = ?1 AND state IN ('failed', 'uncertain') RETURNING draft",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| Fail::other("This message is already being sent."))?;
        drop(db);
        (self.emit)(Event::Outbox);
        serde_json::from_str(&draft).map_err(|e| Fail::other(e.to_string()))
    }

    async fn transmit(self: &Arc<Self>, id: i64, draft: &Draft, raw: &[u8]) -> Result<()> {
        let (s, password) = self.login(draft.account)?;
        let from = smtp::address(&s.email)?;
        let mut to = Vec::new();
        for line in [&draft.to, &draft.cc, &draft.bcc] {
            for (_, address) in smtp::addresses(line)? {
                if !to.contains(&address) {
                    to.push(address);
                }
            }
        }
        if to.is_empty() {
            return Err(Fail::other("Add at least one recipient."));
        }
        let mut conn = smtp::connect(&s.outgoing, &password).await?;
        let sent = smtp::deliver(&mut conn, &s.outgoing.host, &from, &to, raw, || {
            store::set_outbox(&self.db(), id, "data", "")
        })
        .await;
        match sent {
            Ok(()) => {
                store::set_outbox(&self.db(), id, "sent", "")?;
                let (me, draft) = (self.clone(), draft.clone());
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
            Err(f) => {
                if f.kind == Kind::Uncertain {
                    store::set_outbox(&self.db(), id, "uncertain", &f.message)?;
                    (self.emit)(Event::Outbox);
                }
                Err(f)
            }
        }
    }

    async fn mark_answered(&self, id: i64) -> Result<()> {
        let Some(p) = store::places(&self.db(), &[id])?.pop() else {
            return Ok(());
        };
        let live = self.live(p.account);
        let mut slot = live.ops.lock().await;
        let conn = self.ready(p.account, &mut slot).await?;
        conn.open(&p.folder.path).await?;
        conn.store(&p.uids, "\\Answered", true).await?;
        store::set_flag(&mut self.db(), &p.ids, "answered", true)?;
        self.changed(p.account);
        Ok(())
    }

    /// Puts accepted messages into the Sent folder and clears them from the outbox.
    async fn file_sent(&self, account: i64) -> Result<()> {
        let live = self.live(account);
        let mut slot = live.ops.lock().await;
        let waiting: Vec<(i64, String, String, Vec<u8>)> = {
            let db = self.db();
            let mut q = db.prepare_cached("SELECT id, message_id, draft, raw FROM outbox WHERE account_id = ?1 AND state = 'sent'")?;
            let rows = q.query_map([account], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if waiting.is_empty() {
            return Ok(());
        }
        let saved_by_server =
            files_sent_mail(&store::account(&self.db(), account)?.settings.outgoing);
        let done = async {
            let conn = self.ready(account, &mut slot).await?;
            let f = self.folder_for(account, conn, Role::Sent).await?;
            for (id, message_id, draft, raw) in waiting {
                if !saved_by_server {
                    let draft: Draft = serde_json::from_str(&draft).unwrap_or_default();
                    conn.save_sent(&f.path, &message_id, &with_bcc(&draft, &raw))
                        .await?;
                }
                self.db()
                    .execute("DELETE FROM outbox WHERE id = ?1", [id])?;
            }
            self.pull(account, &f, &mut slot).await
        }
        .await;
        if done.is_err() {
            *slot = None;
        }
        done
    }
}

fn build(s: &Settings, d: &Draft, origin: Option<&Origin>, message_id: &str) -> Result<Vec<u8>> {
    let list = |line: &str| -> Result<Header<'static>> {
        let all = smtp::addresses(line)?.into_iter().map(|(name, addr)| {
            Header::new_address((!name.is_empty()).then_some(name), addr.to_string())
        });
        Ok(Header::new_list(all.collect()))
    };
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = one_line(&s.from_name);
    let mut m = MessageBuilder::new()
        // Set here because the default would contain this PC's name.
        .message_id(message_id.to_owned())
        .date(store::now())
        .from(Header::new_address(
            (!name.is_empty()).then_some(name),
            s.email.clone(),
        ))
        .subject(one_line(&d.subject))
        .text_body(d.body.replace("\r\n", "\n").replace('\n', "\r\n"));
    if !d.to.trim().is_empty() {
        m = m.to(list(&d.to)?);
    }
    if !d.cc.trim().is_empty() {
        m = m.cc(list(&d.cc)?);
    }
    smtp::addresses(&d.bcc)?;
    if let Some(o) = origin
        && let Some(id) = &o.message_id
    {
        // Long threads keep their first message and the most recent ones.
        let mut refs: Vec<String> = o.references.iter().filter(|r| *r != id).cloned().collect();
        if refs.len() > 20 {
            refs.drain(1..refs.len() - 19);
        }
        refs.push(id.clone());
        m = m.in_reply_to(id.clone()).references(refs);
    }
    m.write_to_vec()
        .map_err(|e| Fail::other(format!("The message could not be put together: {e}")))
}

/// Recipients in BCC are left out of what is sent, and noted only in the user's own copy.
fn with_bcc(d: &Draft, raw: &[u8]) -> Vec<u8> {
    let bcc: Vec<String> = smtp::addresses(&d.bcc)
        .unwrap_or_default()
        .into_iter()
        .map(|(_, a)| a.to_string())
        .collect();
    let mut out = Vec::new();
    if !bcc.is_empty() {
        out.extend_from_slice(format!("Bcc: {}\r\n", bcc.join(",\r\n ")).as_bytes());
    }
    out.extend_from_slice(raw);
    out
}

#[cfg(all(test, windows))]
#[path = "engine_tests.rs"]
mod tests;
