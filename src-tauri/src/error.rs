use serde::Serialize;

/// What went wrong, sorted by what the user can do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The server refused the user name or password.
    Auth,
    /// No connection, or it dropped.
    Offline,
    /// The connection could not be encrypted, or the certificate is not trusted.
    Tls,
    /// The message may or may not have been delivered.
    Uncertain,
    Other,
}

#[derive(Clone, Debug, Serialize)]
pub struct Fail {
    pub kind: Kind,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, Fail>;

impl Fail {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        Fail {
            kind,
            message: message.into(),
        }
    }
    pub fn other(message: impl Into<String>) -> Self {
        Fail::new(Kind::Other, message)
    }
    pub fn timeout(host: &str) -> Self {
        Fail::new(Kind::Offline, format!("{host} did not answer in time."))
    }
    /// For errors from a socket or TLS handshake.
    pub fn network(host: &str, e: &(dyn std::error::Error + 'static)) -> Self {
        // ponytail: rustls hides certificate errors inside io::Error at varying depth, so this reads the text.
        let mut next = Some(e);
        while let Some(e) = next {
            let text = e.to_string();
            if text.contains("certificate") || text.contains("UnknownIssuer") {
                return Fail::new(
                    Kind::Tls,
                    format!(
                        "The certificate of {host} is not trusted, so Talaria did not connect. ({text})"
                    ),
                );
            }
            next = e.source();
        }
        // The system's own text is left out: it is technical and in the language of Windows.
        Fail::new(
            Kind::Offline,
            format!("No connection to {host}. Check the internet connection and the server name."),
        )
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        Fail::other(format!("Local database: {e}"))
    }
}

impl From<keyring_core::Error> for Fail {
    // Some variants carry the stored bytes, so the error itself is never printed.
    fn from(e: keyring_core::Error) -> Self {
        Fail::other(match e {
            keyring_core::Error::TooLong(..) => "The password is too long to store.",
            _ => "Windows Credential Manager could not be used.",
        })
    }
}
