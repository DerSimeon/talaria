//! One logged-in IMAP connection and the few commands Talaria uses.

use std::time::Duration;

use async_imap::extensions::idle::IdleResponse;
use async_imap::types::{Flag, Name, NameAttribute, UnsolicitedResponse};
use async_imap::{Client, Session, error::Error};
use futures_util::StreamExt;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;

use crate::error::{Fail, Kind, Result};
use crate::message::{Summary, summarize};
use crate::store::{Role, Server, Tls};
use crate::tls;

const WAIT: Duration = Duration::from_secs(60);

pub struct Conn {
    session: Session<TlsStream<TcpStream>>,
    host: String,
    can_move: bool,
    can_expunge_uid: bool,
    pub can_idle: bool,
    /// Messages in the folder when it was last opened.
    exists: u32,
}

/// A folder as it was when the cache last held all of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub validity: u32,
    pub uid_next: u32,
    /// Goes up with every change, on servers with CONDSTORE.
    pub mod_seq: Option<u64>,
    /// Marked as deleted, so not in the cache.
    pub hidden: u32,
}

#[derive(Debug)]
pub enum Listing {
    Same,
    /// Only what is new or changed. Nothing else is gone.
    Changes(Vec<Listed>),
    All(Vec<Listed>),
}

pub struct Folder {
    pub path: String,
    pub name: String,
    pub role: Option<Role>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub deleted: bool,
}

#[derive(Debug)]
pub struct Listed {
    pub uid: u32,
    pub size: u32,
    pub flags: Flags,
}

pub struct Fetched {
    pub uid: u32,
    pub flags: Flags,
    pub received: i64,
    pub raw: Vec<u8>,
    pub summary: Summary,
}

impl Fetched {
    /// Parses here, so that it never happens while the database is locked.
    pub fn new(uid: u32, flags: Flags, received: i64, raw: Vec<u8>) -> Self {
        Fetched {
            uid,
            flags,
            received,
            summary: summarize(&raw),
            raw,
        }
    }
}

fn flags(f: &async_imap::types::Fetch) -> Flags {
    let mut out = Flags::default();
    for flag in f.flags() {
        match flag {
            Flag::Seen => out.seen = true,
            Flag::Flagged => out.flagged = true,
            Flag::Answered => out.answered = true,
            Flag::Deleted => out.deleted = true,
            _ => {}
        }
    }
    out
}

/// async-imap wraps the server's sentence as `code: .., info: Some("..")`.
fn words(text: &str) -> &str {
    text.split_once("info: ").map_or(text, |(_, info)| {
        info.strip_prefix("Some(\"")
            .map_or("", |i| i.trim_end_matches("\")"))
    })
}

fn fail(host: &str, e: Error) -> Fail {
    match e {
        Error::Io(e) => Fail::network(host, &e),
        Error::ConnectionLost => Fail::new(Kind::Offline, format!("{host} closed the connection.")),
        Error::No(text) | Error::Bad(text) => {
            Fail::other(format!("{host} refused a request: {}", words(&text)))
        }
        // Parse errors can quote mail, so their text stays out.
        _ => Fail::other(format!(
            "{host} sent an answer Talaria does not understand."
        )),
    }
}

async fn within<T>(host: &str, f: impl Future<Output = async_imap::error::Result<T>>) -> Result<T> {
    timeout(WAIT, f)
        .await
        .map_err(|_| Fail::timeout(host))?
        .map_err(|e| fail(host, e))
}

async fn greeting<T>(host: &str, client: &mut Client<T>) -> Result<()>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    match timeout(tls::CONNECT, client.read_response()).await {
        Err(_) => Err(Fail::timeout(host)),
        Ok(Ok(Some(_))) => Ok(()),
        Ok(Ok(None)) => Err(fail(host, Error::ConnectionLost)),
        Ok(Err(e)) => Err(Fail::network(host, &e)),
    }
}

