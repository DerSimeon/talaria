//! End to end against GreenMail, a real IMAP and SMTP server on this PC. Each test runs its own,
//! so tests can run side by side and one can pull the plug.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::*;
use crate::oauth::tests::{EXTRA, endpoint, grant};
use crate::store::Tls;

struct Mail {
    java: Child,
    ports: [u16; 5], // smtp, smtps, imap, imaps, pop3s
}

impl Drop for Mail {
    fn drop(&mut self) {
        let _ = self.java.kill();
        let _ = self.java.wait();
    }
}

fn files() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.mailserver")
}

async fn server() -> Mail {
    let free = [(); 5].map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap());
    server_on(free.map(|l| l.local_addr().unwrap().port())).await
}

async fn server_on(ports: [u16; 5]) -> Mail {
    let jar = files().join("greenmail-2.1.19.jar");
    assert!(jar.exists(), "run `bun run mailserver --prepare` first");
    let root = std::fs::read(files().join("server.der")).unwrap();
    crate::tls::TEST_ROOTS.lock().unwrap().push(root);
    let mut java = Command::new("java");
    for (name, port) in ["smtp", "smtps", "imap", "imaps", "pop3s"]
        .iter()
        .zip(ports)
    {
        java.arg(format!("-Dgreenmail.{name}.port={port}"));
    }
    let java = java
        .arg("-XX:TieredStopAtLevel=1")
        .arg(format!(
            "-Dgreenmail.tls.keystore.file={}",
            files().join("server.p12").display()
        ))
        .args([
            "-Dgreenmail.hostname=127.0.0.1",
            "-Dgreenmail.setup.starttlsenabled=true",
            "-Dgreenmail.users=ann:secret@example.test,bob:secret@example.test",
            "-jar",
        ])
        .arg(jar)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("java is needed for these tests");
    let mail = Mail { java, ports };
    for port in ports {
        for _ in 0..200 {
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    mail
}

impl Mail {
    fn settings(&self, who: &str, tls: Tls) -> Settings {
        let (out, inc) = match tls {
            Tls::Implicit => (self.ports[1], self.ports[3]),
            Tls::Starttls => (self.ports[0], self.ports[2]),
        };
        let at = |port| Server {
            host: "localhost".into(),
            port,
            tls,
            user: who.into(),
        };
        Settings {
            name: who.into(),
            from_name: format!("{who} Ünal"),
            email: format!("{who}@example.test"),
            protocol: Protocol::Imap,
            provider: None,
            leave_on_server: true,
            incoming: at(inc),
            outgoing: at(out),
        }
    }
}

struct App {
    core: Arc<Engine>,
    id: i64,
    _dir: tempfile::TempDir,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.core.remove_account(self.id); // takes the password out of Credential Manager
    }
}

fn secret() -> Keys {
    Keys::password("secret")
}

async fn app(s: Settings) -> App {
    creds::init().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = Engine::new(&dir.path().join("t.db"), |_| {}).unwrap();
    let id = core.add_account(s, secret()).await.unwrap();
    core.refresh(id).await;
    assert!(core.status(id).fail.is_none(), "{:?}", core.status(id));
    App {
        core,
        id,
        _dir: dir,
    }
}

impl App {
    fn mail(&self, key: &str) -> Vec<store::Line> {
        let db = self.core.db();
        store::rows(&db, &store::list(&db, self.id, key).unwrap().ids, true).unwrap()
    }
    fn draft(&self, to: &str, subject: &str) -> Draft {
        Draft {
            account: self.id,
            to: to.into(),
            subject: subject.into(),
            body: "Hi,\n.dot\nGrüße".into(),
            ..Draft::default()
        }
    }
    async fn wait(&self, what: &str, ok: impl Fn(&Self) -> bool) {
        for _ in 0..100 {
            if ok(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("never happened: {what}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn send_receive_reply_and_file() {
    let mail = server().await;
    let (ann, bob) = tokio::join!(
        app(mail.settings("ann", Tls::Implicit)),
        app(mail.settings("bob", Tls::Starttls))
    );

    let mut d = ann.draft("Bob <bob@example.test>", "Hällo");
    d.bcc = "ann@example.test".into();
    ann.core.send(d).await.unwrap();

    // Bob gets it, intact and without a trace of the BCC.
    bob.core.refresh(bob.id).await;
    let got = bob.mail("inbox");
    assert_eq!(
        (
            got.len(),
            got[0].subject.as_str(),
            got[0].from.name.as_str()
        ),
        (1, "Hällo", "ann Ünal")
    );
    let raw = String::from_utf8(bob.core.raw(got[0].id).await.unwrap()).unwrap();
    assert!(!raw.to_lowercase().contains("bcc"), "{raw}");
    if let Ok(pc) = std::env::var("COMPUTERNAME") {
        assert!(
            !raw.to_lowercase().contains(&pc.to_lowercase()),
            "the name of this PC leaked"
        );
    }
    let (view, _) = bob.core.view(got[0].id).await.unwrap();
    assert_eq!(
        view.text.unwrap().replace("\r\n", "\n").trim_end(),
        "Hi,\n.dot\nGrüße"
    );

    // Ann's copy is in Sent, once, even after another sync, and the outbox is empty.
    ann.wait("copy in Sent", |a| a.mail("sent").len() == 1)
        .await;
    ann.core.refresh(ann.id).await;
    // The single message: its conversation also holds the unread BCC copy.
    let sent = {
        let db = ann.core.db();
        let ids = store::list(&db, ann.id, "sent").unwrap().ids;
        store::rows(&db, &ids, false).unwrap()
    };
    assert_eq!(
        (sent.len(), sent[0].seen, sent[0].to.as_str()),
        (1, true, "Bob")
    );
    let copy = String::from_utf8(ann.core.raw(sent[0].id).await.unwrap()).unwrap();
    assert!(copy.contains("Bcc: ann@example.test"));
    let left: i64 = ann
        .core
        .db()
        .query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);

    // A reply points at the original and marks it as answered.
    let mut d = bob.draft("ann@example.test", "Re: Hällo");
    d.reply_to = Some(got[0].id);
    bob.core.send(d).await.unwrap();
    bob.wait("answered flag", |b| b.mail("inbox")[0].answered)
        .await;
    ann.core.refresh(ann.id).await;
    let reply = ann
        .mail("inbox")
        .into_iter()
        .find(|m| m.subject.starts_with("Re:"))
        .unwrap();
    let o = ann.core.origin(reply.id).await.unwrap();
    assert_eq!(
        o.references,
        [ann.core
            .origin(sent[0].id)
            .await
            .unwrap()
            .message_id
            .unwrap()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn flags_and_moves_reach_the_server() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    for n in 0..3 {
        a.core
            .send(a.draft("ann@example.test", &format!("m{n}")))
            .await
            .unwrap();
    }
    a.core.refresh(a.id).await;
    let id = |a: &App, key: &str, s: &str| a.mail(key).iter().find(|m| m.subject == s).unwrap().id;
    let (m0, m1, m2) = (
        id(&a, "inbox", "m0"),
        id(&a, "inbox", "m1"),
        id(&a, "inbox", "m2"),
    );
    a.core.act(&[m0], Action::Read, true).await.unwrap();
    a.core.act(&[m0, m1], Action::Star, true).await.unwrap();
    a.core.act(&[m1], Action::Archive, true).await.unwrap(); // creates the folder
    a.core.act(&[m2], Action::Trash, true).await.unwrap();
    a.wait("moved mail", |a| {
        a.mail("archive").len() == 1 && a.mail("trash").len() == 1
    })
    .await;
    a.core
        .act(&[id(&a, "trash", "m2")], Action::Erase, true)
        .await
        .unwrap();

    // A second PC with an empty cache sees the same.
    let b = app(mail.settings("ann", Tls::Starttls)).await;
    let inbox = b.mail("inbox");
    assert_eq!(
        (inbox.len(), inbox[0].seen, inbox[0].flagged),
        (1, true, true)
    );
    assert_eq!(b.mail("archive")[0].subject, "m1");
    assert!(b.mail("trash").is_empty());
    assert_eq!(b.mail("starred").len(), 2);

    // And changes made there arrive here.
    b.core
        .act(&[inbox[0].id], Action::Unread, true)
        .await
        .unwrap();
    b.core
        .act(&[b.mail("archive")[0].id], Action::Inbox, true)
        .await
        .unwrap();
    a.core.refresh(a.id).await;
    assert_eq!(a.mail("inbox").len(), 2);
    assert!(a.mail("inbox").iter().any(|m| m.subject == "m0" && !m.seen));
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_passwords_and_lost_connections_are_told_apart() {
    let mail = server().await;
    creds::init().unwrap();
    let refused = Engine::check(
        &mail.settings("ann", Tls::Implicit),
        &Keys::password("wrong"),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.incoming.unwrap().kind, Kind::Auth);
    assert_eq!(refused.outgoing.unwrap().kind, Kind::Auth);

    let a = app(mail.settings("ann", Tls::Implicit)).await;
    a.core
        .send(a.draft("ann@example.test", "kept"))
        .await
        .unwrap();
    a.core.refresh(a.id).await;
    drop(mail);
    a.core.refresh(a.id).await;
    assert_eq!(a.core.status(a.id).fail.unwrap().kind, Kind::Offline);
    let kept = a.mail("inbox");
    assert!(
        a.core.view(kept[0].id).await.is_ok(),
        "cached mail opens offline"
    );
    assert_eq!(
        a.core
            .act(&[kept[0].id], Action::Star, true)
            .await
            .unwrap_err()
            .kind,
        Kind::Offline
    );
    assert!(
        !a.mail("inbox")[0].flagged,
        "a change the server never got is not shown as done"
    );
    assert_eq!(
        a.core
            .send(a.draft("ann@example.test", "x"))
            .await
            .unwrap_err()
            .kind,
        Kind::Offline
    );
    assert!(
        store::outbox(&a.core.db()).unwrap().is_empty(),
        "the composer still has the draft"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_untrusted_certificate_stops_the_connection() {
    let mail = server().await;
    let mut s = mail.settings("ann", Tls::Implicit);
    s.incoming.host = "127.0.0.1".into(); // the certificate is for localhost
    s.outgoing.host = "127.0.0.1".into();
    let refused = Engine::check(&s, &secret()).await.unwrap_err();
    assert_eq!(refused.incoming.unwrap().kind, Kind::Tls);
    assert_eq!(refused.outgoing.unwrap().kind, Kind::Tls);
}

#[tokio::test(flavor = "multi_thread")]
async fn new_mail_is_pushed_and_accounts_do_not_hold_each_other_up() {
    let (one, two) = tokio::join!(server(), server());
    creds::init().unwrap();
    let a = app(one.settings("ann", Tls::Implicit)).await;
    let mut s = two.settings("bob", Tls::Implicit);
    s.name = "Second".into();
    let second = a.core.add_account(s.clone(), secret()).await.unwrap();
    let twice = a.core.add_account(s, secret()).await.unwrap_err();
    assert!(twice.incoming.unwrap().message.contains("already"));

    // The next regular check is five minutes away, so only push can be this fast.
    a.core.start().unwrap();
    a.wait("first syncs", |a| {
        a.core.status(a.id).synced && a.core.status(second).synced
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    a.core
        .send(a.draft("ann@example.test", "pushed"))
        .await
        .unwrap();
    a.wait("pushed mail", |a| a.mail("inbox").len() == 1).await;
    let mut d = a.draft("bob@example.test", "to the other");
    d.account = second;
    a.core.send(d).await.unwrap();
    a.wait("mail in both", |a| {
        store::list(&a.core.read(), 0, "inbox").unwrap().ids.len() == 2
    })
    .await;

    // One server goes away: that account says so, the other keeps receiving.
    let ports = one.ports;
    drop(one);
    a.core.kick(a.id);
    a.wait("offline", |a| {
        a.core
            .status(a.id)
            .fail
            .is_some_and(|f| f.kind == Kind::Offline)
    })
    .await;
    let mut d = a.draft("bob@example.test", "still here");
    d.account = second;
    a.core.send(d).await.unwrap();
    a.wait("mail in the healthy account", |a| {
        store::list(&a.core.read(), second, "inbox")
            .unwrap()
            .ids
            .len()
            == 2
    })
    .await;
    assert!(a.core.status(second).fail.is_none());

    // It comes back by itself.
    let _one = server_on(ports).await;
    a.wait("recovery", |a| a.core.status(a.id).fail.is_none())
        .await;
    let all: Vec<i64> = store::list(&a.core.read(), 0, "inbox").unwrap().ids;
    a.core.act(&all, Action::Read, true).await.unwrap();
    a.core.remove_account(second).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_is_handled_as_one() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    a.core
        .send(a.draft("ann@example.test", "Plan"))
        .await
        .unwrap();
    a.core.refresh(a.id).await;
    let mut d = a.draft("ann@example.test", "Re: Plan");
    d.reply_to = Some(a.mail("inbox")[0].id);
    a.core.send(d).await.unwrap();
    a.wait("copy in Sent", |a| {
        let db = a.core.db();
        db.query_row("SELECT count(*) FROM messages m JOIN folders f ON f.id = m.folder_id WHERE f.role = 'sent'", [], |r| r.get::<_, i64>(0)).unwrap() == 2
    })
    .await;
    a.core.refresh(a.id).await;
    let inbox = a.mail("inbox");
    assert_eq!((inbox.len(), inbox[0].count, inbox[0].seen), (1, 2, false));
    a.core
        .act(&[inbox[0].id], Action::Read, true)
        .await
        .unwrap();
    assert!(a.mail("inbox")[0].seen);
    a.core
        .act(&[inbox[0].id], Action::Archive, true)
        .await
        .unwrap();
    a.wait("archived", |a| a.mail("archive").len() == 1).await;
    assert!(a.mail("inbox").is_empty(), "both messages moved");
    assert_eq!(a.mail("sent").len(), 1, "my own copies stay in Sent");
    assert_eq!(a.mail("archive")[0].count, 2);
}

#[test]
fn retries_slow_down() {
    let secs: Vec<u64> = (0..8).map(|n| backoff(n).as_secs()).collect();
    assert_eq!(secs, [5, 10, 20, 40, 80, 160, 300, 300]);
}

#[tokio::test(flavor = "multi_thread")]
async fn pop3_downloads_once_and_deletes_only_what_is_stored() {
    let mail = server().await;
    let mut s = mail.settings("ann", Tls::Implicit);
    s.protocol = Protocol::Pop3;
    s.incoming.port = mail.ports[4];
    let a = app(s.clone()).await;
    for n in 0..3 {
        a.core
            .send(a.draft("ann@example.test", &format!("p{n}")))
            .await
            .unwrap();
    }
    a.core.refresh(a.id).await;
    a.core.refresh(a.id).await;
    assert!(a.core.status(a.id).fail.is_none());
    assert_eq!(
        a.mail("inbox").len(),
        3,
        "a second look brings nothing twice"
    );
    assert_eq!(a.mail("sent").len(), 3);
    let id = |a: &App, s: &str| a.mail("inbox").iter().find(|m| m.subject == s).unwrap().id;
    let (view, _) = a.core.view(id(&a, "p0")).await.unwrap();
    assert!(view.text.unwrap().contains("\n.dot"));

    // Filing works without folders on the server, and what is deleted does not come back.
    a.core
        .act(&[id(&a, "p0")], Action::Star, false)
        .await
        .unwrap();
    a.core
        .act(&[id(&a, "p0")], Action::Archive, false)
        .await
        .unwrap();
    a.core
        .act(&[id(&a, "p1")], Action::Trash, false)
        .await
        .unwrap();
    let binned = a.mail("trash")[0].id;
    a.core.act(&[binned], Action::Erase, false).await.unwrap();
    a.core.refresh(a.id).await;
    assert_eq!(a.mail("inbox").len(), 1);
    assert!(a.mail("trash").is_empty() && a.mail("archive")[0].flagged);

    // Mail is left on the server by default: a second PC still gets all of it.
    let b = app(s.clone()).await;
    assert_eq!(b.mail("inbox").len(), 3);
    // Until told otherwise. Then the server is emptied and the PC keeps everything.
    b.core.set_leave_on_server(b.id, false).unwrap();
    b.core.refresh(b.id).await;
    assert!(
        b.core.status(b.id).fail.is_none(),
        "{:?}",
        b.core.status(b.id)
    );
    assert_eq!(b.mail("inbox").len(), 3);
    assert!(app(s).await.mail("inbox").is_empty());
}

/// Speaks just enough IMAP and SMTP for one empty mailbox, and takes only the current token.
async fn token_server(token: Arc<Mutex<&'static str>>) -> [u16; 2] {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut ports = [0; 2];
    for (at, smtp) in [(0, false), (1, true)] {
        let (listener, acceptor) = crate::tls::test_listener().await;
        ports[at] = listener.local_addr().unwrap().port();
        let token = token.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let (acceptor, token) = (acceptor.clone(), token.clone());
                tokio::spawn(async move {
                    // The SMTP client probes first and hangs up.
                    let Ok(tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let mut s = BufReader::new(tls);
                    let good = || {
                        let line = crate::login::xoauth2("ann@example.test", *lock(&token));
                        crate::login::base64(&line).to_string()
                    };
                    let hello = if smtp { "220 hi" } else { "* OK hi" };
                    let _ = s.write_all(format!("{hello}\r\n").as_bytes()).await;
                    let mut line = String::new();
                    while s.read_line(&mut line).await.unwrap_or(0) > 0 {
                        let (tag, rest) = line
                            .trim_end()
                            .split_once(' ')
                            .unwrap_or((line.trim_end(), ""));
                        let answer = if smtp {
                            match tag {
                                "EHLO" => "250-x\r\n250 AUTH XOAUTH2".to_owned(),
                                "AUTH" if rest == format!("XOAUTH2 {}", good()) => "235 ok".into(),
                                "AUTH" => "535 5.7.3 no".into(),
                                _ => "250 ok".into(),
                            }
                        } else {
                            match rest.split(' ').next().unwrap() {
                                "AUTHENTICATE" => {
                                    let _ = s.write_all(b"+ \r\n").await;
                                    let mut said = String::new();
                                    let _ = s.read_line(&mut said).await;
                                    let ok = said.trim_end() == good();
                                    format!(
                                        "{tag} {}",
                                        if ok {
                                            "OK in"
                                        } else {
                                            "NO AUTHENTICATE failed."
                                        }
                                    )
                                }
                                "CAPABILITY" => format!("* CAPABILITY IMAP4rev1\r\n{tag} OK"),
                                "LIST" => format!("* LIST () \"/\" INBOX\r\n{tag} OK done"),
                                "EXAMINE" => format!(
                                    "* 0 EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n{tag} OK done"
                                ),
                                _ => format!("{tag} OK done"),
                            }
                        };
                        let _ = s.write_all(format!("{answer}\r\n").as_bytes()).await;
                        line.clear();
                    }
                });
            }
        });
    }
    ports
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_are_renewed_silently_until_the_provider_says_no() {
    let gone = (400, r#"{"error":"invalid_grant"}"#.to_owned());
    let (mut p, asked) = endpoint(vec![grant("A2", "R2", 3600), (503, String::new()), gone]).await;
    p.id = "renewal-test".into();
    EXTRA.lock().unwrap().push(Box::leak(Box::new(p)));
    let token = Arc::new(Mutex::new("A1"));
    let ports = token_server(token.clone()).await;
    let at = |port| Server {
        host: "localhost".into(),
        port,
        tls: Tls::Implicit,
        user: "ann@example.test".into(),
    };
    let s = Settings {
        name: "Work".into(),
        from_name: String::new(),
        email: "ann@example.test".into(),
        protocol: Protocol::Imap,
        provider: Some("renewal-test".into()),
        leave_on_server: true,
        incoming: at(ports[0]),
        outgoing: at(ports[1]),
    };
    let signed_in = |access: &str, refresh: &str| Keys {
        stored: refresh.to_owned().into(),
        outgoing: None,
        access: Some(Access::for_test(access)),
    };
    creds::init().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = Engine::new(&dir.path().join("t.db"), |_| {}).unwrap();
    let id = core.add_account(s, signed_in("A1", "R1")).await.unwrap();
    let a = App {
        core,
        id,
        _dir: dir,
    };
    let secret = store::account(&a.core.db(), id).unwrap().secret;
    let kind = |a: &App| a.core.status(id).fail.map(|f| f.kind);
    a.core.refresh(id).await;
    assert_eq!(kind(&a), None);
    assert!(
        asked.lock().unwrap().is_empty(),
        "a good token is used as it is"
    );

    // The server stops taking the token early: renewed without a word, and the new key is stored.
    *lock(&token) = "A2";
    *a.core.live(id).syncing.lock().await = None;
    a.core.refresh(id).await;
    assert_eq!(kind(&a), None);
    assert!(asked.lock().unwrap()[0].contains("refresh_token=R1"));
    assert_eq!(creds::get(&secret).unwrap().unwrap().as_str(), "R2");

    // Trouble at the provider is no reason to bother the user. A refusal is.
    *lock(&token) = "A3";
    for want in [Kind::Offline, Kind::Auth] {
        *a.core.live(id).syncing.lock().await = None;
        a.core.refresh(id).await;
        assert_eq!(kind(&a), Some(want));
    }
    assert!(asked.lock().unwrap()[2].contains("refresh_token=R2"));
    a.core.change_keys(id, signed_in("A3", "R3")).await.unwrap();
    a.core.refresh(id).await;
    assert_eq!(kind(&a), None);
    assert_eq!(creds::get(&secret).unwrap().unwrap().as_str(), "R3");
}
