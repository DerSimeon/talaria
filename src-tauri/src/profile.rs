//! Apple configuration profiles (.mobileconfig). The file is untrusted and holds passwords: nothing
//! in it is ever logged or quoted in an error, and passwords never reach the interface.

use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;

use cryptographic_message_syntax::{CmsError, SignedData, asn1::rfc5652};
use plist::stream::{DepthLimited, Reader};
use plist::{Dictionary, Value};
use rustls_platform_verifier::Verifier;
use serde::Serialize;
use tokio_rustls::rustls::client::danger::ServerCertVerifier;
use tokio_rustls::rustls::crypto::aws_lc_rs::default_provider;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use zeroize::Zeroizing;

use crate::error::{Fail, Result};
use crate::oauth::Provider;
use crate::store::{Protocol, Server, Settings, Tls};

const LARGEST: u64 = 5_000_000;
const DEEPEST: u32 = 32;
/// A small binary plist can describe an enormous one by naming the same part again and again.
const MOST_PARTS: usize = 200_000;
const MOST_ACCOUNTS: usize = 100;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Signature {
    Unsigned,
    /// Unchanged since it was signed, and the certificate is one Windows trusts for this name.
    Trusted {
        signer: String,
    },
    /// Unchanged since it was signed, but anyone could have made this certificate.
    Unknown {
        signer: String,
    },
    /// Signed in a way Talaria cannot check.
    Unchecked,
    /// Changed after it was signed.
    Broken,
}

/// One account of the profile, with its passwords. Never serialized.
pub struct Found {
    pub settings: Settings,
    pub incoming: Option<Zeroizing<String>>,
    pub outgoing: Option<Zeroizing<String>>,
    /// The profile wants one password for both servers.
    pub same: bool,
    pub note: Option<&'static str>,
}

pub struct Profile {
    pub name: String,
    pub organization: String,
    pub signature: Signature,
    pub accounts: Vec<Found>,
}

/// What the interface shows.
#[derive(Clone, Serialize)]
pub struct Preview {
    name: String,
    organization: String,
    signature: Signature,
    accounts: Vec<Shown>,
}

#[derive(Clone, Serialize)]
struct Shown {
    #[serde(flatten)]
    settings: Settings,
    has_incoming: bool,
    has_outgoing: bool,
    /// The outgoing server takes the password of the incoming one, or none at all.
    one_password: bool,
    note: Option<&'static str>,
}

impl Profile {
    pub fn preview(&self) -> Preview {
        let show = |f: &Found| Shown {
            settings: f.settings.clone(),
            has_incoming: f.incoming.is_some(),
            has_outgoing: f.outgoing.is_some(),
            one_password: f.same || f.settings.outgoing.user.is_empty(),
            note: f.note,
        };
        Preview {
            name: self.name.clone(),
            organization: self.organization.clone(),
            signature: self.signature.clone(),
            accounts: self.accounts.iter().map(show).collect(),
        }
    }
}

pub fn read(path: &Path) -> Result<Profile> {
    let unread = |_| Fail::other("The file could not be read.");
    let mut bytes = Zeroizing::new(Vec::new());
    std::fs::File::open(path)
        .map_err(unread)?
        .take(LARGEST + 1)
        .read_to_end(&mut bytes)
        .map_err(unread)?;
    if bytes.len() as u64 > LARGEST {
        return Err(Fail::other(
            "This file is too large to be a configuration profile.",
        ));
    }
    // The parsers are other people's work and the file is anyone's: a panic must stay in here.
    std::panic::catch_unwind(|| parse(&bytes)).unwrap_or_else(|_| Err(damaged()))
}

fn damaged() -> Fail {
    Fail::other("This file is damaged or is not a configuration profile.")
}

fn encrypted() -> Fail {
    Fail::other(
        "This profile is encrypted for one particular device, so Talaria cannot import it. \
         Ask whoever gave it to you for an unencrypted one, or add the account by hand.",
    )
}

