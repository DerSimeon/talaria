//! A small POP3 client (RFC 1939, 2595, 5034). The one maintained crate, async-pop 1.1.3, loops
//! forever when the server hangs up and leaves the escaping of dots in the mail it returns.

use std::collections::HashMap;
use std::time::Duration;

use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;

use crate::error::{Fail, Kind, Result};
use crate::login::{Login, base64, xoauth2};
use crate::store::{Server, Tls};
use crate::tls;

const WAIT: Duration = Duration::from_secs(60);
const LINE: u64 = 64 * 1024;
/// Above any provider's limit. Keeps a broken server from filling the memory.
pub const LARGEST: usize = 200_000_000;

pub struct Conn {
    io: BufReader<TlsStream<TcpStream>>,
    host: String,
}

fn lost(host: &str) -> Fail {
    Fail::new(Kind::Offline, format!("{host} closed the connection."))
}

/// One line without its line break. Long mail lines are fine, endless ones are not.
async fn line<S: AsyncBufRead + Unpin>(io: &mut S, host: &str, most: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut limited = (&mut *io).take(most);
    let n = timeout(WAIT, limited.read_until(b'\n', &mut out))
        .await
        .map_err(|_| Fail::timeout(host))?
        .map_err(|e| Fail::network(host, &e))?;
    if out.pop() != Some(b'\n') {
        return Err(if n as u64 == most {
            Fail::other(format!(
                "{host} sent an answer Talaria does not understand."
            ))
        } else {
            lost(host)
        });
    }
    if out.last() == Some(&b'\r') {
        out.pop();
    }
    Ok(out)
}

/// The text after +OK, or the server's words after -ERR as the inner error.
async fn answer<S: AsyncBufRead + Unpin>(
    io: &mut S,
    host: &str,
) -> Result<std::result::Result<String, String>> {
    let line = String::from_utf8_lossy(&line(io, host, LINE).await?).into_owned();
    let rest = |mark: &str| line.strip_prefix(mark).map(|r| r.trim().to_owned());
    if let Some(ok) = rest("+OK") {
        return Ok(Ok(ok));
    }
    if let Some(no) = rest("-ERR") {
        return Ok(Err(no));
    }
    // "+ " asks for more during AUTH.
    rest("+").map(Ok).ok_or_else(|| {
        Fail::other(format!(
            "{host} sent an answer Talaria does not understand."
        ))
    })
}

async fn say<S: AsyncWrite + Unpin>(io: &mut S, host: &str, text: &str) -> Result<()> {
    // Nothing a server or profile supplied may smuggle in a second command.
    if text.contains(['\r', '\n']) {
        return Err(Fail::other(
            "The user name or password contains a line break.",
        ));
    }
    let send = async {
        // In one piece, so that the server never sees half a command.
        let whole = zeroize::Zeroizing::new(format!("{text}\r\n"));
        io.write_all(whole.as_bytes()).await?;
        io.flush().await
    };
    timeout(WAIT, send)
        .await
        .map_err(|_| Fail::timeout(host))?
        .map_err(|e| Fail::network(host, &e))
}

fn no(host: &str, text: &str) -> Fail {
    Fail::other(format!("{host} refused a request: {text}"))
}

/// A mailbox that is only busy must not look like a wrong password: that would stop all retries. A
/// locked account is a refusal, because more tries would keep it locked.
fn not_now(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    let has = |all: &[&str]| all.iter().any(|s| t.contains(s));
    has(&["[in-use]", "[login-delay]", "[sys/temp]"])
        || has(&["mailbox", "maildrop"]) && has(&["lock", "in use", "busy"])
}

pub async fn connect(server: &Server, login: &Login) -> Result<Conn> {
    let host = server.host.as_str();
    let tcp = tls::tcp(host, server.port).await?;
    let greet = |a: std::result::Result<String, String>| a.map_err(|t| no(host, &t));
    let mut c = match server.tls {
        Tls::Implicit => {
            let mut c = Conn {
                io: BufReader::new(tls::wrap(host, tcp).await?),
                host: host.to_owned(),
            };
            greet(answer(&mut c.io, host).await?)?;
            c
        }
        Tls::Starttls => {
            let mut plain = BufReader::new(tcp);
            greet(answer(&mut plain, host).await?)?;
            say(&mut plain, host, "STLS").await?;
            if answer(&mut plain, host).await?.is_err() {
                return Err(Fail::new(
                    Kind::Tls,
                    format!(
                        "{host} does not offer encryption on this port, so Talaria did not sign in."
                    ),
                ));
            }
            // Anything the server sent early is dropped with the buffer, never trusted.
            Conn {
                io: BufReader::new(tls::wrap(host, plain.into_inner()).await?),
                host: host.to_owned(),
            }
        }
    };
    c.sign_in(&server.user, login).await?;
    Ok(c)
}

impl Conn {
    async fn ask(&mut self, command: &str) -> Result<std::result::Result<String, String>> {
        say(&mut self.io, &self.host, command).await?;
        answer(&mut self.io, &self.host).await
    }

    async fn must(&mut self, command: &str) -> Result<String> {
        let host = self.host.clone();
        self.ask(command).await?.map_err(|t| no(&host, &t))
    }

    async fn sign_in(&mut self, user: &str, login: &Login) -> Result<()> {
        // The token goes on a line of its own, as Microsoft documents.
        let (first, second) = match login {
            Login::Password(p) => (
                format!("USER {user}"),
                zeroize::Zeroizing::new(format!("PASS {}", p.as_str())),
            ),
            Login::Token(t) => ("AUTH XOAUTH2".to_owned(), base64(&xoauth2(user, t))),
        };
        let mut said = self.ask(&first).await?;
        if said.is_ok() {
            said = self.ask(&second).await?;
        }
        match said {
            Ok(_) => Ok(()),
            Err(t) if not_now(&t) => Err(Fail::other(format!(
                "{} is busy with this mailbox. Talaria tries again. It said: {t}",
                self.host
            ))),
            Err(t) => Err(login.refused(&self.host, &t)),
        }
    }

