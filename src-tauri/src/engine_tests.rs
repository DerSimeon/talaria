//! End to end against GreenMail, a real IMAP and SMTP server on this PC. Each test runs its own,
//! so tests can run side by side and one can pull the plug.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::*;
use crate::oauth::tests::{EXTRA, endpoint, grant};
use crate::store::{Draft, Tls};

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

/// Tests start together, and a port that was free for one may be handed to the next as well.
fn free_ports() -> [u16; 5] {
    static USED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut used = lock(&USED);
    [(); 5].map(|_| {
        loop {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            if !used.contains(&port) {
                used.push(port);
                return port;
            }
        }
    })
}

async fn server() -> Mail {
    for _ in 0..3 {
        // Another program may still take a port before the server does.
        if let Some(mail) = try_server(free_ports()).await {
            return mail;
        }
    }
    panic!("the mail server does not start");
}

async fn server_on(ports: [u16; 5]) -> Mail {
    let mail = try_server(ports).await;
    mail.expect("the mail server does not start")
}

/// Gives up after 40 seconds. Windows takes 2 seconds to refuse a single local connection.
async fn try_server(ports: [u16; 5]) -> Option<Mail> {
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
    let mut mail = Mail { java, ports };
    let up = async {
        for port in ports {
            while tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_err()
            {
                if mail.java.try_wait().unwrap().is_some() {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        true
    };
    let up = tokio::time::timeout(Duration::from_secs(40), up).await;
    up.unwrap_or(false).then_some(mail)
}

#[tokio::test]
async fn a_mail_server_without_its_port_is_given_up() {
    let mut ports = free_ports();
    let first = try_server(ports).await.expect("the port is free");
    ports[..3].copy_from_slice(&free_ports()[..3]);
    let start = std::time::Instant::now();
    assert!(try_server(ports).await.is_none(), "two servers on one port");
    assert!(start.elapsed() < Duration::from_secs(45));
    drop(first);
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
    /// Writes, sends without a delay and waits for the outcome.
    async fn send(&self, d: Draft) -> Result<()> {
        let id = self.write(d).await;
        self.core.dispatch(self.queue(id, 0).await, true).await
    }
    /// Saves a draft in the composer.
    async fn write(&self, d: Draft) -> i64 {
        let mut new = self.core.new_draft(d.clone(), None).await.unwrap().draft;
        (new.rich, new.html, new.body) = (d.rich, d.html, d.body);
        self.core.save_draft(&new).unwrap();
        new.id
    }
    async fn queue(&self, draft: i64, secs: u64) -> i64 {
        let delay = Duration::from_secs(secs);
        self.core.enqueue(draft, delay).await.unwrap().0
    }
    fn waiting(&self) -> Vec<(String, String)> {
        let all = store::outbox(&self.core.db()).unwrap();
        all.into_iter().map(|w| (w.state, w.subject)).collect()
    }
    fn files_on_disk(&self) -> usize {
        std::fs::read_dir(self._dir.path().join("files"))
            .unwrap()
            .count()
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
    ann.send(d).await.unwrap();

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
    assert!(!raw.to_lowercase().contains("\nbcc:"), "{raw}");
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
    bob.send(d).await.unwrap();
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
        a.send(a.draft("ann@example.test", &format!("m{n}")))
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
    a.send(a.draft("ann@example.test", "kept")).await.unwrap();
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
        a.send(a.draft("ann@example.test", "x"))
            .await
            .unwrap_err()
            .kind,
        Kind::Offline
    );
    // Nothing is lost: the message waits for a decision and can become a draft again.
    assert_eq!(a.waiting(), [("failed".into(), "x".into())]);
    let w = store::outbox(&a.core.db()).unwrap()[0].id;
    a.core.take_back(w).unwrap();
    assert_eq!(a.mail("drafts")[0].subject, "x");
    a.core.quit(Quit::Ask).await.unwrap();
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
    a.send(a.draft("ann@example.test", "pushed")).await.unwrap();
    a.wait("pushed mail", |a| a.mail("inbox").len() == 1).await;
    let mut d = a.draft("bob@example.test", "to the other");
    d.account = second;
    a.send(d).await.unwrap();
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
    a.send(d).await.unwrap();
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
    a.send(a.draft("ann@example.test", "Plan")).await.unwrap();
    a.core.refresh(a.id).await;
    let mut d = a.draft("ann@example.test", "Re: Plan");
    d.reply_to = Some(a.mail("inbox")[0].id);
    a.send(d).await.unwrap();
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
        a.send(a.draft("ann@example.test", &format!("p{n}")))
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

#[tokio::test(flavor = "multi_thread")]
async fn a_held_message_can_be_taken_back_until_it_leaves() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    let id = a.write(a.draft("ann@example.test", "undo me")).await;
    let file = a
        .core
        .attach_bytes(id, "a.txt", "text/plain", false, b"content")
        .unwrap();
    let w = a.queue(id, 60).await;
    assert_eq!(a.waiting(), [("held".into(), "undo me".into())]);
    assert!(a.mail("drafts").is_empty(), "it is in one place only");
    assert!(
        a.core.enqueue(id, Duration::ZERO).await.is_err(),
        "a second click does not send twice"
    );
    assert!(
        a.core
            .save_draft(&a.draft("x@example.test", "changed"))
            .is_err()
    );

    // Undo and the timer race: exactly one of them gets the message.
    assert_eq!(a.core.take_back(w).unwrap(), id);
    assert!(a.core.dispatch(w, true).await.is_err());
    let back = a.core.edit_draft(-id).await.unwrap();
    assert_eq!(
        (back.draft.subject.as_str(), back.files.len()),
        ("undo me", 1)
    );
    assert_eq!(back.files[0].file, file.file);

    // The other way round it is too late, and it arrives once with its file.
    let w = a.queue(id, 0).await;
    a.core.dispatch(w, true).await.unwrap();
    assert!(a.core.take_back(w).is_err());
    a.wait("copy in Sent", |a| a.mail("sent").len() == 1).await;
    a.core.refresh(a.id).await;
    let got = a.mail("inbox");
    assert_eq!((got.len(), got[0].files), (1, true));
    let raw = a.core.raw(got[0].id).await.unwrap();
    let view = message::view(&raw).unwrap();
    let (name, data) = message::attachment(&raw, view.files[0].index).unwrap();
    assert_eq!((name.as_str(), data.as_slice()), ("a.txt", &b"content"[..]));
    assert!(a.mail("drafts").is_empty() && a.waiting().is_empty());
    assert_eq!(a.files_on_disk(), 0, "nothing is left behind");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_turns_waiting_messages_into_drafts_and_sends_nothing() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    let mut ids = Vec::new();
    for (n, state) in ["held", "sending", "data", "sending"].iter().enumerate() {
        let id = a.write(a.draft("ann@example.test", &format!("c{n}"))).await;
        a.core
            .attach_bytes(id, "a.txt", "text/plain", false, b"x")
            .unwrap();
        let w = a.queue(id, 60).await;
        a.core
            .db()
            .execute(
                "UPDATE outbox SET state = ?2, doubt = ?3 WHERE id = ?1",
                params![w, state, n == 3],
            )
            .unwrap();
        ids.push(id);
    }
    let open = a.write(a.draft("", "still open")).await;

    // The same data, opened by a new process.
    let path = a._dir.path().join("t.db");
    let again = Engine::new(&path, |_| {}).unwrap();
    assert_eq!(again.restored().unwrap(), (Some(open), 2));
    let left = store::outbox(&again.db()).unwrap();
    let states: Vec<_> = left.iter().map(|w| (&*w.state, &*w.subject)).collect();
    assert_eq!(states, [("uncertain", "c2"), ("uncertain", "c3")]);
    for id in &ids[..2] {
        assert_eq!(again.edit_draft(-id).await.unwrap().files.len(), 1);
    }
    again.refresh(a.id).await;
    assert!(a.mail("inbox").is_empty(), "nothing was sent by itself");

    // It arrived after all: filed, once, and gone from the outbox.
    again.arrived(left[0].id).unwrap();
    a.wait("filed", |a| a.mail("sent").len() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn drafts_live_on_the_server_and_can_be_continued_elsewhere() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    let mut d = a.draft("bob@example.test", "Plan");
    (d.rich, d.bcc) = (true, "eve@example.test".into());
    let id = a.write(d).await;
    let png = a
        .core
        .attach_bytes(id, "p.png", "image/png", true, b"png")
        .unwrap();
    a.core
        .attach_bytes(id, "f.txt", "text/plain", false, b"file")
        .unwrap();
    let mut d = store::draft(&a.core.db(), id).unwrap();
    d.html = format!("<div><b>one</b><img src=\"{}\"></div>", png.url);
    a.core.save_draft(&d).unwrap();
    a.core.close_draft(id).unwrap();
    assert_eq!(a.mail("drafts").len(), 1, "listed at once");
    a.wait("copy on the server", |a| a.mail("drafts")[0].id > 0)
        .await;
    assert_eq!(a.files_on_disk(), 0);

    // Another PC finds everything, changes it, and there is still one draft.
    let b = app(mail.settings("ann", Tls::Implicit)).await;
    let w = b.core.edit_draft(b.mail("drafts")[0].id).await.unwrap();
    assert_eq!(
        (w.draft.bcc.as_str(), w.files.len()),
        ("eve@example.test", 2)
    );
    assert!(w.draft.html.contains("<b>one</b>"));
    let pic = w.files.iter().find(|f| f.file.inline).unwrap();
    assert!(w.draft.html.contains(&pic.url), "{}", w.draft.html);
    assert_eq!(b.core.picture(pic.file.id).unwrap().1, b"png");
    let mut d = w.draft;
    d.html = d.html.replace("one", "two");
    b.core.save_draft(&d).unwrap();
    b.core.close_draft(d.id).unwrap();
    b.wait("new copy", |b| {
        let all = b.mail("drafts");
        all.len() == 1 && all[0].id > 0 && all[0].snippet.contains("two")
    })
    .await;

    // Looking without changing anything leaves it alone; sending removes it.
    let there = b.mail("drafts")[0].id;
    let w = b.core.edit_draft(there).await.unwrap();
    b.core.close_draft(w.draft.id).unwrap();
    assert_eq!(b.mail("drafts")[0].id, there);
    let w = b.core.edit_draft(there).await.unwrap();
    let entry = b.queue(w.draft.id, 0).await;
    b.core.dispatch(entry, true).await.unwrap();
    b.wait("filed", |b| b.mail("sent").len() == 1).await;
    a.core.refresh(a.id).await;
    assert!(a.mail("drafts").is_empty() && b.mail("drafts").is_empty());

    // Discarding removes the server's copy too.
    let id = a.write(a.draft("", "gone")).await;
    a.core.close_draft(id).unwrap();
    a.wait("copy", |a| {
        a.mail("drafts").first().is_some_and(|m| m.id > 0)
    })
    .await;
    let w = a.core.edit_draft(a.mail("drafts")[0].id).await.unwrap();
    a.core.discard(w.draft.id).await.unwrap();
    b.core.refresh(b.id).await;
    assert!(a.mail("drafts").is_empty() && b.mail("drafts").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn replies_and_forwards_carry_what_they_should() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    let mut d = a.draft("ann@example.test", "Original");
    d.rich = true;
    let id = a.write(d).await;
    let png = a
        .core
        .attach_bytes(id, "p.png", "image/png", true, b"png")
        .unwrap();
    a.core
        .attach_bytes(id, "f.txt", "text/plain", false, b"file")
        .unwrap();
    let mut d = store::draft(&a.core.db(), id).unwrap();
    d.html = format!("<p>Hello<img src=\"{}\"></p>", png.url);
    a.core.save_draft(&d).unwrap();
    let entry = a.queue(id, 0).await;
    a.core.dispatch(entry, true).await.unwrap();
    a.core.refresh(a.id).await;
    let original = a.mail("inbox")[0].id;

    let sign = |name: &str, for_new, for_reply| store::Signature {
        id: 0,
        account: a.id,
        name: name.into(),
        html: format!("<b>{name}</b>"),
        for_new,
        for_reply,
    };
    for s in [sign("Old", true, true), sign("Long", true, false)] {
        store::save_signature(&mut a.core.db(), &s).unwrap();
    }
    for (forward, answers, files, name) in [(false, true, 1, "Old"), (true, true, 2, "Old")] {
        let of = QuoteOf::for_test(original, "Then:", forward);
        let d = Draft {
            account: a.id,
            answers,
            ..Draft::default()
        };
        let w = a.core.new_draft(d, Some(of)).await.unwrap();
        assert_eq!(
            w.files.len(),
            files,
            "a reply takes pictures, a forward everything"
        );
        let html = &w.draft.html;
        assert!(html.contains("Hello") && html.contains("Then:") && html.contains(name));
        let pic = w.files.iter().find(|f| f.file.inline).unwrap();
        assert!(html.contains(&pic.url), "{html}");
        a.core.discard(w.draft.id).await.unwrap();
    }
    let w = a.core.new_draft(a.draft("", ""), None).await.unwrap();
    assert!(w.draft.html.contains("Long") && !w.draft.html.contains("Old"));
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_sends_or_keeps_what_is_waiting() {
    let mail = server().await;
    let a = app(mail.settings("ann", Tls::Implicit)).await;
    let id = a.write(a.draft("ann@example.test", "keep")).await;
    a.queue(id, 60).await;
    let left = a.core.quit(Quit::Ask).await.unwrap();
    assert_eq!((left.held, left.going), (1, 0));
    a.core.quit(Quit::Keep).await.unwrap();
    assert_eq!(a.core.restored().unwrap().1, 0);
    a.queue(id, 60).await;
    let left = a.core.quit(Quit::Send).await.unwrap();
    assert_eq!(left, Left::default());
    a.core.refresh(a.id).await;
    assert_eq!(a.mail("inbox").len(), 1);
}

#[test]
fn attachments_have_limits_and_leave_nothing_behind() {
    creds::init().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = Engine::new(&dir.path().join("t.db"), |_| {}).unwrap();
    let at = || Server {
        host: "h".into(),
        port: 1,
        tls: Tls::Implicit,
        user: "u".into(),
    };
    let s = Settings {
        name: "A".into(),
        from_name: String::new(),
        email: "a@example.test".into(),
        protocol: Protocol::Imap,
        provider: None,
        leave_on_server: true,
        incoming: at(),
        outgoing: at(),
    };
    let account = store::add_account(&core.db(), &s, "none").unwrap();
    let mut d = Draft {
        account,
        ..Draft::default()
    };
    store::add_draft(&core.db(), &mut d, true, None).unwrap();
    let big = dir.path().join("big.bin");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(100_000_001)
        .unwrap();
    assert!(core.attach_path(d.id, &big, false).is_err());
    assert!(
        core.attach_path(d.id, dir.path(), false).is_err(),
        "a folder"
    );
    assert!(
        core.attach_bytes(d.id, "x", "text/html", true, b"x")
            .is_err()
    );
    let odd = core
        .attach_bytes(d.id, "..\\..\\a.txt", "text/plain", false, b"x")
        .unwrap();
    assert_eq!(odd.file.name, "a.txt");
    assert!(
        core.picture(odd.file.id).is_none(),
        "only pictures are served"
    );
    assert_eq!(core.files_of(d.id).unwrap().len(), 1);
    core.detach(d.id, odd.file.id).unwrap();
    assert_eq!(
        std::fs::read_dir(dir.path().join("files")).unwrap().count(),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_new_mail_is_announced() {
    creds::init().unwrap();
    let mail = server().await;
    let sender = app(mail.settings("bob", Tls::Implicit)).await;
    let write = |s: &str| sender.draft("ann@example.test", s);
    sender.send(write("before")).await.unwrap();
    for pop in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let heard: Arc<std::sync::Mutex<Vec<usize>>> = Arc::default();
        let ears = heard.clone();
        let core = Engine::new(&dir.path().join("t.db"), move |e| {
            if let Event::Arrived { ids } = e {
                ears.lock().unwrap().push(ids.len());
            }
        })
        .unwrap();
        let mut settings = mail.settings("ann", Tls::Implicit);
        if pop {
            settings.protocol = Protocol::Pop3;
            settings.incoming.port = mail.ports[4];
        }
        let id = core.add_account(settings, secret()).await.unwrap();
        core.refresh(id).await;
        assert!(heard.lock().unwrap().is_empty(), "old mail is no news");
        sender.send(write("one")).await.unwrap();
        sender.send(write("two")).await.unwrap();
        core.refresh(id).await;
        core.refresh(id).await;
        assert_eq!(*heard.lock().unwrap(), [2], "once, pop3: {pop}");
        core.remove_account(id).unwrap();
    }
}