pub fn parse(bytes: &[u8]) -> Result<Profile> {
    let pem = unarmor(bytes);
    let bytes = pem.as_ref().map_or(bytes, |p| p.as_slice());
    let (content, signature) = if bytes.first() == Some(&0x30) {
        open_signed(bytes)?
    } else {
        (Zeroizing::new(bytes.to_vec()), Signature::Unsigned)
    };
    let root = tree(&content)?;
    let root = root.as_dictionary().ok_or_else(damaged)?;
    if root.contains_key("EncryptedPayloadContent") {
        return Err(encrypted());
    }
    let parts = root
        .get("PayloadContent")
        .and_then(Value::as_array)
        .ok_or_else(damaged)?;
    let accounts: Vec<Found> = parts
        .iter()
        .filter_map(Value::as_dictionary)
        .filter(|d| text(d, "PayloadType").as_deref() == Some("com.apple.mail.managed"))
        .take(MOST_ACCOUNTS)
        .map(account)
        .collect();
    if accounts.is_empty() {
        return Err(Fail::other("This profile contains no email accounts."));
    }
    Ok(Profile {
        name: text(root, "PayloadDisplayName").unwrap_or_default(),
        organization: text(root, "PayloadOrganization").unwrap_or_default(),
        signature,
        accounts,
    })
}

/// Some tools write the signed file as text between BEGIN and END lines.
fn unarmor(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    use base64::Engine as _;
    let text = std::str::from_utf8(bytes).ok()?.trim_start();
    let body = text.strip_prefix("-----BEGIN ")?.split_once("-----")?.1;
    let body: String = body
        .split_once("-----END")?
        .0
        .split_ascii_whitespace()
        .collect();
    let got = base64::engine::general_purpose::STANDARD.decode(body).ok();
    got.map(Zeroizing::new)
}

fn tree(bytes: &[u8]) -> Result<Value> {
    let mut parts = 0;
    let counted = Reader::new(Cursor::new(bytes)).take_while(|_| {
        parts += 1;
        parts <= MOST_PARTS // cut short, the tree is incomplete and refused
    });
    Value::from_events(DepthLimited::new(counted, DEEPEST)).map_err(|_| damaged())
}

/// One line, without control characters.
fn text(d: &Dictionary, key: &str) -> Option<String> {
    let t = d.get(key)?.as_string()?;
    let t: String = t.trim().chars().filter(|c| !c.is_control()).collect();
    (!t.is_empty()).then(|| t.chars().take(300).collect())
}

fn password(d: &Dictionary, key: &str) -> Option<Zeroizing<String>> {
    let p = d.get(key)?.as_string()?;
    (!p.is_empty()).then(|| Zeroizing::new(p.to_owned()))
}

fn flag(d: &Dictionary, key: &str) -> bool {
    d.get(key).and_then(Value::as_boolean).unwrap_or(false)
}

fn account(d: &Dictionary) -> Found {
    let email = text(d, "EmailAddress").unwrap_or_default();
    let protocol = match text(d, "EmailAccountType").as_deref() {
        Some("EmailTypePOP") => Protocol::Pop3,
        _ => Protocol::Imap,
    };
    let mut plain = false;
    let mut server = |side: &str, default: u16, starttls_ports: &[u16]| {
        let ssl = flag(d, &format!("{side}MailServerUseSSL"));
        plain |= !ssl;
        let port = d
            .get(&format!("{side}MailServerPortNumber"))
            .and_then(Value::as_unsigned_integer)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .unwrap_or(default);
        let none =
            text(d, &format!("{side}MailServerAuthentication")).as_deref() == Some("EmailAuthNone");
        let user = text(d, &format!("{side}MailServerUsername"));
        Server {
            host: text(d, &format!("{side}MailServerHostName")).unwrap_or_default(),
            port,
            // The usual ports say which kind they speak. Otherwise "no SSL" can only be upgraded.
            tls: if starttls_ports.contains(&port) || !ssl && ![993, 995, 465].contains(&port) {
                Tls::Starttls
            } else {
                Tls::Implicit
            },
            user: match user {
                None if none && side == "Outgoing" => String::new(),
                None => email.clone(),
                Some(u) => u,
            },
        }
    };
    let ssl_in = flag(d, "IncomingMailServerUseSSL");
    let default_in = match (protocol, ssl_in) {
        (Protocol::Imap, true) => 993,
        (Protocol::Imap, false) => 143,
        (Protocol::Pop3, true) => 995,
        (Protocol::Pop3, false) => 110,
    };
    let incoming = server("Incoming", default_in, &[143, 110]);
    let outgoing = server("Outgoing", 587, &[25, 587]);
    let provider = Provider::of_host(&incoming.host).map(|p| p.id.clone());
    let site = email.split('@').nth(1).unwrap_or("Mail").to_owned();
    Found {
        incoming: password(d, "IncomingPassword"),
        outgoing: password(d, "OutgoingPassword"),
        same: flag(d, "OutgoingPasswordSameAsIncomingPassword"),
        note: plain.then_some(
            "The profile asks for an unencrypted connection. Talaria only connects with encryption.",
        ),
        settings: Settings {
            name: text(d, "EmailAccountDescription").unwrap_or(site),
            from_name: text(d, "EmailAccountName").unwrap_or_default(),
            email,
            protocol,
            provider,
            leave_on_server: true,
            incoming,
            outgoing,
        },
    }
}