    /// The lines after +OK up to the closing dot, with escaped dots restored.
    async fn body(&mut self, most: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let l = line(&mut self.io, &self.host, most as u64).await?;
            let l = match l.strip_prefix(b".") {
                Some([]) => return Ok(out),
                Some(rest) => rest,
                None => &l,
            };
            if out.len() + l.len() > most {
                return Err(Fail::other(format!(
                    "{} sent more than it announced.",
                    self.host
                )));
            }
            out.extend_from_slice(l);
            out.extend_from_slice(b"\r\n");
        }
    }

    async fn pairs(&mut self, command: &str) -> Result<Vec<(u32, String)>> {
        self.must(command).await?;
        let text = self.body(LARGEST).await?;
        Ok(String::from_utf8_lossy(&text)
            .lines()
            .filter_map(|l| {
                let (n, rest) = l.trim().split_once(' ')?;
                Some((n.parse().ok()?, rest.trim().to_owned()))
            })
            .collect())
    }

    /// Number and lasting name of every message.
    pub async fn names(&mut self) -> Result<Vec<(u32, String)>> {
        let host = self.host.clone();
        self.pairs("UIDL").await.map_err(|f| match f.kind {
            Kind::Other => Fail::other(format!(
                "{host} does not support UIDL, which Talaria needs to never download a message twice."
            )),
            _ => f,
        })
    }

    pub async fn sizes(&mut self) -> Result<HashMap<u32, usize>> {
        let all = self.pairs("LIST").await?;
        Ok(all
            .into_iter()
            .filter_map(|(n, size)| Some((n, size.split(' ').next()?.parse().ok()?)))
            .collect())
    }

    pub async fn download(&mut self, n: u32) -> Result<Vec<u8>> {
        self.must(&format!("RETR {n}")).await?;
        self.body(LARGEST).await
    }

    /// Takes effect only when `quit` succeeds.
    pub async fn delete(&mut self, n: u32) -> Result<()> {
        self.must(&format!("DELE {n}")).await.map(drop)
    }

    pub async fn quit(mut self) -> Result<()> {
        self.must("QUIT").await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays a script: for each expected command, the bytes to answer with.
    async fn scripted(script: Vec<(&'static str, &'static str)>) -> Server {
        let (listener, acceptor) = tls::test_listener().await;
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut s = BufReader::new(acceptor.accept(tcp).await.unwrap());
            s.write_all(b"+OK hi\r\n").await.unwrap();
            for (want, answer) in script {
                let mut got = String::new();
                s.read_line(&mut got).await.unwrap();
                assert_eq!(got.trim_end(), want);
                s.write_all(answer.as_bytes()).await.unwrap();
            }
            let _ = s.shutdown().await;
        });
        Server {
            host: "localhost".into(),
            port,
            tls: Tls::Implicit,
            user: "u".into(),
        }
    }

    fn password() -> Login {
        Login::Password("p w".to_owned().into())
    }

    #[tokio::test]
    async fn mail_arrives_unchanged_and_a_hangup_ends_the_wait() {
        let s = scripted(vec![
            ("USER u", "+OK\r\n"),
            ("PASS p w", "+OK\r\n"),
            ("UIDL", "+OK\r\n1 a b\r\n2 .x\r\n.\r\n"),
            (
                "RETR 1",
                "+OK\r\nSubject: a\r\n\r\n..dot\r\n...\r\n\r\nend\r\n.\r\n",
            ),
            ("RETR 2", "+OK\r\nhalf a mess"),
        ])
        .await;
        let mut c = connect(&s, &password()).await.unwrap();
        assert_eq!(
            c.names().await.unwrap(),
            [(1, "a b".into()), (2, ".x".into())]
        );
        assert_eq!(
            c.download(1).await.unwrap(),
            b"Subject: a\r\n\r\n.dot\r\n..\r\n\r\nend\r\n"
        );
        let cut = timeout(Duration::from_secs(5), c.download(2)).await;
        assert_eq!(cut.unwrap().unwrap_err().kind, Kind::Offline);
    }

    #[tokio::test]
    async fn a_busy_mailbox_is_not_a_wrong_password() {
        for (said, kind) in [
            ("-ERR [IN-USE] later\r\n", Kind::Other),
            ("-ERR maildrop already locked\r\n", Kind::Other),
            ("-ERR account locked, too many tries\r\n", Kind::Auth),
            ("-ERR bad login\r\n", Kind::Auth),
        ] {
            let s = scripted(vec![("USER u", "+OK\r\n"), ("PASS p w", said)]).await;
            assert_eq!(
                connect(&s, &password()).await.err().unwrap().kind,
                kind,
                "{said}"
            );
        }
    }

    #[tokio::test]
    async fn tokens_go_on_their_own_line() {
        let s = scripted(vec![
            ("AUTH XOAUTH2", "+ \r\n"),
            ("dXNlcj11AWF1dGg9QmVhcmVyIHQBAQ==", "+OK\r\n"),
        ])
        .await;
        assert!(
            connect(&s, &Login::Token("t".to_owned().into()))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn line_breaks_in_a_password_send_nothing() {
        let s = scripted(vec![("USER u", "+OK\r\n")]).await;
        let sly = Login::Password("x\r\nDELE 1".to_owned().into());
        assert_eq!(connect(&s, &sly).await.err().unwrap().kind, Kind::Other);
    }
}
