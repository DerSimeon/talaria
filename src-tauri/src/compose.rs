//! Turns a draft into a message and a message back into a draft. No network and no database here.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address as Header;
use mail_builder::mime::{BodyPart, MimePart};

use crate::error::{Fail, Result};
use crate::message::Origin;
use crate::smtp;
use crate::store::{self, Draft, Settings};

/// Where the editor finds the pictures of a draft. Pages of the mail: scheme live on a different
/// address per platform.
const PICTURES: &str = if cfg!(windows) {
    "http://mail.localhost/draft/"
} else {
    "mail://localhost/draft/"
};

pub fn picture_url(file: i64) -> String {
    format!("{PICTURES}{file}")
}

/// A file of the draft with its content.
pub struct Part {
    pub id: i64,
    pub name: String,
    pub mime: String,
    pub inline: bool,
    pub data: Vec<u8>,
}

/// Mail text as HTML that is safe to edit and to send: no scripts, no style sheets, nothing that
/// loads by itself except pictures. `picture` decides what becomes of each picture's address.
/// The mark around the signature stays only when `signed` says the text is the user's own.
pub fn clean(
    html: &str,
    signed: bool,
    picture: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
) -> String {
    ammonia::Builder::default()
        .add_tags(["font", "center"])
        .add_generic_attributes([
            "style",
            "class",
            "align",
            "valign",
            "width",
            "height",
            "bgcolor",
            "color",
            "border",
            "cellpadding",
            "cellspacing",
            "dir",
        ])
        .add_tag_attributes("font", ["face", "size"])
        .url_schemes(["http", "https", "mailto", "tel", "cid", "data", "mail"].into())
        .link_rel(None)
        .attribute_filter(move |tag, attr, value| {
            let address = value.trim();
            match (tag, attr) {
                ("img", "src") => picture(address).map(Cow::Owned),
                (_, "class") => (signed && value == "signature").then_some(Cow::Borrowed(value)),
                (_, "href" | "cite") => {
                    let a = address.to_ascii_lowercase();
                    ["http:", "https:", "mailto:", "tel:"]
                        .iter()
                        .any(|s| a.starts_with(s))
                        .then_some(Cow::Borrowed(value))
                }
                _ => Some(Cow::Borrowed(value)),
            }
        })
        .clean(html)
        .to_string()
}

/// Pictures from the web and pictures written into the text stay; everything else is dropped.
pub fn plain_picture(address: &str) -> Option<String> {
    let a = address.to_ascii_lowercase();
    ["http://", "https://", "data:image/"]
        .iter()
        .any(|s| a.starts_with(s) && !a.starts_with(PICTURES))
        .then(|| address.to_owned())
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn to_html(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|l| match l.trim() {
            "" => "<div><br></div>".to_owned(),
            _ => format!("<div>{}</div>", escape(l).replace("  ", " &nbsp;")),
        })
        .collect()
}

pub fn to_text(html: &str) -> String {
    let text = mail_parser::decoders::html::html_to_text(html);
    text.replace("\r\n", "\n").replace('\u{a0}', " ")
}

/// What a reply or forward shows of the original.
pub struct Quote {
    /// "On … wrote:", or the header lines of a forwarded message.
    pub intro: String,
    pub forward: bool,
    pub text: String,
    /// Already clean.
    pub html: Option<String>,
}

/// Puts the first text of a draft together: room to write, the signature, the quote.
pub fn begin(d: &mut Draft, signature: Option<(i64, &str)>, quote: Option<&Quote>) {
    d.signature = signature.map(|(id, _)| id);
    if d.rich {
        let mut html = if d.body.is_empty() {
            "<div><br></div>".to_owned()
        } else {
            to_html(&d.body)
        };
        // Empty without a signature. The editor puts one here when the user picks it later.
        let sign = signature.map_or(String::new(), |(_, s)| format!("<br>{s}"));
        html += &format!("<div class=\"signature\">{sign}</div>");
        if let Some(q) = quote {
            let original = q.html.clone().unwrap_or_else(|| to_html(q.text.trim_end()));
            html += &format!("<div><br></div>{}", to_html(&q.intro));
            html += &if q.forward {
                format!("<div><br></div><div>{original}</div>")
            } else {
                format!(
                    "<blockquote style=\"margin:0 0 0 0.8ex;border-left:2px solid #ccc;padding-left:1ex\">{original}</blockquote>"
                )
            };
        }
        d.html = html;
        d.body.clear();
        return;
    }
    if let Some((_, s)) = signature {
        d.body += &format!("\n\n{}", sign_text(s));
    }
    if let Some(q) = quote {
        let text = q.text.replace("\r\n", "\n");
        let text = text.trim_end();
        d.body += &format!("\n\n{}\n", q.intro);
        d.body += &if q.forward {
            format!("\n{text}")
        } else {
            let mark = |l: &str| format!("{}{l}", if l.starts_with('>') { ">" } else { "> " });
            text.split('\n').map(mark).collect::<Vec<_>>().join("\n")
        };
    }
}