pub async fn connect(server: &Server, password: &str) -> Result<Conn> {
    let host = server.host.as_str();
    let tcp = tls::tcp(host, server.port).await?;
    let client = match server.tls {
        Tls::Implicit => {
            let mut client = Client::new(tls::wrap(host, tcp).await?);
            greeting(host, &mut client).await?;
            client
        }
        Tls::Starttls => {
            let mut plain = Client::new(tcp);
            greeting(host, &mut plain).await?;
            within(host, plain.run_command_and_check_ok("STARTTLS", None))
                .await
                .map_err(|e| match e.kind {
                    Kind::Other => Fail::new(
                        Kind::Tls,
                        format!("{host} does not offer encryption on this port, so Talaria did not sign in."),
                    ),
                    _ => e,
                })?;
            // Anything the server sent early is dropped with the old client, never trusted.
            Client::new(tls::wrap(host, plain.into_inner()).await?)
        }
    };
    let mut session = match timeout(WAIT, client.login(&server.user, password)).await {
        Err(_) => return Err(Fail::timeout(host)),
        Ok(Ok(session)) => session,
        Ok(Err((Error::No(text) | Error::Bad(text), _))) => {
            return Err(refused(host, words(&text), password));
        }
        Ok(Err((e, _))) => return Err(fail(host, e)),
    };
    let caps = within(host, session.capabilities()).await?;
    Ok(Conn {
        can_move: caps.has_str("MOVE"),
        can_expunge_uid: caps.has_str("UIDPLUS"),
        can_idle: caps.has_str("IDLE"),
        exists: 0,
        session,
        host: host.to_owned(),
    })
}

/// Servers often explain what to do ("application-specific password required"), so their words are
/// kept, unless they echo the password.
pub fn refused(host: &str, text: &str, password: &str) -> Fail {
    let said = if text.trim().is_empty() || (!password.is_empty() && text.contains(password)) {
        String::new()
    } else {
        format!(" It said: {}", text.trim())
    };
    Fail::new(
        Kind::Auth,
        format!("{host} refused the user name or password.{said}"),
    )
}

/// A set such as 1:3,7 keeps the command short for large selections.
fn uid_set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for uid in sorted {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == uid => *end = uid,
            _ => runs.push((uid, uid)),
        }
    }
    let part = |(a, b): (u32, u32)| {
        if a == b {
            a.to_string()
        } else {
            format!("{a}:{b}")
        }
    };
    runs.into_iter().map(part).collect::<Vec<_>>().join(",")
}

impl Conn {
    pub async fn alive(&mut self) -> bool {
        timeout(Duration::from_secs(8), self.session.noop())
            .await
            .is_ok_and(|r| r.is_ok())
    }

    pub async fn logout(mut self) {
        let _ = timeout(Duration::from_secs(5), self.session.logout()).await;
    }

    pub async fn folders(&mut self) -> Result<Vec<Folder>> {
        let host = self.host.clone();
        let names: Vec<Name> = within(&host, async {
            let stream = self.session.list(Some(""), Some("*")).await?;
            stream.collect::<Vec<_>>().await.into_iter().collect()
        })
        .await?;
        let mut out: Vec<Folder> = Vec::new();
        for n in &names {
            if n.attributes().contains(&NameAttribute::NoSelect) {
                continue;
            }
            let shown = decode_utf7(n.name());
            let last = match n.delimiter() {
                Some(d) if !d.is_empty() => shown.rsplit(d).next().unwrap_or(&shown).to_owned(),
                _ => shown.clone(),
            };
            // The first folder claiming a role gets it; marks from the server beat names, see below.
            out.push(Folder {
                path: n.name().to_owned(),
                role: marked_role(n.attributes()),
                name: if n.name().eq_ignore_ascii_case("INBOX") {
                    "Inbox".into()
                } else {
                    last
                },
            });
        }
        assign_roles(&mut out);
        Ok(out)
    }

