//! Sign-in in the system browser: OAuth 2.0 authorization code with PKCE and a loopback redirect
//! (RFC 8252). What differs between providers is data, see providers.json.

use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use oauth2::basic::{BasicClient, BasicErrorResponseType, BasicTokenResponse};
use oauth2::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, CsrfToken, HttpRequest, HttpResponse,
    PkceCodeChallenge, RedirectUrl, RefreshToken, RequestTokenError, Scope, TokenResponse,
    TokenUrl,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::error::{Fail, Kind, Result};
use crate::store::{Protocol, Server, Tls};

/// How long the browser may take. Long enough for a password reset on the way.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Deserialize)]
struct Place {
    host: String,
    port: u16,
    tls: Tls,
}

#[derive(Clone, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// Names the app to the provider. Not a secret.
    client_id: String,
    authorize_url: String,
    token_url: String,
    scopes: Vec<String>,
    /// Answers with success if the provider knows the domain.
    pub domain_check: Option<String>,
    hosts: Vec<String>,
    imap: Place,
    pop3: Place,
    smtp: Place,
}

/// Compiled in: a release cannot be pointed at another sign-in page.
pub static PROVIDERS: LazyLock<Vec<Provider>> = LazyLock::new(|| {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("TALARIA_PROVIDERS") {
        let text = std::fs::read_to_string(p).expect("TALARIA_PROVIDERS is readable");
        return serde_json::from_str(&text).expect("TALARIA_PROVIDERS is valid");
    }
    serde_json::from_str(include_str!("../providers.json")).expect("providers.json is valid")
});

pub fn provider(id: &str) -> Result<&'static Provider> {
    #[cfg(test)]
    if let Some(p) = tests::EXTRA.lock().unwrap().iter().find(|p| p.id == id) {
        return Ok(p);
    }
    PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Fail::other("This sign-in service is not known to this version of Talaria."))
}

#[derive(Serialize)]
pub struct Offer {
    id: &'static str,
    name: &'static str,
    /// This build has an app ID for it.
    ready: bool,
}

pub fn offers() -> Vec<Offer> {
    let offer = |p: &'static Provider| Offer {
        id: &p.id,
        name: &p.name,
        ready: !p.client_id.is_empty(),
    };
    PROVIDERS.iter().map(offer).collect()
}

impl Provider {
    pub fn of_host(host: &str) -> Option<&'static Provider> {
        PROVIDERS
            .iter()
            .find(|p| p.hosts.iter().any(|h| h.eq_ignore_ascii_case(host)))
    }

    pub fn incoming(&self, protocol: Protocol, user: &str) -> Server {
        let place = match protocol {
            Protocol::Imap => &self.imap,
            Protocol::Pop3 => &self.pop3,
        };
        place.server(user)
    }

    pub fn outgoing(&self, user: &str) -> Server {
        self.smtp.server(user)
    }
}

impl Place {
    fn server(&self, user: &str) -> Server {
        Server {
            host: self.host.clone(),
            port: self.port,
            tls: self.tls,
            user: user.to_owned(),
        }
    }
}

/// Lives in memory only. What is stored is the refresh token.
#[derive(Clone)]
pub struct Access {
    pub token: Zeroizing<String>,
    until: SystemTime,
}

impl Access {
    #[cfg(test)]
    pub fn for_test(token: &str) -> Self {
        Access {
            token: token.to_owned().into(),
            until: SystemTime::now() + Duration::from_secs(3600),
        }
    }

    /// Wall clock, so that time asleep counts.
    pub fn fresh(&self) -> bool {
        SystemTime::now() + Duration::from_secs(120) < self.until
    }
}

pub struct Tokens {
    pub access: Access,
    /// Providers may keep the old one valid and send none.
    pub refresh: Option<Zeroizing<String>>,
}

impl From<BasicTokenResponse> for Tokens {
    fn from(t: BasicTokenResponse) -> Self {
        let life = t.expires_in().unwrap_or(Duration::from_secs(3600));
        Tokens {
            access: Access {
                token: t.access_token().secret().clone().into(),
                until: SystemTime::now() + life,
            },
            refresh: t.refresh_token().map(|r| r.secret().clone().into()),
        }
    }
}

#[derive(Debug)]
struct Broken;
impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no usable answer")
    }
}
impl std::error::Error for Broken {}

