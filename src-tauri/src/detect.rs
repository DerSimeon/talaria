//! Finds server settings for an email address. Only the domain leaves this PC, never the address.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::store::{Server, Tls};
use crate::tls;

#[derive(Debug, PartialEq, Serialize)]
pub struct Found {
    pub incoming: Server,
    pub outgoing: Server,
    /// The provider wants a browser sign-in and refuses passwords.
    pub needs_oauth: bool,
}

#[derive(Deserialize)]
struct Config {
    #[serde(rename = "emailProvider")]
    provider: Provider,
}

#[derive(Deserialize)]
struct Provider {
    #[serde(rename = "incomingServer", default)]
    incoming: Vec<Entry>,
    #[serde(rename = "outgoingServer", default)]
    outgoing: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "@type")]
    kind: String,
    hostname: String,
    port: u16,
    #[serde(rename = "socketType")]
    socket: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    authentication: Vec<String>,
}

/// Unencrypted servers are skipped, whatever the file recommends.
fn pick(entries: &[Entry], kind: &str, email: &str) -> Option<(Server, bool)> {
    let (local, domain) = email.rsplit_once('@')?;
    entries.iter().filter(|e| e.kind == kind).find_map(|e| {
        let tls = match e.socket.as_str() {
            "SSL" => Tls::Implicit,
            "STARTTLS" => Tls::Starttls,
            _ => return None,
        };
        let fill = |s: &str| {
            s.replace("%EMAILADDRESS%", email)
                .replace("%EMAILLOCALPART%", local)
                .replace("%EMAILDOMAIN%", domain)
        };
        let user = if e.username.is_empty() {
            email.to_owned()
        } else {
            fill(&e.username)
        };
        let oauth = !e.authentication.is_empty() && e.authentication.iter().all(|a| a == "OAuth2");
        Some((
            Server {
                host: fill(&e.hostname),
                port: e.port,
                tls,
                user,
            },
            oauth,
        ))
    })
}

fn read(xml: &str, email: &str) -> Option<Found> {
    let p = quick_xml::de::from_str::<Config>(xml).ok()?.provider;
    let (incoming, a) = pick(&p.incoming, "imap", email)?;
    let (outgoing, b) = pick(&p.outgoing, "smtp", email)?;
    // Microsoft's published entry still lists passwords, which its servers have stopped accepting.
    let microsoft = [".office365.com", ".outlook.com"]
        .iter()
        .any(|h| incoming.host.ends_with(h));
    Some(Found {
        incoming,
        outgoing,
        needs_oauth: a || b || microsoft,
    })
}

async fn download(client: &reqwest::Client, url: &str) -> Option<String> {
    let mut answer = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = answer.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > 256 * 1024 {
            return None;
        }
    }
    String::from_utf8(body).ok()
}

fn domain_of(email: &str) -> Option<String> {
    let domain = email.rsplit_once('@')?.1.to_ascii_lowercase();
    let fine = domain.contains('.')
        && !domain.starts_with(['.', '-'])
        && domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    fine.then_some(domain)
}

async fn answers(host: String, port: u16) -> Option<(String, u16)> {
    let try_it = async { tls::wrap(&host, tls::tcp(&host, port).await?).await };
    match tokio::time::timeout(Duration::from_secs(6), try_it).await {
        Ok(Ok(_)) => Some((host, port)),
        _ => None,
    }
}

/// Asks the domain itself, then Mozilla's public directory, then tries the usual names. A guessed
/// server must present a certificate valid for its name.
pub async fn detect(email: &str) -> Option<Found> {
    let domain = domain_of(email)?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let own = format!("https://autoconfig.{domain}/mail/config-v1.1.xml");
    let directory = format!("https://autoconfig.thunderbird.net/v1.1/{domain}");
    let (own, directory) = tokio::join!(download(&client, &own), download(&client, &directory));
    if let Some(found) = [own, directory]
        .into_iter()
        .flatten()
        .find_map(|xml| read(&xml, email))
    {
        return Some(found);
    }
    let at = |prefix: &str| format!("{prefix}.{domain}");
    let (a, b, c, d) = tokio::join!(
        answers(at("imap"), 993),
        answers(at("mail"), 993),
        answers(at("smtp"), 465),
        answers(at("mail"), 465)
    );
    let server = |(host, port)| Server {
        host,
        port,
        tls: Tls::Implicit,
        user: email.into(),
    };
    Some(Found {
        incoming: server(a.or(b)?),
        outgoing: server(c.or(d)?),
        needs_oauth: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_files_are_read_and_plaintext_is_skipped() {
        let xml = r#"<?xml version="1.0"?><clientConfig version="1.1"><emailProvider id="x"><domain>example.test</domain>
            <incomingServer type="pop3"><hostname>pop.example.test</hostname><port>995</port><socketType>SSL</socketType></incomingServer>
            <incomingServer type="imap"><hostname>old.example.test</hostname><port>143</port><socketType>plain</socketType></incomingServer>
            <outgoingServer type="smtp"><hostname>smtp.%EMAILDOMAIN%</hostname><port>587</port><socketType>STARTTLS</socketType><username>%EMAILADDRESS%</username><authentication>password-cleartext</authentication></outgoingServer>
            <incomingServer type="imap"><hostname>imap.example.test</hostname><port>993</port><socketType>SSL</socketType><username>%EMAILLOCALPART%</username><authentication>OAuth2</authentication><authentication>password-cleartext</authentication></incomingServer>
            <documentation url="x"><descr>y</descr></documentation></emailProvider></clientConfig>"#;
        let f = read(xml, "ann@example.test").unwrap();
        assert_eq!(
            (f.incoming.host.as_str(), f.incoming.user.as_str()),
            ("imap.example.test", "ann")
        );
        assert_eq!(
            (f.outgoing.host.as_str(), f.outgoing.port, f.outgoing.tls),
            ("smtp.example.test", 587, Tls::Starttls)
        );
        assert!(!f.needs_oauth);
        assert!(read(&xml.replace(">SSL<", ">plain<"), "ann@example.test").is_none());
        assert!(
            read(
                &xml.replace(
                    "<authentication>password-cleartext</authentication></incomingServer>",
                    "</incomingServer>"
                ),
                "ann@example.test"
            )
            .unwrap()
            .needs_oauth
        );
        assert!(read("<html>not found</html>", "ann@example.test").is_none());
    }

    #[test]
    fn a_domain_cannot_change_the_address_that_is_asked() {
        assert_eq!(domain_of("a@Example.test").as_deref(), Some("example.test"));
        for bad in [
            "a@e.test/x",
            "a@e.test:1",
            "a@localhost",
            "a@-e.test",
            "a",
            "a@e.test?x",
        ] {
            assert!(domain_of(bad).is_none(), "{bad}");
        }
    }

    /// Needs the internet, so only on request: cargo test live -- --ignored
    #[tokio::test]
    #[ignore]
    async fn live_lookup() {
        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
        let (gmail, outlook) = tokio::join!(detect("x@gmail.com"), detect("x@outlook.com"));
        let gmail = gmail.unwrap();
        assert_eq!(
            (gmail.incoming.host.as_str(), gmail.needs_oauth),
            ("imap.gmail.com", false)
        );
        assert!(outlook.unwrap().needs_oauth);
    }
}