/// A signature in a message without formatting, after the usual separator.
pub fn sign_text(html: &str) -> String {
    format!("-- \n{}", to_text(html).trim())
}

/// Everyone the message goes to, each address once.
pub fn recipients(d: &Draft) -> Result<Vec<lettre::Address>> {
    let mut to = Vec::new();
    for line in [&d.to, &d.cc, &d.bcc] {
        for (_, address) in smtp::addresses(line)? {
            if !to.contains(&address) {
                to.push(address);
            }
        }
    }
    Ok(to)
}

/// `strict` is for sending. A draft may still have half an address in it, which is then kept as text.
pub fn build(
    s: &Settings,
    d: &Draft,
    parts: Vec<Part>,
    origin: Option<&Origin>,
    message_id: &str,
    strict: bool,
) -> Result<Vec<u8>> {
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let list = |line: &str| -> Result<Option<Header<'static>>> {
        let all = match smtp::addresses(line) {
            Err(f) if strict => return Err(f),
            Err(_) => return Ok(None),
            Ok(all) => all,
        };
        let all: Vec<_> = all
            .into_iter()
            .map(|(name, addr)| {
                Header::new_address((!name.is_empty()).then_some(name), addr.to_string())
            })
            .collect();
        Ok((!all.is_empty()).then(|| Header::new_list(all)))
    };
    let name = one_line(&s.from_name);
    let mut m = MessageBuilder::new()
        // Set here because the default would contain this PC's name.
        .message_id(message_id.to_owned())
        .date(store::now())
        .from(Header::new_address(
            (!name.is_empty()).then_some(name),
            s.email.clone(),
        ))
        .subject(one_line(&d.subject));
    if let Some(to) = list(&d.to)? {
        m = m.to(to);
    }
    if let Some(cc) = list(&d.cc)? {
        m = m.cc(cc);
    }
    list(&d.bcc)?;
    if let Some(o) = origin
        && let Some(id) = &o.message_id
    {
        // Long threads keep their first message and the most recent ones.
        let mut refs: Vec<String> = o.references.iter().filter(|r| *r != id).cloned().collect();
        if refs.len() > 20 {
            refs.drain(1..refs.len() - 19);
        }
        refs.push(id.clone());
        m = m.in_reply_to(id.clone()).references(refs);
    }
    m.body(body(d, parts, message_id))
        .write_to_vec()
        .map_err(|e| Fail::other(format!("The message could not be put together: {e}")))
}