    /// Opens a folder read-only and reports how it differs from `known`, of which the cache holds
    /// `count` messages. `quick` skips flag changes made elsewhere if finding them would mean
    /// reading the whole folder.
    pub async fn listing(
        &mut self,
        path: &str,
        known: Option<(Mark, u32)>,
        quick: bool,
    ) -> Result<(Mark, Listing)> {
        let host = self.host.clone();
        let mailbox = within(&host, self.session.examine(path)).await?;
        self.exists = mailbox.exists;
        let mut now = Mark {
            validity: mailbox.uid_validity.unwrap_or(0),
            uid_next: mailbox.uid_next.unwrap_or(0),
            mod_seq: mailbox.highest_modseq.filter(|n| *n > 0),
            hidden: 0,
        };
        if mailbox.exists == 0 {
            return Ok((now, Listing::All(Vec::new())));
        }
        if let Some((old, count)) = known
            && old.validity == now.validity
            && old.uid_next > 0
            && now.uid_next > 0
        {
            now.hidden = old.hidden;
            let complete = |new: usize| count + old.hidden + new as u32 == mailbox.exists;
            let found = match (old.mod_seq, now.mod_seq) {
                (Some(a), Some(b)) if a == b && old.uid_next == now.uid_next && complete(0) => {
                    return Ok((now, Listing::Same));
                }
                (Some(a), Some(_)) => {
                    let since = format!(" (CHANGEDSINCE {a})");
                    Some(self.flags_of("1:*", &since).await?)
                }
                _ if quick && old.uid_next == now.uid_next => Some(Vec::new()),
                _ if quick => {
                    // n:* always returns the last message, even when it is older than n.
                    let mut found = self.flags_of(&format!("{}:*", old.uid_next), "").await?;
                    found.retain(|m| m.uid >= old.uid_next);
                    Some(found)
                }
                _ => None,
            };
            if let Some(found) = found
                && !found.iter().any(|m| m.flags.deleted)
                && complete(found.iter().filter(|m| m.uid >= old.uid_next).count())
            {
                return Ok((now, Listing::Changes(found)));
            }
        }
        let all = self.flags_of("1:*", "").await?;
        now.hidden = all.iter().filter(|m| m.flags.deleted).count() as u32;
        Ok((now, Listing::All(all)))
    }

    async fn flags_of(&mut self, uids: &str, since: &str) -> Result<Vec<Listed>> {
        let host = self.host.clone();
        let query = format!("(UID FLAGS RFC822.SIZE){since}");
        let mut out = Vec::new();
        let mut stream = within(&host, self.session.uid_fetch(uids, query)).await?;
        while let Some(item) = timeout(WAIT, stream.next())
            .await
            .map_err(|_| Fail::timeout(&host))?
        {
            let f = item.map_err(|e| fail(&host, e))?;
            // Without a size it is a flag change the server mentions on the side.
            if let (Some(uid), Some(size)) = (f.uid, f.size) {
                out.push(Listed {
                    uid,
                    size,
                    flags: flags(&f),
                });
            }
        }
        Ok(out)
    }

    /// Forgets what the server mentioned so far. Call before `listing`, then `idle` knows what
    /// happened in between.
    pub fn forget_news(&self) {
        while self.session.unsolicited_responses.try_recv().is_ok() {}
    }

    /// Waits until the open folder changes or `stop` finishes. Returns whether it changed.
    pub async fn idle(self, stop: impl Future<Output = ()>) -> Result<(Conn, bool)> {
        let news = self.session.unsolicited_responses.clone();
        let mut handle = self.session.idle();
        within(&self.host, handle.init()).await?;
        let mut changed = false;
        while let Ok(n) = news.try_recv() {
            changed |= match n {
                UnsolicitedResponse::Exists(n) => n != self.exists,
                UnsolicitedResponse::Expunge(_) => true,
                _ => false,
            };
        }
        if !changed {
            let (wait, _interrupt) = handle.wait();
            tokio::select! {
                end = wait => changed = match end.map_err(|e| fail(&self.host, e))? {
                    IdleResponse::NewData(_) => true,
                    IdleResponse::Timeout => false,
                    IdleResponse::ManualInterrupt => return Err(fail(&self.host, Error::ConnectionLost)),
                },
                () = stop => {}
            }
        }
        // Short, because after sleep this connection is usually dead.
        let session = timeout(Duration::from_secs(8), handle.done())
            .await
            .map_err(|_| Fail::timeout(&self.host))?
            .map_err(|e| fail(&self.host, e))?;
        Ok((Conn { session, ..self }, changed))
    }

