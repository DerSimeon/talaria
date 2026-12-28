use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls_platform_verifier::Verifier;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::ClientConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs::default_provider;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};

use crate::error::{Fail, Kind, Result};

pub const CONNECT: Duration = Duration::from_secs(15);

/// Certificates of the local test mail server. Release builds have no way to add any.
#[cfg(debug_assertions)]
pub static TEST_ROOTS: std::sync::LazyLock<std::sync::Mutex<Vec<Vec<u8>>>> =
    std::sync::LazyLock::new(|| {
        let from_env = std::env::var_os("TALARIA_TEST_CA").and_then(|p| std::fs::read(p).ok());
        std::sync::Mutex::new(from_env.into_iter().collect())
    });

pub fn extra_roots() -> Vec<Vec<u8>> {
    #[cfg(debug_assertions)]
    return TEST_ROOTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    #[cfg(not(debug_assertions))]
    Vec::new()
}

/// Certificates are checked by Windows itself, so company roots and revocations apply.
fn build() -> Result<TlsConnector> {
    let broken = |e: tokio_rustls::rustls::Error| Fail::new(Kind::Tls, e.to_string());
    let provider = Arc::new(default_provider());
    let roots = extra_roots().into_iter().map(CertificateDer::from);
    let verifier = Verifier::new_with_extra_roots(roots, provider.clone()).map_err(broken)?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(broken)?
        .dangerous() // the name of the rustls API for any custom verifier; this one checks everything
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// Built once; debug builds rebuild it because tests add roots while running.
fn connector() -> Result<TlsConnector> {
    static ONCE: OnceLock<TlsConnector> = OnceLock::new();
    match ONCE.get() {
        Some(c) if !cfg!(debug_assertions) => Ok(c.clone()),
        _ => {
            let c = build()?;
            let _ = ONCE.set(c.clone());
            Ok(c)
        }
    }
}

/// Tries every address of the host, each a moment after the last, and keeps the first that answers.
/// One after the other would hang for many seconds on networks where IPv6 is set up but broken.
pub async fn tcp(host: &str, port: u16) -> Result<TcpStream> {
    let race = async {
        let addresses = tokio::net::lookup_host((host, port)).await?;
        let tries: Vec<_> = addresses
            .enumerate()
            .map(|(n, address)| {
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_millis(200) * n as u32).await;
                    TcpStream::connect(address).await
                })
            })
            .collect();
        if tries.is_empty() {
            return Err(std::io::Error::other("the name has no address"));
        }
        futures_util::future::select_ok(tries).await.map(|(s, _)| s)
    };
    let stream = timeout(CONNECT, race)
        .await
        .map_err(|_| Fail::timeout(host))?
        .map_err(|e| Fail::network(host, &e))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

pub async fn wrap(host: &str, stream: TcpStream) -> Result<TlsStream<TcpStream>> {
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| Fail::other(format!("{host} is not a valid server name.")))?;
    timeout(CONNECT, connector()?.connect(name, stream))
        .await
        .map_err(|_| Fail::timeout(host))?
        .map_err(|e| Fail::network(host, &e))
}

/// For servers that misbehave on cue, which GreenMail cannot do.
#[cfg(test)]
pub async fn test_listener() -> (tokio::net::TcpListener, tokio_rustls::TlsAcceptor) {
    use tokio_rustls::rustls::{ServerConfig, pki_types::PrivateKeyDer};
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let der = cert.cert.der().to_vec();
    TEST_ROOTS.lock().unwrap().push(der.clone());
    let key = PrivateKeyDer::try_from(cert.signing_key.serialize_der()).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der.into()], key)
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    (listener, Arc::new(config).into())
}
