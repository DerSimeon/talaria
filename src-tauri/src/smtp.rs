//! Hands one message to the outgoing server and is exact about how far it got.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::task::{Context, Poll};
use std::time::Duration;

use lettre::Address;
use lettre::transport::smtp::Error;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{
    AsyncSmtpConnection, AsyncTokioStream, Certificate, TlsParameters,
};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::ClientId;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;

use crate::error::{Fail, Kind, Result};
use crate::login::Login;
use crate::store::{Server, Tls};
use crate::tls;

const WAIT: Duration = Duration::from_secs(60);

/// Counts what has been handed to the network, for the progress display.
struct Counted<S> {
    inner: S,
    peer: SocketAddr,
    written: Arc<AtomicUsize>,
}

impl<S> fmt::Debug for Counted<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Counted")
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Counted<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Counted<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let out = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = out {
            self.written.fetch_add(n, Relaxed);
        }
        out
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl AsyncTokioStream for Counted<TcpStream> {
    fn peer_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.peer)
    }
}

impl AsyncTokioStream for Counted<TlsStream<TcpStream>> {
    fn peer_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.peer)
    }
}

fn fail(host: &str, e: &Error) -> Fail {
    if e.status().is_some() {
        return Fail::other(format!("{host} refused the message: {}", reason(e)));
    }
    if e.is_timeout() {
        return Fail::timeout(host);
    }
    match Fail::network(host, e) {
        f if f.kind == Kind::Offline && e.is_tls() => Fail::new(Kind::Tls, f.message),
        f => f,
    }
}

fn reason(e: &Error) -> String {
    std::error::Error::source(e).map_or_else(|| e.to_string(), |s| s.to_string())
}

async fn within<T>(
    host: &str,
    f: impl Future<Output = std::result::Result<T, Error>>,
) -> Result<T> {
    timeout(WAIT, f)
        .await
        .map_err(|_| Fail::timeout(host))?
        .map_err(|e| fail(host, &e))
}

pub async fn connect(server: &Server, login: &Login) -> Result<AsyncSmtpConnection> {
    Ok(connect_counted(server, login).await?.0)
}

/// Also returns the number of bytes written so far, which keeps counting.
pub async fn connect_counted(
    server: &Server,
    login: &Login,
) -> Result<(AsyncSmtpConnection, Arc<AtomicUsize>)> {
    let host = server.host.as_str();
    let broken = |e: Error| Fail::new(Kind::Tls, e.to_string());
    let hello = ClientId::default();
    let written = Arc::new(AtomicUsize::new(0));
    let tcp = tls::tcp(host, server.port).await?;
    let peer = tcp.peer_addr().map_err(|e| Fail::network(host, &e))?;
    let mut conn = match server.tls {
        Tls::Implicit => {
            let stream = Box::new(Counted {
                inner: tls::wrap(host, tcp).await?,
                peer,
                written: written.clone(),
            });
            within(
                host,
                AsyncSmtpConnection::connect_with_transport(stream, &hello),
            )
            .await?
        }
        Tls::Starttls => {
            let mut params = TlsParameters::builder(host.to_owned());
            for der in tls::extra_roots() {
                params = params.add_root_certificate(Certificate::from_der(der).map_err(broken)?);
            }
            let params = params.build_rustls().map_err(broken)?;
            let stream = Box::new(Counted {
                inner: tcp,
                peer,
                written: written.clone(),
            });
            let mut conn = within(
                host,
                AsyncSmtpConnection::connect_with_transport(stream, &hello),
            )
            .await?;
            if !conn.can_starttls() {
                conn.abort().await;
                return Err(Fail::new(
                    Kind::Tls,
                    format!(
                        "{host} does not offer encryption on this port, so Talaria did not sign in."
                    ),
                ));
            }
            within(host, conn.starttls(params, &hello)).await?;
            assert!(conn.is_encrypted(), "never sign in without encryption");
            conn
        }
    };
    // Some profiles describe an outgoing server that takes mail without a sign-in.
    if server.user.is_empty() {
        return Ok((conn, written));
    }
    let who = Credentials::new(server.user.clone(), login.secret().to_owned());
    let how: &[Mechanism] = if login.is_token() {
        &[Mechanism::Xoauth2]
    } else {
        &[Mechanism::Plain, Mechanism::Login]
    };
    match timeout(WAIT, conn.auth(how, &who)).await {
        Err(_) => Err(Fail::timeout(host)),
        Ok(Ok(_)) => Ok((conn, written)),
        Ok(Err(e)) if e.is_permanent() => Err(login.refused(host, &reason(&e))),
        // Some servers refuse a token with one more challenge, which lettre does not answer.
        Ok(Err(e)) if e.is_client() && login.is_token() => Err(login.refused(host, "")),
        Ok(Err(e)) if e.is_client() => Err(Fail::other(format!(
            "{host} does not accept a password for sending."
        ))),
        Ok(Err(e)) => Err(fail(host, &e)),
    }
}

