//! Finds server settings for an email address. Only the domain leaves this PC, never the address.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::oauth::{PROVIDERS, Provider as SignIn};
use crate::store::{Protocol, Server, Tls};
use crate::tls;

#[derive(Debug, PartialEq, Serialize)]
pub struct Found {
    /// At least one of the two is there.
    pub imap: Option<Server>,
    pub pop3: Option<Server>,
    pub outgoing: Server,
    /// Entry in providers.json, if this one signs in with the browser.
    pub provider: Option<String>,
    /// Passwords are refused, and Talaria does not know the provider's sign-in.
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
    let imap = pick(&p.incoming, "imap", email);
    let pop3 = pick(&p.incoming, "pop3", email);
    let (outgoing, a) = pick(&p.outgoing, "smtp", email)?;
    let (first, b) = imap.as_ref().or(pop3.as_ref())?;
    let provider = SignIn::of_host(&first.host).map(|p| p.id.clone());
    Some(Found {
        needs_oauth: provider.is_none() && (a || *b),
        provider,
        imap: imap.map(|(s, _)| s),
        pop3: pop3.map(|(s, _)| s),
        outgoing,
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

/// Company domains rarely say where their mail is, but the sign-in service knows its customers.
async fn hosted(client: &reqwest::Client, domain: &str, email: &str) -> Option<Found> {
    for p in PROVIDERS.iter() {
        let Some(check) = &p.domain_check else {
            continue;
        };
        if download(client, &check.replace("{domain}", domain))
            .await
            .is_some()
        {
            return Some(Found {
                imap: Some(p.incoming(Protocol::Imap, email)),
                pop3: Some(p.incoming(Protocol::Pop3, email)),
                outgoing: p.outgoing(email),
                provider: Some(p.id.clone()),
                needs_oauth: false,
            });
        }
    }
    None
}

/// Asks the domain itself, then Mozilla's public directory, then tries the usual names, then asks
/// the known sign-in services. A guessed server must present a certificate valid for its name.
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
    let (a, b, c, d, e, f) = tokio::join!(
        answers(at("imap"), 993),
        answers(at("mail"), 993),
        answers(at("smtp"), 465),
        answers(at("mail"), 465),
        answers(at("pop"), 995),
        answers(at("mail"), 995)
    );
    let server = |(host, port)| Server {
        host,
        port,
        tls: Tls::Implicit,
        user: email.into(),
    };
    let (imap, pop3) = (a.or(b).map(server), e.or(f).map(server));
    match c.or(d) {
        Some(out) if imap.is_some() || pop3.is_some() => Some(Found {
            imap,
            pop3,
            outgoing: server(out),
            provider: None,
            needs_oauth: false,
        }),
        _ => hosted(&client, &domain, email).await,
    }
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
        let imap = f.imap.unwrap();
        assert_eq!(
            (imap.host.as_str(), imap.user.as_str()),
            ("imap.example.test", "ann")
        );
        assert_eq!(f.pop3.unwrap().port, 995);
        assert_eq!(
            (f.outgoing.host.as_str(), f.outgoing.port, f.outgoing.tls),
            ("smtp.example.test", 587, Tls::Starttls)
        );
        assert!(!f.needs_oauth);
        assert!(read(&xml.replace(">SSL<", ">plain<"), "ann@example.test").is_none());
        let theirs = xml.replace("imap.example.test", "outlook.office365.com");
        let theirs = read(&theirs, "ann@example.test").unwrap();
        assert_eq!(theirs.provider.as_deref(), Some("microsoft"));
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
        let client = reqwest::Client::builder().https_only(true).build().unwrap();
        let (gmail, outlook, company) = tokio::join!(
            detect("x@gmail.com"),
            detect("x@outlook.com"),
            hosted(&client, "contoso.com", "x@contoso.com")
        );
        let gmail = gmail.unwrap();
        assert_eq!(
            (gmail.imap.unwrap().host.as_str(), gmail.needs_oauth),
            ("imap.gmail.com", false)
        );
        let outlook = outlook.unwrap();
        assert_eq!(outlook.provider.as_deref(), Some("microsoft"));
        assert_eq!(outlook.outgoing.host, "smtp-mail.outlook.com");
        assert_eq!(company.unwrap().outgoing.host, "smtp.office365.com");
    }
}