async fn http(request: HttpRequest) -> std::result::Result<HttpResponse, Broken> {
    let run = async {
        let client = reqwest::Client::builder()
            .https_only(!cfg!(debug_assertions)) // tests use a server on this PC
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .ok()?;
        let mut got = client.execute(request.try_into().ok()?).await.ok()?;
        // Trouble on their side is a reason to try later, never to sign in again.
        if got.status().is_server_error() || got.status().as_u16() == 429 {
            return None;
        }
        let status = got.status();
        let mut body = Vec::new();
        while let Some(chunk) = got.chunk().await.ok()? {
            body.extend_from_slice(&chunk);
            if body.len() > 256 * 1024 {
                return None;
            }
        }
        oauth2::http::Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .body(body)
            .ok()
    };
    run.await.ok_or(Broken)
}

type Trouble = RequestTokenError<Broken, oauth2::basic::BasicErrorResponse>;

fn fail(p: &Provider, e: Trouble) -> Fail {
    let name = &p.name;
    let RequestTokenError::ServerResponse(r) = e else {
        // The answer itself may hold a token, so it is not repeated.
        return Fail::new(
            Kind::Offline,
            format!("{name} could not be reached for the sign-in. Talaria tries again."),
        );
    };
    let code = r.error().to_string();
    let said = explain(r.error_description().map_or("", |d| d.as_str()));
    match r.error() {
        BasicErrorResponseType::InvalidClient | BasicErrorResponseType::UnauthorizedClient => {
            Fail::other(format!(
                "{name} does not accept Talaria’s app registration.{said}"
            ))
        }
        BasicErrorResponseType::Extension(c)
            if c == "temporarily_unavailable" || c == "server_error" =>
        {
            Fail::new(
                Kind::Offline,
                format!("{name} is not available right now. Talaria tries again."),
            )
        }
        _ => Fail::new(
            Kind::Auth,
            format!("{name} wants you to sign in again ({code}).{said}"),
        ),
    }
}

/// The first line of the provider's explanation. The rest is trace numbers.
fn explain(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    let line = line.split(" Trace ID:").next().unwrap_or("");
    if line.is_empty() {
        String::new()
    } else {
        format!(" It said: {}", line.chars().take(300).collect::<String>())
    }
}

/// Gets a new access token without the user.
pub async fn renew(p: &Provider, refresh: &str) -> Result<Tokens> {
    let broken = |e: oauth2::url::ParseError| Fail::other(e.to_string());
    BasicClient::new(ClientId::new(p.client_id.clone()))
        .set_auth_type(AuthType::RequestBody)
        .set_token_uri(TokenUrl::new(p.token_url.clone()).map_err(broken)?)
        .exchange_refresh_token(&RefreshToken::new(refresh.to_owned()))
        .request_async(&http)
        .await
        .map(Tokens::from)
        .map_err(|e| fail(p, e))
}

/// Opens the sign-in page with `open` and waits until the browser comes back.
pub async fn sign_in(p: &Provider, email: &str, open: impl FnOnce(&str)) -> Result<Tokens> {
    if p.client_id.is_empty() {
        return Err(Fail::other(format!(
            "This build of Talaria has no app ID for {}. See docs/microsoft-sign-in.md.",
            p.name
        )));
    }
    let closed = |_| Fail::other("Talaria could not listen for the answer of the browser.");
    let v4 = TcpListener::bind("127.0.0.1:0").await.map_err(closed)?;
    let port = v4.local_addr().map_err(closed)?.port();
    // Browsers may try localhost over IPv6 first. Without IPv6 on this PC there is nothing to hold.
    let v6 = TcpListener::bind(("::1", port)).await.ok();
    let broken = |e: oauth2::url::ParseError| Fail::other(e.to_string());
    let client = BasicClient::new(ClientId::new(p.client_id.clone()))
        .set_auth_type(AuthType::RequestBody)
        .set_auth_uri(AuthUrl::new(p.authorize_url.clone()).map_err(broken)?)
        .set_token_uri(TokenUrl::new(p.token_url.clone()).map_err(broken)?)
        .set_redirect_uri(RedirectUrl::new(format!("http://localhost:{port}")).map_err(broken)?);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state) = client
        .authorize_url(CsrfToken::new_random)
        .add_scopes(p.scopes.iter().cloned().map(Scope::new))
        .set_pkce_challenge(challenge)
        .add_extra_param("login_hint", email)
        .url();
    open(url.as_str());
    let code = timeout(PATIENCE, wait_for_browser(v4, v6, state.secret()))
        .await
        .map_err(|_| Fail::other("The sign-in in the browser was not finished in time."))?
        .map_err(|code| match code.as_str() {
            "access_denied" => Fail::other("The sign-in was cancelled in the browser."),
            _ => Fail::other(format!("{} refused the sign-in ({code}).", p.name)),
        })?;
    client
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(verifier)
        .request_async(&http)
        .await
        .map(Tokens::from)
        .map_err(|e| match fail(p, e) {
            f if f.kind == Kind::Offline => Fail::new(
                Kind::Offline,
                format!("{} could not be reached. Try again.", p.name),
            ),
            f => f,
        })
}