/// Takes the profile out of its signature and says what the signature is worth.
fn open_signed(bytes: &[u8]) -> Result<(Zeroizing<Vec<u8>>, Signature)> {
    // Encrypted for a device: CMS EnvelopedData, 1.2.840.113549.1.7.3.
    const ENVELOPED: &[u8] = &[
        0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x03,
    ];
    if bytes
        .get(..32.min(bytes.len()))
        .is_some_and(|b| b.windows(ENVELOPED.len()).any(|w| w == ENVELOPED))
    {
        return Err(encrypted());
    }
    let Ok(signed) = SignedData::parse_ber(bytes) else {
        // Well-formed, but with a signature this crate has no code for: read it, promise nothing.
        let raw = rfc5652::SignedData::decode_ber(bytes).map_err(|_| damaged())?;
        let content = raw.content_info.content.ok_or_else(damaged)?.to_bytes();
        return Ok((Zeroizing::new(content.to_vec()), Signature::Unchecked));
    };
    let content = Zeroizing::new(signed.signed_content().ok_or_else(damaged)?.to_vec());
    let signature = check(&signed);
    Ok((content, signature))
}

fn check(signed: &SignedData) -> Signature {
    let mut signer = None;
    for s in signed.signers() {
        // Both are needed: the signature covers a digest, and the digest covers the content.
        let digest = match s.signed_attributes() {
            Some(_) => s.verify_message_digest_with_signed_data(signed),
            None => Ok(()),
        };
        match digest.and_then(|()| s.verify_signature_with_signed_data(signed)) {
            Ok(()) => {}
            Err(CmsError::DigestNotEqual | CmsError::SignatureVerificationError) => {
                return Signature::Broken;
            }
            Err(_) => return Signature::Unchecked,
        }
        signer = signer.or(s.certificate_issuer_and_serial());
    }
    let Some((issuer, serial)) = signer else {
        return Signature::Unsigned;
    };
    let mut others = Vec::new();
    let mut own = None;
    for c in signed.certificates() {
        let der = CertificateDer::from(c.constructed_data().to_vec());
        if c.issuer_name() == issuer && c.serial_number_asn1() == serial {
            own = Some((der, c.subject_common_name()));
        } else {
            others.push(der);
        }
    }
    let Some((der, common_name)) = own else {
        return Signature::Unchecked;
    };
    match trusted_name(&der, &others) {
        Some(signer) => Signature::Trusted { signer },
        None => Signature::Unknown {
            signer: common_name
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .take(100)
                .collect(),
        },
    }
}