    /// Downloads from the open folder without marking anything as read.
    pub async fn fetch(&mut self, uids: &[u32], headers_only: bool) -> Result<Vec<Fetched>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let host = self.host.clone();
        let what = if headers_only {
            "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER])"
        } else {
            "(UID FLAGS INTERNALDATE BODY.PEEK[])"
        };
        let mut out = Vec::with_capacity(uids.len());
        let mut stream = within(&host, self.session.uid_fetch(uid_set(uids), what)).await?;
        while let Some(item) = timeout(WAIT * 5, stream.next())
            .await
            .map_err(|_| Fail::timeout(&host))?
        {
            let f = item.map_err(|e| fail(&host, e))?;
            let raw = if headers_only { f.header() } else { f.body() };
            if let (Some(uid), Some(raw)) = (f.uid, raw) {
                let received = f.internal_date().map_or(0, |d| d.timestamp());
                out.push(Fetched::new(uid, flags(&f), received, raw.to_vec()));
            }
        }
        Ok(out)
    }

    pub async fn open(&mut self, path: &str) -> Result<()> {
        let host = self.host.clone();
        within(&host, self.session.select(path)).await.map(drop)
    }

    pub async fn store(&mut self, uids: &[u32], flag: &str, on: bool) -> Result<()> {
        let host = self.host.clone();
        let query = format!("{}FLAGS.SILENT ({flag})", if on { '+' } else { '-' });
        within(&host, async {
            let stream = self.session.uid_store(uid_set(uids), query).await?;
            stream
                .collect::<Vec<_>>()
                .await
                .into_iter()
                .collect::<async_imap::error::Result<Vec<_>>>()
        })
        .await
        .map(drop)
    }

    /// Without UIDPLUS the messages stay on the server, marked as deleted: a plain EXPUNGE would
    /// also remove what other mail programs marked. Marked messages are never shown.
    pub async fn erase(&mut self, uids: &[u32]) -> Result<()> {
        self.store(uids, "\\Deleted", true).await?;
        if self.can_expunge_uid {
            let host = self.host.clone();
            within(&host, async {
                let stream = self.session.uid_expunge(uid_set(uids)).await?;
                stream
                    .collect::<Vec<_>>()
                    .await
                    .into_iter()
                    .collect::<async_imap::error::Result<Vec<_>>>()
            })
            .await?;
        }
        Ok(())
    }

    pub async fn move_to(&mut self, uids: &[u32], path: &str) -> Result<()> {
        let host = self.host.clone();
        if self.can_move {
            return within(&host, self.session.uid_mv(uid_set(uids), path)).await;
        }
        within(&host, self.session.uid_copy(uid_set(uids), path)).await?;
        self.erase(uids).await
    }

    pub async fn create(&mut self, path: &str) -> Result<()> {
        let host = self.host.clone();
        within(&host, self.session.create(path)).await
    }

    /// Saves a sent message, unless the server has already put it there.
    pub async fn save_sent(&mut self, path: &str, message_id: &str, raw: &[u8]) -> Result<()> {
        let host = self.host.clone();
        within(&host, self.session.examine(path)).await?;
        let query = format!("HEADER Message-ID \"<{message_id}>\"");
        if !within(&host, self.session.uid_search(query))
            .await?
            .is_empty()
        {
            return Ok(());
        }
        timeout(
            WAIT * 5,
            self.session.append(path, Some("(\\Seen)"), None, raw),
        )
        .await
        .map_err(|_| Fail::timeout(&host))?
        .map_err(|e| fail(&host, e))
    }
}

