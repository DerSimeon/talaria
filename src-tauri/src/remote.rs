//! Pictures that mail loads from the internet, after the user allowed it. They are fetched here and
//! not by the page: no cookies, no address of the page, and the page itself needs no network at all.

use std::sync::OnceLock;
use std::time::Duration;

const MOST: usize = 20_000_000;

/// Part of every address the page may ask for. A sender cannot know it, so mail cannot write such an
/// address itself and get around the question to the user.
pub fn token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(crate::engine::random)
}

/// What the addresses of allowed pictures start with. The hex of the real address follows.
pub fn prefix() -> String {
    format!("{}remote/{}/", crate::message::PAGES, token())
}

pub async fn picture(url: &str) -> Option<(String, Vec<u8>)> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    let make = || {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("Mozilla/5.0")
            .build()
            .ok()
    };
    let client = CLIENT.get_or_init(make).as_ref()?;
    let mut got = client.get(url).send().await.ok()?;
    let kind = got.headers().get("content-type")?.to_str().ok()?;
    let kind = kind.split(';').next()?.trim().to_ascii_lowercase();
    if !got.status().is_success() || !kind.starts_with("image/") {
        return None;
    }
    let mut body = Vec::new();
    while let Some(part) = got.chunk().await.ok()? {
        body.extend_from_slice(&part);
        if body.len() > MOST {
            return None;
        }
    }
    Some((kind, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[tokio::test]
    async fn only_pictures_come_through() {
        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut s = stream.unwrap();
                let mut buf = [0; 2000];
                let n = s.read(&mut buf).unwrap();
                let asked = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                assert!(!asked.contains("cookie:") && !asked.contains("referer:"));
                let kind = if asked.starts_with("get /pic") {
                    "image/png"
                } else {
                    "text/html"
                };
                let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 3\r\n";
                s.write_all(format!("{head}Content-Type: {kind}\r\n\r\nabc").as_bytes())
                    .unwrap();
            }
        });
        let got = picture(&format!("{at}pic")).await.unwrap();
        assert_eq!(got, ("image/png".into(), b"abc".to_vec()));
        assert!(picture(&format!("{at}page")).await.is_none());
        assert!(picture("file:///C:/Windows/win.ini").await.is_none());
    }
}
