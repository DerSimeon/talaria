//! One logged-in IMAP connection and the few commands Talaria uses.

use std::time::Duration;

use async_imap::types::{Flag, Name, NameAttribute};
use async_imap::{Client, Session, error::Error};
use futures_util::StreamExt;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;

use crate::error::{Fail, Kind, Result};
use crate::store::{Role, Server, Tls};
use crate::tls;

const WAIT: Duration = Duration::from_secs(60);

pub struct Conn {
    session: Session<TlsStream<TcpStream>>,
    host: String,
    can_move: bool,
    can_expunge_uid: bool,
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

    /// Opens a folder read-only and returns its uid validity with every message's flags and size.
    pub async fn listing(&mut self, path: &str) -> Result<(u32, Vec<Listed>)> {
        let host = self.host.clone();
        let mailbox = within(&host, self.session.examine(path)).await?;
        let mut out = Vec::with_capacity(mailbox.exists as usize);
        if mailbox.exists > 0 {
            let mut stream = within(
                &host,
                self.session.uid_fetch("1:*", "(UID FLAGS RFC822.SIZE)"),
            )
            .await?;
            while let Some(item) = timeout(WAIT, stream.next())
                .await
                .map_err(|_| Fail::timeout(&host))?
            {
                let f = item.map_err(|e| fail(&host, e))?;
                if let Some(uid) = f.uid {
                    out.push(Listed {
                        uid,
                        size: f.size.unwrap_or(0),
                        flags: flags(&f),
                    });
                }
            }
        }
        Ok((mailbox.uid_validity.unwrap_or(0), out))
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
                out.push(Fetched {
                    uid,
                    flags: flags(&f),
                    received: f.internal_date().map_or(0, |d| d.timestamp()),
                    raw: raw.to_vec(),
                });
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
}