fn marked_role(attributes: &[NameAttribute<'_>]) -> Option<Role> {
    attributes.iter().find_map(|a| match a {
        NameAttribute::Sent => Some(Role::Sent),
        NameAttribute::Drafts => Some(Role::Drafts),
        NameAttribute::Trash => Some(Role::Trash),
        NameAttribute::Archive | NameAttribute::All => Some(Role::Archive),
        NameAttribute::Junk => Some(Role::Junk),
        _ => None,
    })
}

fn assign_roles(folders: &mut [Folder]) {
    let mut taken = Vec::new();
    for f in folders.iter_mut() {
        if f.path.eq_ignore_ascii_case("INBOX") {
            f.role = Some(Role::Inbox);
        }
        match f.role {
            Some(r) if taken.contains(&r) => f.role = None,
            Some(r) => taken.push(r),
            None => {}
        }
    }
    // Servers that mark nothing: go by the usual names.
    for f in folders.iter_mut().filter(|f| f.role.is_none()) {
        let role = match f.name.to_lowercase().as_str() {
            "sent" | "sent items" | "sent messages" | "sent mail" | "gesendet"
            | "gesendete elemente" | "gesendete objekte" => Role::Sent,
            "drafts" | "draft" | "entwürfe" => Role::Drafts,
            "trash"
            | "deleted"
            | "deleted items"
            | "deleted messages"
            | "papierkorb"
            | "gelöschte elemente"
            | "gelöschte objekte" => Role::Trash,
            "archive" | "archives" | "archiv" => Role::Archive,
            "junk" | "spam" | "junk e-mail" | "junk email" => Role::Junk,
            _ => continue,
        };
        if !taken.contains(&role) {
            taken.push(role);
            f.role = Some(role);
        }
    }
}

/// Folder names travel in a variant of UTF-7 (RFC 3501, 5.1.3). Broken names are shown as they are.
fn decode_utf7(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let Some((code, tail)) = after.split_once('-') else {
            return s.to_owned();
        };
        if code.is_empty() {
            out.push('&');
        } else {
            let (mut bits, mut held, mut units) = (0u32, 0, Vec::new());
            for c in code.bytes() {
                let v = match c {
                    b'A'..=b'Z' => c - b'A',
                    b'a'..=b'z' => c - b'a' + 26,
                    b'0'..=b'9' => c - b'0' + 52,
                    b'+' => 62,
                    b',' => 63,
                    _ => return s.to_owned(),
                };
                bits = bits << 6 | u32::from(v);
                held += 6;
                if held >= 16 {
                    held -= 16;
                    units.push((bits >> held) as u16);
                    bits &= (1 << held) - 1;
                }
            }
            match String::from_utf16(&units) {
                Ok(text) => out.push_str(&text),
                Err(_) => return s.to_owned(),
            }
        }
        rest = tail;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_are_decoded() {
        assert_eq!(decode_utf7("Entw&APw-rfe"), "Entwürfe");
        assert_eq!(decode_utf7("A&-B"), "A&B");
        assert_eq!(decode_utf7("&2D3eAA-"), "😀");
        assert_eq!(decode_utf7("&bad"), "&bad");
        assert_eq!(decode_utf7("&!!-"), "&!!-");
    }

    #[test]
    fn uid_sets_are_compact() {
        assert_eq!(uid_set(&[9, 1, 2, 3, 7, 3]), "1:3,7,9");
    }

    #[test]
    fn server_marks_beat_names_and_no_role_is_given_twice() {
        let f = |path: &str, role| Folder {
            path: path.into(),
            name: path.into(),
            role,
        };
        let mut all = [
            f("Sent", None),
            f("Verschickt", Some(Role::Sent)),
            f("inbox", None),
            f("Papierkorb", None),
            f("Trash", None),
        ];
        assign_roles(&mut all);
        let roles: Vec<_> = all.iter().map(|f| f.role).collect();
        assert_eq!(
            roles,
            [
                None,
                Some(Role::Sent),
                Some(Role::Inbox),
                Some(Role::Trash),
                None
            ]
        );
    }

    #[test]
    fn an_echoed_password_is_not_repeated() {
        assert_eq!(
            words("code: None, info: Some(\"LOGIN failed.\")"),
            "LOGIN failed."
        );
        assert_eq!(words("code: None, info: None"), "");
        assert!(
            !refused("h", "LOGIN a hunter2 failed", "hunter2")
                .message
                .contains("hunter2")
        );
        assert!(
            refused("h", "app password required", "x")
                .message
                .contains("app password")
        );
    }

    /// Answers EXAMINE and FETCH from a script and records what was asked.
    async fn scripted(
        answers: Vec<(&'static str, &'static str)>,
    ) -> (Conn, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (listener, acceptor) = tls::test_listener().await;
        let port = listener.local_addr().unwrap().port();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut s = BufReader::new(acceptor.accept(tcp).await.unwrap());
            s.write_all(b"* OK hi\r\n").await.unwrap();
            let mut answers = answers.into_iter();
            let mut line = String::new();
            while s.read_line(&mut line).await.unwrap_or(0) > 0 {
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                let before = match command.split(' ').next().unwrap() {
                    "CAPABILITY" => "* CAPABILITY IMAP4rev1 IDLE CONDSTORE\r\n",
                    "LOGIN" => "",
                    _ => {
                        log.lock().unwrap().push(command.to_owned());
                        let (starts, answer) =
                            answers.next().expect("one more command than expected");
                        assert!(command.starts_with(starts), "{command}");
                        answer
                    }
                };
                s.write_all(format!("{before}{tag} OK done\r\n").as_bytes())
                    .await
                    .unwrap();
                line.clear();
            }
        });
        let server = Server {
            host: "localhost".into(),
            port,
            tls: Tls::Implicit,
            user: "u".into(),
        };
        (connect(&server, "pw").await.unwrap(), asked)
    }

    #[tokio::test]
    async fn an_unchanged_folder_is_not_read_again() {
        const OPEN: &str = "* 3 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT 10] ok\r\n* OK [HIGHESTMODSEQ 50] ok\r\n";
        const NEWER: &str = "* 4 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT 11] ok\r\n* OK [HIGHESTMODSEQ 60] ok\r\n";
        const TWO: &str = "* 1 FETCH (UID 4 FLAGS (\\Seen) RFC822.SIZE 9 MODSEQ (55))\r\n* 4 FETCH (UID 10 FLAGS () RFC822.SIZE 9 MODSEQ (60))\r\n";
        const PLAIN: &str = "* 4 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT 11] ok\r\n";
        let (mut c, asked) = scripted(vec![
            ("EXAMINE", OPEN),
            ("EXAMINE", NEWER),
            (
                "UID FETCH 1:* (UID FLAGS RFC822.SIZE) (CHANGEDSINCE 50)",
                TWO,
            ),
            // One message fewer than the cache expects: something was deleted, so read everything.
            ("EXAMINE", NEWER),
            (
                "UID FETCH 1:* (UID FLAGS RFC822.SIZE) (CHANGEDSINCE 50)",
                TWO,
            ),
            ("UID FETCH 1:* (UID FLAGS RFC822.SIZE)", TWO),
            // Without CONDSTORE a quick look asks for new messages only, a full one for all.
            ("EXAMINE", PLAIN),
            ("UID FETCH 10:* (UID FLAGS RFC822.SIZE)", TWO),
            ("EXAMINE", PLAIN),
            ("UID FETCH 1:* (UID FLAGS RFC822.SIZE)", TWO),
        ])
        .await;
        let mark = Mark {
            validity: 7,
            uid_next: 10,
            mod_seq: Some(50),
            hidden: 1,
        };
        let plain = Mark {
            mod_seq: None,
            ..mark
        };
        let (_, a) = c.listing("INBOX", Some((mark, 2)), false).await.unwrap();
        assert!(matches!(a, Listing::Same));
        let (now, b) = c.listing("INBOX", Some((mark, 2)), false).await.unwrap();
        assert!(
            matches!(&b, Listing::Changes(l) if l.len() == 2 && l[0].flags.seen),
            "{b:?}"
        );
        assert_eq!((now.uid_next, now.mod_seq, now.hidden), (11, Some(60), 1));
        let (_, d) = c.listing("INBOX", Some((mark, 3)), false).await.unwrap();
        assert!(matches!(d, Listing::All(_)));
        let (_, e) = c.listing("INBOX", Some((plain, 2)), true).await.unwrap();
        assert!(
            matches!(&e, Listing::Changes(l) if l.len() == 1 && l[0].uid == 10),
            "{e:?}"
        );
        let (_, f) = c.listing("INBOX", Some((plain, 2)), false).await.unwrap();
        assert!(matches!(f, Listing::All(_)));
        assert_eq!(asked.lock().unwrap().len(), 10);
    }
}
