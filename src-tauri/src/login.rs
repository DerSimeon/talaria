//! What proves to a mail server who the user is.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use zeroize::Zeroizing;

use crate::error::{Fail, Kind};
use crate::oauth::Access;

/// Everything an account signs in with.
pub struct Keys {
    /// The password, or the refresh token of a browser sign-in.
    pub stored: Zeroizing<String>,
    /// Only when the outgoing server wants another password.
    pub outgoing: Option<Zeroizing<String>>,
    pub access: Option<Access>,
}

impl Keys {
    pub fn password(p: &str) -> Self {
        Keys {
            stored: p.to_owned().into(),
            outgoing: None,
            access: None,
        }
    }

    /// For the incoming and the outgoing server.
    pub fn logins(&self) -> (Login, Login) {
        if let Some(a) = &self.access {
            let token = Login::Token(a.token.clone());
            return (token.clone(), token);
        }
        let out = self.outgoing.as_ref().unwrap_or(&self.stored);
        (
            Login::Password(self.stored.clone()),
            Login::Password(out.clone()),
        )
    }
}

#[derive(Clone)]
pub enum Login {
    Password(Zeroizing<String>),
    /// A short-lived OAuth access token.
    Token(Zeroizing<String>),
}

impl Login {
    pub fn secret(&self) -> &str {
        match self {
            Login::Password(s) | Login::Token(s) => s,
        }
    }

    pub fn is_token(&self) -> bool {
        matches!(self, Login::Token(_))
    }

    /// Servers often explain what to do ("application-specific password required"), so their words
    /// are kept, unless they echo the secret.
    pub fn refused(&self, host: &str, text: &str) -> Fail {
        let secret = self.secret();
        let said = if text.trim().is_empty() || (!secret.is_empty() && text.contains(secret)) {
            String::new()
        } else {
            format!(" It said: {}", text.trim())
        };
        let what = match self {
            Login::Password(_) => "refused the user name or password.",
            Login::Token(_) => {
                "refused the sign-in. Sign in with the address of this account, and check that the \
                 provider allows other mail apps for it."
            }
        };
        Fail::new(Kind::Auth, format!("{host} {what}{said}"))
    }
}

/// The SASL XOAUTH2 message, before base64.
pub fn xoauth2(user: &str, token: &str) -> String {
    format!("user={user}\x01auth=Bearer {token}\x01\x01")
}

pub fn base64(text: &str) -> Zeroizing<String> {
    Zeroizing::new(STANDARD.encode(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xoauth2_matches_the_example_in_microsofts_documentation() {
        let line = base64(&xoauth2(
            "test@contoso.onmicrosoft.com",
            "EwBAAl3BAAUFFpUAo7J3Ve0bjLBWZWCclRC3EoAA",
        ));
        assert_eq!(
            *line,
            "dXNlcj10ZXN0QGNvbnRvc28ub25taWNyb3NvZnQuY29tAWF1dGg9QmVhcmVyIEV3QkFBbDNCQUFVRkZwVUFvN0ozVmUwYmpMQldaV0NjbFJDM0VvQUEBAQ=="
        );
    }

    #[test]
    fn an_echoed_secret_is_not_repeated() {
        let l = Login::Password("hunter2".to_owned().into());
        assert!(
            !l.refused("h", "LOGIN a hunter2 failed")
                .message
                .contains("hunter2")
        );
        assert!(
            l.refused("h", "app password required")
                .message
                .contains("app password")
        );
    }
}