/// Providers sign with the certificate of their website, so Windows can judge it as one. Names that
/// are no website, such as a developer's, stay "unknown".
fn trusted_name(der: &CertificateDer, others: &[CertificateDer]) -> Option<String> {
    let cert = webpki::EndEntityCert::try_from(der).ok()?;
    let name = cert.valid_dns_names().next()?.to_owned();
    // A wildcard is judged by a name it covers.
    let probe = name.replacen('*', "www", 1);
    let roots = crate::tls::extra_roots()
        .into_iter()
        .map(CertificateDer::from);
    let verifier = Verifier::new_with_extra_roots(roots, Arc::new(default_provider())).ok()?;
    let host = ServerName::try_from(probe).ok()?;
    verifier
        .verify_server_cert(der, others, &host, &[], UnixTime::now())
        .ok()?;
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap(payloads: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
            <plist version="1.0"><dict><key>PayloadType</key><string>Configuration</string><key>PayloadDisplayName</key><string>Club mail</string>
            <key>PayloadContent</key><array>{payloads}</array></dict></plist>"#
        )
    }

    fn payload(rows: &[(&str, &str)]) -> String {
        let rows: String = rows
            .iter()
            .map(|(k, v)| format!("<key>{k}</key>{v}"))
            .collect();
        format!("<dict>{rows}</dict>")
    }

    fn mail(more: &[(&str, &str)]) -> String {
        let mut rows = vec![
            ("PayloadType", "<string>com.apple.mail.managed</string>"),
            ("EmailAddress", "<string>ann@example.test</string>"),
            (
                "IncomingMailServerHostName",
                "<string>in.example.test</string>",
            ),
            (
                "OutgoingMailServerHostName",
                "<string>out.example.test</string>",
            ),
        ];
        rows.extend(more);
        payload(&rows)
    }

    fn full() -> String {
        wrap(
            &[
                payload(&[
                    ("PayloadType", "<string>com.apple.wifi.managed</string>"),
                    ("Password", "<string>wifi</string>"),
                ]),
                mail(&[
                    ("EmailAccountType", "<string>EmailTypeIMAP</string>"),
                    ("EmailAccountDescription", "<string>Club</string>"),
                    ("EmailAccountName", "<string>Ann &amp; Co</string>"),
                    ("IncomingMailServerPortNumber", "<integer>993</integer>"),
                    ("IncomingMailServerUseSSL", "<true/>"),
                    ("IncomingMailServerUsername", "<string>ann-in</string>"),
                    ("IncomingPassword", "<string>s3cret-in</string>"),
                    ("OutgoingMailServerPortNumber", "<integer>465</integer>"),
                    ("OutgoingMailServerUseSSL", "<true/>"),
                    ("OutgoingMailServerUsername", "<string>ann-out</string>"),
                    ("OutgoingPassword", "<string>s3cret-out</string>"),
                ]),
                mail(&[
                    ("EmailAccountType", "<string>EmailTypePOP</string>"),
                    ("IncomingMailServerUseSSL", "<true/>"),
                    (
                        "OutgoingMailServerAuthentication",
                        "<string>EmailAuthNone</string>",
                    ),
                    ("OutgoingPasswordSameAsIncomingPassword", "<true/>"),
                ]),
            ]
            .concat(),
        )
    }

    fn check_full(p: &Profile) {
        assert_eq!((p.name.as_str(), p.accounts.len()), ("Club mail", 2));
        let (a, b) = (&p.accounts[0], &p.accounts[1]);
        let s = &a.settings;
        assert_eq!(
            (s.name.as_str(), s.from_name.as_str()),
            ("Club", "Ann & Co")
        );
        assert_eq!((s.incoming.port, s.incoming.tls), (993, Tls::Implicit));
        assert_eq!((s.outgoing.port, s.outgoing.tls), (465, Tls::Implicit));
        assert_eq!(
            (s.incoming.user.as_str(), s.outgoing.user.as_str()),
            ("ann-in", "ann-out")
        );
        assert_eq!(a.incoming.as_deref().map(String::as_str), Some("s3cret-in"));
        assert_eq!(
            a.outgoing.as_deref().map(String::as_str),
            Some("s3cret-out")
        );
        let t = &b.settings;
        assert_eq!(
            (t.protocol, t.incoming.port, t.outgoing.port),
            (Protocol::Pop3, 995, 587)
        );
        assert_eq!(
            (t.incoming.user.as_str(), t.outgoing.user.as_str()),
            ("ann@example.test", ""),
            "no sign-in for sending"
        );
        assert!(b.same && b.incoming.is_none() && b.note.is_some());
    }

    #[test]
    fn xml_and_binary_profiles_give_the_same_accounts() {
        let xml = full();
        let p = parse(xml.as_bytes()).ok().unwrap();
        check_full(&p);
        assert_eq!(p.signature, Signature::Unsigned);
        let shown = serde_json::to_string(&p.preview()).unwrap();
        assert!(!shown.contains("s3cret"), "{shown}");
        let mut binary = Vec::new();
        Value::from_reader(Cursor::new(xml.as_bytes()))
            .unwrap()
            .to_writer_binary(&mut binary)
            .unwrap();
        check_full(&parse(&binary).ok().unwrap());
    }

    #[test]
    fn plaintext_is_upgraded_never_kept() {
        let xml = wrap(&mail(&[
            ("IncomingMailServerUseSSL", "<false/>"),
            ("OutgoingMailServerPortNumber", "<integer>25</integer>"),
        ]));
        let p = parse(xml.as_bytes()).ok().unwrap();
        let s = &p.accounts[0].settings;
        assert_eq!((s.incoming.port, s.incoming.tls), (143, Tls::Starttls));
        assert_eq!((s.outgoing.port, s.outgoing.tls), (25, Tls::Starttls));
    }

    fn why(bytes: &[u8]) -> String {
        parse(bytes).err().expect("must be refused").message
    }

    #[test]
    fn hostile_and_useless_files_are_refused_without_quoting_them() {
        let encrypted =
            "<plist><dict><key>EncryptedPayloadContent</key><data>AAAA</data></dict></plist>";
        assert!(why(encrypted.as_bytes()).contains("encrypted"));
        assert!(why(wrap("").as_bytes()).contains("no email accounts"));
        let cut = &full()[..900];
        assert!(!why(cut.as_bytes()).contains("s3cret"));
        for bad in [
            "",
            "hello",
            "<plist>",
            "bplist00",
            "0",
            "-----BEGIN PKCS7-----",
        ] {
            why(bad.as_bytes());
        }
        // Deep nesting, entities that multiply, and nested signature containers.
        why(format!("<plist>{}", "<array>".repeat(300_000)).as_bytes());
        why(b"<!DOCTYPE p [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]><plist><string>&b;</string></plist>");
        why(&[0x30, 0x80].repeat(200_000));
        why(&[0x24, 0x80].repeat(200_000));
    }

    #[test]
    fn a_binary_profile_that_multiplies_is_cut_off() {
        // Array n holds array n+1 ten times: a few hundred bytes describe 10^20 parts.
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for n in 0..20u8 {
            offsets.push(out.len() as u8);
            out.push(0xAA);
            out.extend([n + 1; 10]);
        }
        offsets.push(out.len() as u8);
        out.push(0x09);
        let table = out.len() as u64;
        out.extend(&offsets);
        out.extend([0, 0, 0, 0, 0, 0, 1, 1]);
        for n in [21u64, 0, table] {
            out.extend(n.to_be_bytes());
        }
        let started = std::time::Instant::now();
        why(&out);
        assert!(started.elapsed().as_secs() < 5);
    }

    /// Signs with OpenSSL, as mail providers do. Skipped where it is missing.
    fn openssl(dir: &Path, args: &[&str]) -> bool {
        let known = "C:/Program Files/Git/usr/bin/openssl.exe";
        let exe = if Path::new(known).exists() {
            known
        } else {
            "openssl"
        };
        std::process::Command::new(exe)
            .args(args)
            .current_dir(dir)
            .env("MSYS_NO_PATHCONV", "1")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    #[test]
    fn signatures_are_checked_against_the_content() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::write(d.join("p.xml"), full()).unwrap();
        for (kind, key) in [
            ("rsa", &["-newkey", "rsa:2048"][..]),
            (
                "ec",
                &["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"][..],
            ),
        ] {
            let pem = format!("{kind}.pem");
            let mut make = vec![
                "req",
                "-x509",
                "-nodes",
                "-days",
                "2",
                "-subj",
                "/CN=Mallory Mail",
            ];
            make.extend([
                "-addext",
                "subjectAltName=DNS:mail.example.test",
                "-keyout",
                &pem,
                "-out",
            ]);
            let cert = format!("{kind}.crt");
            make.push(&cert);
            make.extend(key);
            assert!(openssl(d, &make), "openssl is needed for this test");
            // -stream writes the indefinite lengths that Apple's own tools use too.
            for (out, more) in [
                ("a.der", &["-binary"][..]),
                ("b.der", &["-binary", "-stream"][..]),
            ] {
                let mut sign = vec![
                    "cms",
                    "-sign",
                    "-nodetach",
                    "-in",
                    "p.xml",
                    "-signer",
                    &cert,
                    "-inkey",
                    &pem,
                ];
                sign.extend(["-outform", "DER", "-out", out]);
                sign.extend(more);
                assert!(openssl(d, &sign));
                let bytes = std::fs::read(d.join(out)).unwrap();
                let p = parse(&bytes).ok().unwrap();
                check_full(&p);
                assert_eq!(
                    p.signature,
                    Signature::Unknown {
                        signer: "Mallory Mail".into()
                    },
                    "{kind} {out}"
                );
                // The same file with another server in it.
                let at = bytes.windows(7).position(|w| w == b"in.exam").unwrap();
                let mut forged = bytes.clone();
                forged[at..at + 7].copy_from_slice(b"in.evil");
                assert_eq!(parse(&forged).ok().unwrap().signature, Signature::Broken);
            }
        }
        let sealed = [
            "cms", "-encrypt", "-in", "p.xml", "-outform", "DER", "-out", "e.der", "rsa.crt",
        ];
        assert!(openssl(d, &sealed));
        let bytes = std::fs::read(d.join("e.der")).unwrap();
        assert!(why(&bytes).contains("encrypted"));
    }
}