/// `at_data` runs right before the point of no return and must have reached the disk when it
/// returns. Kind::Uncertain means the server may have the message; any other error means it does not.
pub async fn deliver(
    conn: &mut AsyncSmtpConnection,
    host: &str,
    from: &Address,
    to: &[Address],
    raw: &[u8],
    at_data: impl FnOnce() -> Result<()>,
) -> Result<()> {
    within(host, conn.command(Mail::new(Some(from.clone()), vec![]))).await?;
    for address in to {
        // One refused address stops the whole message: half a delivery is hard to put right.
        match timeout(WAIT, conn.command(Rcpt::new(address.clone(), vec![]))).await {
            Err(_) => return Err(Fail::timeout(host)),
            Ok(Ok(_)) => {}
            Ok(Err(e)) if e.status().is_some() => {
                return Err(Fail::other(format!(
                    "{host} refused the address {address}: {}. Nothing was sent.",
                    reason(&e)
                )));
            }
            Ok(Err(e)) => return Err(fail(host, &e)),
        }
    }
    within(host, conn.command(Data)).await?;
    at_data()?;
    let limit = WAIT * 5 + Duration::from_secs(raw.len() as u64 / 20_000);
    match timeout(limit, conn.message(raw)).await {
        Ok(Ok(_)) => Ok(()),
        // A numbered answer is a clear no. Silence or a lost connection is not an answer.
        Ok(Err(e)) if e.status().is_some() => Err(fail(host, &e)),
        _ => Err(Fail::new(
            Kind::Uncertain,
            format!("The connection to {host} dropped before it confirmed the message."),
        )),
    }
}

pub fn address(s: &str) -> Result<Address> {
    let bad = || Fail::other(format!("“{s}” is not a complete email address."));
    if !s.is_ascii() {
        return Err(Fail::other(format!(
            "“{s}” has characters Talaria cannot send to yet."
        )));
    }
    Address::from_str(s).map_err(|_| bad())
}