fn body(d: &Draft, parts: Vec<Part>, message_id: &str) -> MimePart<'static> {
    let crlf = |s: &str| s.replace("\r\n", "\n").replace('\n', "\r\n");
    let (pictures, files): (Vec<_>, Vec<_>) = parts.into_iter().partition(|p| p.inline);
    let mut main = if d.rich {
        // Only pictures of this very draft are known here. A quoted message may name others.
        let known: HashMap<String, i64> =
            pictures.iter().map(|p| (picture_url(p.id), p.id)).collect();
        let used: Arc<Mutex<Vec<(String, Picture)>>> = Arc::default();
        let found = used.clone();
        let tail = message_id.to_owned();
        let html = clean(&d.html, true, move |address| {
            let picture = if let Some(id) = known.get(address) {
                Picture::File(*id)
            } else if let Some(p) = written_in(address) {
                p
            } else {
                return plain_picture(address)
                    .filter(|a| !a.to_ascii_lowercase().starts_with("data:"));
            };
            let mut used = found.lock().unwrap_or_else(|e| e.into_inner());
            let at = used
                .iter()
                .position(|(_, p)| *p == picture)
                .unwrap_or_else(|| {
                    let name = format!("p{}.{tail}", used.len());
                    used.push((name, picture));
                    used.len() - 1
                });
            Some(format!("cid:{}", used[at].0))
        });
        let used = std::mem::take(&mut *used.lock().unwrap_or_else(|e| e.into_inner()));
        let page = format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body>{html}</body></html>"
        );
        let page = MimePart::new("text/html", crlf(&page));
        let page = if used.is_empty() {
            page
        } else {
            let mut all = vec![page];
            for (cid, picture) in used {
                let (mime, data) = match picture {
                    Picture::Written(mime, data) => (mime, data),
                    Picture::File(id) => match pictures.iter().find(|p| p.id == id) {
                        Some(p) => (safe_type(&p.mime), p.data.clone()),
                        None => continue,
                    },
                };
                all.push(
                    MimePart::new(mime, BodyPart::Binary(data.into()))
                        .inline()
                        .cid(cid),
                );
            }
            MimePart::new("multipart/related", all)
        };
        let text = MimePart::new("text/plain", crlf(&to_text(&html)));
        MimePart::new("multipart/alternative", vec![text, page])
    } else {
        MimePart::new("text/plain", crlf(&d.body))
    };
    if !files.is_empty() {
        let mut all = vec![main];
        for f in files {
            all.push(
                MimePart::new(safe_type(&f.mime), BodyPart::Binary(f.data.into()))
                    .attachment(f.name),
            );
        }
        main = MimePart::new("multipart/mixed", all);
    }
    main
}

#[derive(PartialEq)]
enum Picture {
    File(i64),
    Written(String, Vec<u8>),
}

/// Pictures inside the address itself, as signatures have them. Many mail programs refuse to show
/// those, so they travel as parts of the message.
fn written_in(address: &str) -> Option<Picture> {
    let (kind, data) = address.strip_prefix("data:")?.split_once(";base64,")?;
    let known = ["image/png", "image/jpeg", "image/gif", "image/webp"];
    let kind = known.into_iter().find(|k| k.eq_ignore_ascii_case(kind))?;
    let data: String = data.split_ascii_whitespace().collect();
    Some(Picture::Written(
        kind.to_owned(),
        STANDARD.decode(data).ok()?,
    ))
}

/// The type is written into a header, and containers need another encoding than files get.
fn safe_type(mime: &str) -> String {
    let word = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-._".contains(&b))
    };
    match mime.split_once('/') {
        Some((a, b)) if word(a) && word(b) && !matches!(a, "message" | "multipart") => mime.into(),
        _ => "application/octet-stream".into(),
    }
}