type Outcome = std::result::Result<String, String>;

/// Serves the one page the browser lands on. Only a request that carries our `state` counts:
/// anything else on this PC may knock on this port too.
async fn wait_for_browser(v4: TcpListener, v6: Option<TcpListener>, state: &str) -> Outcome {
    let (tx, mut rx) = mpsc::channel(1);
    loop {
        let six = async {
            match &v6 {
                Some(l) => l.accept().await,
                None => std::future::pending().await,
            }
        };
        let accepted = tokio::select! {
            Some(out) = rx.recv() => return out,
            got = v4.accept() => got,
            got = six => got,
        };
        let Ok((stream, _)) = accepted else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        // Each on its own: browsers open spare connections that stay silent.
        let (tx, state) = (tx.clone(), state.to_owned());
        tokio::spawn(async move {
            let done = timeout(Duration::from_secs(10), serve(stream, &state)).await;
            if let Ok(Some(out)) = done {
                let _ = tx.send(out).await;
            }
        });
    }
}

async fn serve(mut s: TcpStream, state: &str) -> Option<Outcome> {
    let mut head = Vec::new();
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        if head.len() > 32 * 1024 || s.read_buf(&mut head).await.ok()? == 0 {
            return None;
        }
    }
    let out = std::str::from_utf8(&head)
        .ok()
        .and_then(|h| outcome(h.lines().next()?, state));
    let (status, text) = match &out {
        Some(Ok(_)) => ("200 OK", "Go back to Talaria. You can close this tab."),
        Some(Err(_)) => (
            "200 OK",
            "The sign-in was not completed. Go back to Talaria to try again.",
        ),
        None => ("404 Not Found", "Nothing here."),
    };
    let page = format!(
        "<!doctype html><html lang=en><meta charset=utf-8><title>Talaria</title>\
         <style>:root{{color-scheme:light dark}}body{{display:grid;place-content:center;height:90vh;margin:0;font:18px system-ui}}</style><p>{text}"
    );
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = s.write_all(answer.as_bytes()).await;
    let _ = s.shutdown().await;
    out
}