/// Reads "Ann <ann@example.com>, bob@example.com". Strict, because a skipped address would go unnoticed.
pub fn addresses(line: &str) -> Result<Vec<(String, Address)>> {
    let mut tokens = vec![String::new()];
    let (mut quoted, mut angled) = (false, false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angled = true,
            '>' if !quoted => angled = false,
            ',' | ';' | '\n' if !quoted && !angled => {
                tokens.push(String::new());
                continue;
            }
            _ => {}
        }
        tokens.last_mut().expect("never empty").push(c);
    }
    let mut out: Vec<(String, Address)> = Vec::new();
    for token in tokens.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        let (name, addr) = match token.split_once('<') {
            Some((name, rest)) => {
                let addr = rest.strip_suffix('>').ok_or_else(|| {
                    Fail::other(format!("“{token}” is not a complete email address."))
                })?;
                let name = name.trim().trim_matches('"').replace(['\r', '\n'], " ");
                (name, addr.trim())
            }
            None => (String::new(), token),
        };
        out.push((name, address(addr)?));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    #[test]
    fn recipients_are_read_strictly() {
        let got = addresses("\"Doe, Ann\" <ann@example.test>; bob@example.test,").unwrap();
        assert_eq!(got[0].0, "Doe, Ann");
        assert_eq!(got[1].1.to_string(), "bob@example.test");
        for bad in [
            "ann",
            "a@example.test b@example.test",
            "Ann <a@example.test",
            "<a@example.test> x",
            "a@example.test\r\nBcc: x",
            "ü@example.test",
        ] {
            assert!(addresses(bad).is_err(), "{bad}");
        }
    }

    fn password() -> Login {
        Login::Password("pw".to_owned().into())
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Script {
        Accept,
        RejectAfterData,
        DropAfterData,
        DropAtData,
        RejectSecondRecipient,
    }

    /// A real TLS server that misbehaves on cue, which GreenMail cannot do.
    async fn fake(script: Script) -> Server {
        let (listener, acceptor) = tls::test_listener().await;
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut s = BufReader::new(acceptor.accept(tcp).await.unwrap());
            s.write_all(b"220 fake\r\n").await.unwrap();
            let (mut line, mut rcpts) = (String::new(), 0);
            while s.read_line(&mut line).await.unwrap_or(0) > 0 {
                let answer: &[u8] = match line.get(..4).unwrap_or("") {
                    "EHLO" => b"250-fake\r\n250 AUTH PLAIN\r\n",
                    "AUTH" => b"235 ok\r\n",
                    "RCPT" => {
                        rcpts += 1;
                        if script == Script::RejectSecondRecipient && rcpts == 2 {
                            b"550 no such user\r\n"
                        } else {
                            b"250 ok\r\n"
                        }
                    }
                    "DATA" if script == Script::DropAtData => return,
                    "DATA" => {
                        s.write_all(b"354 go\r\n").await.unwrap();
                        let mut seen = Vec::new();
                        while !seen.ends_with(b"\r\n.\r\n") {
                            seen.push(s.read_u8().await.unwrap());
                        }
                        match script {
                            Script::DropAfterData => return,
                            Script::RejectAfterData => b"554 looks like spam\r\n",
                            _ => b"250 queued\r\n",
                        }
                    }
                    _ => b"250 ok\r\n",
                };
                s.write_all(answer).await.unwrap();
                line.clear();
            }
        });
        Server {
            host: "localhost".into(),
            port,
            tls: Tls::Implicit,
            user: "u".into(),
        }
    }

    /// Returns the outcome and whether the point of no return was recorded.
    async fn run(script: Script) -> (Option<Kind>, bool) {
        let server = fake(script).await;
        let mut conn = connect(&server, &password()).await.unwrap();
        let a = |s| address(s).unwrap();
        let marked = AtomicBool::new(false);
        let out = deliver(
            &mut conn,
            "localhost",
            &a("me@example.test"),
            &[a("x@example.test"), a("y@example.test")],
            b"Subject: x\r\n\r\n.hidden dot\r\n",
            || {
                marked.store(true, SeqCst);
                Ok(())
            },
        )
        .await;
        (out.err().map(|f| f.kind), marked.into_inner())
    }

    #[tokio::test]
    async fn only_a_drop_after_the_message_text_is_uncertain() {
        use Script::*;
        let (a, b, c, d, e) = tokio::join!(
            run(Accept),
            run(RejectAfterData),
            run(DropAfterData),
            run(DropAtData),
            run(RejectSecondRecipient)
        );
        assert_eq!(a, (None, true));
        assert_eq!(b, (Some(Kind::Other), true));
        assert_eq!(c, (Some(Kind::Uncertain), true));
        assert_eq!(d, (Some(Kind::Offline), false));
        assert_eq!(e, (Some(Kind::Other), false));
    }

    /// Microsoft answers 535, Google sends a challenge with the reason first.
    #[tokio::test]
    async fn a_refused_token_asks_for_a_new_sign_in() {
        for no in ["535 5.7.3 Authentication unsuccessful\r\n", "334 eyJ9\r\n"] {
            let (listener, acceptor) = tls::test_listener().await;
            let port = listener.local_addr().unwrap().port();
            let heard = tokio::spawn(async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut s = BufReader::new(acceptor.accept(tcp).await.unwrap());
                s.write_all(b"220 fake\r\n").await.unwrap();
                let mut line = String::new();
                s.read_line(&mut line).await.unwrap();
                s.write_all(b"250-fake\r\n250 AUTH LOGIN XOAUTH2\r\n")
                    .await
                    .unwrap();
                line.clear();
                s.read_line(&mut line).await.unwrap();
                s.write_all(no.as_bytes()).await.unwrap();
                line
            });
            let server = Server {
                host: "localhost".into(),
                port,
                tls: Tls::Implicit,
                user: "u".into(),
            };
            let login = Login::Token("t".to_owned().into());
            let f = connect(&server, &login).await.err().unwrap();
            assert_eq!(f.kind, Kind::Auth, "{no}");
            assert_eq!(
                heard.await.unwrap().trim_end(),
                "AUTH XOAUTH2 dXNlcj11AWF1dGg9QmVhcmVyIHQBAQ=="
            );
        }
    }

    #[tokio::test]
    async fn no_encryption_means_no_password() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut s = BufReader::new(tcp);
            s.write_all(b"220 plain\r\n").await.unwrap();
            let (mut all, mut line) = (String::new(), String::new());
            while s.read_line(&mut line).await.unwrap_or(0) > 0 {
                all += &line;
                line.clear();
                if s.write_all(b"250 AUTH PLAIN\r\n").await.is_err() {
                    break;
                }
            }
            all
        });
        let server = Server {
            host: "localhost".into(),
            port,
            tls: Tls::Starttls,
            user: "u".into(),
        };
        assert_eq!(
            connect(&server, &password()).await.err().unwrap().kind,
            Kind::Tls
        );
        assert!(!heard.await.unwrap().contains("AUTH"));
    }
}