/// Recipients in BCC are left out of what is sent, and noted only in the user's own copy.
pub fn with_bcc(d: &Draft, raw: &[u8]) -> Vec<u8> {
    let bcc: Vec<String> = smtp::addresses(&d.bcc)
        .unwrap_or_default()
        .into_iter()
        .map(|(_, a)| a.to_string())
        .collect();
    let mut out = Vec::new();
    if !bcc.is_empty() {
        out.extend_from_slice(format!("Bcc: {}\r\n", bcc.join(",\r\n ")).as_bytes());
    }
    out.extend_from_slice(raw);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message;
    use crate::store::{Protocol, Server, Tls};

    fn me() -> Settings {
        let server = Server {
            host: "h".into(),
            port: 1,
            tls: Tls::Implicit,
            user: "u".into(),
        };
        Settings {
            name: "A".into(),
            from_name: "Änn".into(),
            email: "ann@example.test".into(),
            protocol: Protocol::Imap,
            provider: None,
            leave_on_server: true,
            incoming: server.clone(),
            outgoing: server,
        }
    }

    fn part(id: i64, inline: bool, data: &[u8]) -> Part {
        Part {
            id,
            name: format!("Größe {id}.png"),
            mime: "image/png".into(),
            inline,
            data: data.to_vec(),
        }
    }

    fn rich(html: &str) -> Draft {
        Draft {
            to: "Bob <bob@example.test>".into(),
            bcc: "eve@example.test".into(),
            subject: "Hi".into(),
            rich: true,
            html: html.into(),
            ..Draft::default()
        }
    }

    fn made(d: &Draft, parts: Vec<Part>) -> Vec<u8> {
        build(&me(), d, parts, None, "1@example.test", true).unwrap()
    }

    #[test]
    fn text_pictures_and_files_survive_the_trip() {
        let html = format!(
            "<div>Grüße <b>fett</b><img src=\"{}\"><img src=\"data:image/png;base64,QUJD\"></div>",
            picture_url(1)
        );
        let raw = made(
            &rich(&html),
            vec![
                part(1, true, b"one"),
                part(2, false, b"file"),
                part(3, true, b"gone"),
            ],
        );
        let all = String::from_utf8_lossy(&raw);
        assert!(!all.contains("eve@") && !all.to_lowercase().contains("bcc"));
        assert!(!all.contains("mail.localhost"), "{all}");
        let v = message::view(&raw).unwrap();
        assert_eq!(v.files.len(), 1, "pictures in the text are no attachments");
        assert_eq!(v.files[0].name, "Größe 2.png");
        assert_eq!(
            message::attachment(&raw, v.files[0].index).unwrap().1,
            b"file"
        );
        for (n, want) in [(0, b"one"), (1, b"ABC")] {
            let got = message::inline_image(&raw, &format!("p{n}.1@example.test")).unwrap();
            assert_eq!(got, ("image/png".into(), want.to_vec()));
        }
        assert!(message::inline_image(&raw, "p2.1@example.test").is_none());
        let back = message::reopen(&raw).unwrap();
        assert!(back.html.unwrap().contains("<b>fett</b>"));
        assert_eq!(back.to, "\"Bob\" <bob@example.test>");
        assert_eq!(back.parts.len(), 3);
        assert!(back.text.contains("Grüße fett"));
    }

    #[test]
    fn a_quoted_message_cannot_reach_other_drafts_or_run_anything() {
        let evil = format!(
            "<style>*{{display:none}}</style><script>x()</script><p class=\"signature\" onclick=x()>a</p>\
             <img src=\"{}\"><img src=\"{}\"><img src=\"file:///c:/x.png\"><a href=\"javascript:x()\">b</a><img src=\"data:text/html,x\">",
            picture_url(9),
            picture_url(2),
        );
        let kept = clean(&evil, false, plain_picture);
        for bad in [
            "style",
            "script",
            "onclick",
            "signature",
            "file:",
            "data:",
            "draft/",
        ] {
            assert!(!kept.contains(bad), "{bad}: {kept}");
        }
        // Even unfiltered, it can only name pictures of its own draft, never the attached files.
        let raw = made(&rich(&evil), vec![part(2, false, b"private")]);
        assert!(!String::from_utf8_lossy(&raw).contains("cid:"));
    }

    #[test]
    fn plain_messages_stay_plain() {
        let d = Draft {
            rich: false,
            body: "a\n\n-- \nb".into(),
            ..rich("<b>no</b>")
        };
        let raw = made(&d, vec![part(1, true, b"x")]);
        let v = message::view(&raw).unwrap();
        assert_eq!(v.text.unwrap().trim_end(), "a\r\n\r\n-- \r\nb");
        assert!(v.files.is_empty());
    }

    #[test]
    fn replies_quote_and_sign_in_both_forms() {
        let q = Quote {
            intro: "On Monday, Bob wrote:".into(),
            forward: false,
            text: "a <b>\r\n> c\r\n".into(),
            html: None,
        };
        let mut d = Draft::default();
        begin(&mut d, Some((4, "<b>Ann</b><br>Club")), Some(&q));
        assert_eq!(
            d.body,
            "\n\n-- \nAnn\nClub\n\nOn Monday, Bob wrote:\n> a <b>\n>> c"
        );
        let mut d = Draft {
            rich: true,
            ..Draft::default()
        };
        begin(&mut d, Some((4, "<b>Ann</b>")), Some(&q));
        assert_eq!(d.signature, Some(4));
        assert!(
            d.html
                .contains("<div class=\"signature\"><br><b>Ann</b></div>")
                && d.html.contains("<div>a &lt;b&gt;</div>")
        );
    }

    #[test]
    fn half_an_address_stops_sending_but_not_saving() {
        let d = Draft {
            to: "ann@".into(),
            ..rich("x")
        };
        assert!(build(&me(), &d, vec![], None, "1@x", true).is_err());
        assert!(build(&me(), &d, vec![], None, "1@x", false).is_ok());
    }

    #[test]
    fn odd_types_never_reach_the_header() {
        for bad in [
            "",
            "image",
            "a/b\r\nBcc: x",
            "message/rfc822",
            "multipart/mixed",
            "a/b; c",
        ] {
            assert_eq!(safe_type(bad), "application/octet-stream");
        }
        assert_eq!(safe_type("image/svg+xml"), "image/svg+xml");
    }
}