/// Reads "GET /?code=..&state=.. HTTP/1.1".
fn outcome(line: &str, state: &str) -> Option<Outcome> {
    let target = line.strip_prefix("GET ")?.split(' ').next()?;
    let url = oauth2::url::Url::parse("http://localhost")
        .ok()?
        .join(target)
        .ok()?;
    let get = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if get("state")? != state {
        return None;
    }
    if let Some(code) = get("code") {
        return Some(Ok(code));
    }
    let plain = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    Some(Err(get("error")?.chars().filter(plain).take(60).collect()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    pub static EXTRA: Mutex<Vec<&'static Provider>> = Mutex::new(Vec::new());

    /// A token endpoint that answers from a list and records the forms it was sent.
    pub async fn endpoint(answers: Vec<(u16, String)>) -> (Provider, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            for (status, body) in answers {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut got = Vec::new();
                loop {
                    s.read_buf(&mut got).await.unwrap();
                    let text = String::from_utf8_lossy(&got).to_lowercase();
                    let Some((head, form)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let size = head.split("content-length: ").nth(1).unwrap();
                    if form.len() >= size.lines().next().unwrap().parse().unwrap() {
                        break;
                    }
                }
                let text = String::from_utf8(got).unwrap();
                log.lock()
                    .unwrap()
                    .push(text.split_once("\r\n\r\n").unwrap().1.to_owned());
                let head = format!(
                    "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                s.write_all((head + &body).as_bytes()).await.unwrap();
            }
        });
        let mut p: Provider =
            serde_json::from_str::<Vec<Provider>>(include_str!("../providers.json"))
                .unwrap()
                .remove(0);
        p.client_id = "app".into();
        p.token_url = format!("{at}/token");
        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
        (p, asked)
    }

    pub fn grant(access: &str, refresh: &str, secs: u32) -> (u16, String) {
        let body = format!(
            r#"{{"token_type":"Bearer","access_token":"{access}","refresh_token":"{refresh}","expires_in":{secs},"scope":"x"}}"#
        );
        (200, body)
    }

    #[tokio::test]
    async fn sign_in_proves_itself_with_pkce_and_ignores_strangers() {
        let (p, asked) = endpoint(vec![grant("A", "R", 3600)]).await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let browser = tokio::spawn(async move {
            let url: String = rx.await.unwrap();
            let url = oauth2::url::Url::parse(&url).unwrap();
            let q = |n: &str| {
                url.query_pairs()
                    .find(|(k, _)| k == n)
                    .unwrap()
                    .1
                    .into_owned()
            };
            assert_eq!(q("code_challenge_method"), "S256");
            assert_eq!(q("login_hint"), "ann@example.test");
            assert!(q("scope").contains("offline_access"));
            assert!(!url.as_str().contains("client_secret"));
            let back = q("redirect_uri");
            assert!(back.starts_with("http://localhost:"), "{back}");
            let port = back.rsplit(':').next().unwrap().parse::<u16>().unwrap();
            let _silent = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            for (query, status) in [
                ("?code=evil&state=wrong".to_owned(), "404"),
                ("favicon.ico".to_owned(), "404"),
                (format!("?code=good&state={}", q("state")), "200"),
            ] {
                let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                s.write_all(format!("GET /{query} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                    .await
                    .unwrap();
                let mut got = String::new();
                s.read_to_string(&mut got).await.unwrap();
                assert!(got.starts_with(&format!("HTTP/1.1 {status}")), "{got}");
            }
            q("code_challenge")
        });
        let t = sign_in(&p, "ann@example.test", |url| {
            tx.send(url.to_owned()).unwrap();
        })
        .await
        .unwrap();
        assert_eq!((t.access.token.as_str(), t.access.fresh()), ("A", true));
        assert_eq!(t.refresh.unwrap().as_str(), "R");
        let challenge = browser.await.unwrap();
        let form = asked.lock().unwrap().remove(0);
        assert!(
            form.contains("code=good") && form.contains("client_id=app"),
            "{form}"
        );
        let verifier = form
            .split('&')
            .find_map(|f| f.strip_prefix("code_verifier="))
            .unwrap();
        let same = PkceCodeChallenge::from_code_verifier_sha256(&oauth2::PkceCodeVerifier::new(
            verifier.to_owned(),
        ));
        assert_eq!(same.as_str(), challenge);
    }

    #[test]
    fn a_refusal_in_the_browser_is_reported() {
        let no = outcome("GET /?error=access_denied&state=s HTTP/1.1", "s");
        assert_eq!(no, Some(Err("access_denied".into())));
        assert_eq!(outcome("GET /?error=x&state=t HTTP/1.1", "s"), None);
        assert_eq!(outcome("POST /?code=x&state=s HTTP/1.1", "s"), None);
    }

    #[tokio::test]
    async fn only_a_real_refusal_asks_for_a_new_sign_in() {
        let gone = r#"{"error":"invalid_grant","error_description":"AADSTS70008: The refresh token has expired. Trace ID: 1"}"#;
        let app = r#"{"error":"unauthorized_client","error_description":"AADSTS700016: no app"}"#;
        let (p, _) = endpoint(vec![
            (400, gone.into()),
            (503, "<html>busy</html>".into()),
            (200, "secret garbage".into()),
            (400, app.into()),
        ])
        .await;
        let mut got = Vec::new();
        for _ in 0..4 {
            got.push(renew(&p, "R").await.err().unwrap());
        }
        let kinds: Vec<Kind> = got.iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Auth, Kind::Offline, Kind::Offline, Kind::Other]
        );
        assert!(got[0].message.ends_with("has expired."), "{:?}", got[0]);
        assert!(!got[2].message.contains("garbage"));
    }
}
