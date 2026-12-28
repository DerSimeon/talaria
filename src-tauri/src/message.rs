//! Turns raw mail into what the list, the search index and the reader need. Input is untrusted.

use std::borrow::Cow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use mail_parser::{Message, MessageParser, MessagePart};
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Person {
    pub name: String,
    pub addr: String,
}

/// The fields stored with a message.
#[derive(Debug, Default)]
pub struct Summary {
    pub message_id: Option<String>,
    /// Message-IDs of the conversation this message belongs to.
    pub refs: Vec<String>,
    pub subject: String,
    pub from: Person,
    pub to_text: String,
    pub recipients: String,
    pub date: Option<i64>,
    pub has_files: bool,
    pub snippet: String,
    pub body: String,
}

#[derive(Debug, Serialize)]
pub struct File {
    pub index: usize,
    pub name: String,
    pub size: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct View {
    pub subject: String,
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub date: i64,
    /// Set when the message has no HTML version. HTML is served separately, see `html_page`.
    pub text: Option<String>,
    pub remote_images: bool,
    pub files: Vec<File>,
}

/// A parser bug on hostile mail must cost one message, not the sync.
fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

fn parse(raw: &[u8]) -> Option<Message<'_>> {
    guarded(|| MessageParser::default().parse(raw)).flatten()
}

/// Where the pages of the mail: scheme are, which differs per platform.
pub const PAGES: &str = if cfg!(windows) {
    "http://mail.localhost/"
} else {
    "mail://localhost/"
};

/// Removes characters that could reorder or hide text in a list row or file name.
pub fn plain(s: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{34f}' | '\u{ad}')
    };
    let mut out = String::with_capacity(s.len());
    for word in s
        .split(|c: char| c.is_whitespace() || odd(c))
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn cut(s: &str, chars: usize) -> String {
    s.chars().take(chars).collect()
}

fn people(list: Option<mail_parser::AddressList<'_>>) -> Vec<Person> {
    list.into_iter()
        .flat_map(|l| l.mailboxes())
        .map(|m| Person {
            name: plain(m.name().unwrap_or_default()),
            addr: plain(m.address().unwrap_or_default()),
        })
        .filter(|p| !p.addr.is_empty() || !p.name.is_empty())
        .collect()
}

fn listed(p: &MessagePart<'_>) -> bool {
    !(p.is_inline() && p.content_id().is_some())
}

/// The text version, or the HTML version converted to text.
fn text_of(m: &Message<'_>) -> String {
    m.body_text(0).unwrap_or(Cow::Borrowed("")).into_owned()
}

pub fn summarize(raw: &[u8]) -> Summary {
    guarded(|| {
        let m = parse(raw)?;
        let (to, cc) = (people(m.to()), people(m.cc()));
        let label = |p: &Person| {
            if p.name.is_empty() {
                p.addr.clone()
            } else {
                p.name.clone()
            }
        };
        let body = text_of(&m);
        let mut refs: Vec<String> = [m.references(), m.in_reply_to()]
            .into_iter()
            .flatten()
            .flat_map(|l| l.iter().map(str::to_owned))
            .collect();
        if refs.len() > 100 {
            refs.drain(1..refs.len() - 99);
        }
        Some(Summary {
            message_id: m.message_id().map(str::to_owned),
            refs,
            subject: cut(&plain(m.subject().unwrap_or_default()), 1000),
            from: people(m.from()).into_iter().next().unwrap_or_default(),
            to_text: cut(&to.iter().map(label).collect::<Vec<_>>().join(", "), 200),
            recipients: to
                .iter()
                .chain(&cc)
                .map(|p| format!("{} {}", p.name, p.addr))
                .collect::<Vec<_>>()
                .join(" "),
            date: m.date().map(|d| d.to_timestamp()),
            has_files: m.attachments().any(|p| listed(&p)),
            snippet: cut(&plain(&cut(&body, 600)), 200),
            // Enough to find a message by. Without a limit one huge log would dominate the index.
            body: cut(&body, 200_000),
        })
    })
    .flatten()
    .unwrap_or_else(|| Summary {
        subject: "(This message could not be read)".into(),
        ..Summary::default()
    })
}

pub fn view(raw: &[u8]) -> Option<View> {
    guarded(|| {
        let m = parse(raw)?;
        let html = html_body(&m);
        Some(View {
            subject: plain(m.subject().unwrap_or_default()),
            from: people(m.from()).into_iter().next().unwrap_or_default(),
            to: people(m.to()),
            cc: people(m.cc()),
            date: m.date().map_or(0, |d| d.to_timestamp()),
            remote_images: html
                .as_deref()
                .is_some_and(|h| wants_remote(&sanitize(0, h, None))),
            text: html.is_none().then(|| text_of(&m)),
            files: m
                .attachments()
                .enumerate()
                .filter(|(_, p)| listed(p))
                .map(|(index, p)| File {
                    index,
                    name: file_name(p.attachment_name()),
                    size: p.decoded_len(),
                })
                .collect(),
        })
    })
    .flatten()
}

fn html_body(m: &Message<'_>) -> Option<String> {
    let has = m
        .parts()
        .any(|p| p.in_html_body() && p.is_content_type("text", "html"));
    has.then(|| m.body_html(0).unwrap_or_default().into_owned())
}

/// A bare file name that is safe to offer in a save dialog.
pub fn file_name(name: Option<&str>) -> String {
    let name = plain(name.unwrap_or_default());
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| if "<>:\"|?*".contains(c) { '_' } else { c })
        .take(150)
        .collect();
    let clean = clean.trim_matches(['.', ' ']);
    if clean.is_empty() {
        "attachment".into()
    } else {
        clean.into()
    }
}

pub fn attachment(raw: &[u8], index: usize) -> Option<(String, Vec<u8>)> {
    guarded(|| {
        let m = parse(raw)?;
        let p = m.attachments().nth(index)?;
        Some((file_name(p.attachment_name()), p.decoded().into_owned()))
    })
    .flatten()
}

/// An image the HTML refers to as cid:, with its type. Nothing but images is ever served.
pub fn inline_image(raw: &[u8], cid: &str) -> Option<(String, Vec<u8>)> {
    guarded(|| {
        let m = parse(raw)?;
        let p = m.parts().find(|p| {
            p.content_id()
                .is_some_and(|c| c.trim_matches(['<', '>']) == cid)
        })?;
        let kind = ["png", "jpeg", "gif", "webp", "bmp", "svg+xml"]
            .into_iter()
            .find(|k| p.is_content_type("image", k))?;
        Some((format!("image/{kind}"), p.decoded().into_owned()))
    })
    .flatten()
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

pub fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes().chunks(2).map(|c| {
        std::str::from_utf8(c)
            .ok()
            .and_then(|c| u8::from_str_radix(c, 16).ok())
    });
    String::from_utf8(bytes.collect::<Option<_>>()?).ok()
}

fn is_remote(address: &str) -> bool {
    let a = address.trim_start().to_ascii_lowercase();
    ["http:", "https:", "//"].iter().any(|s| a.starts_with(s))
}

fn through(prefix: &str, address: &str) -> String {
    let a = address.trim();
    let scheme = if a.starts_with("//") { "https:" } else { "" };
    format!("{prefix}{}", encode(&format!("{scheme}{a}")))
}

/// Points the pictures in a style sheet at `prefix`. Whatever this does not recognize stays as it is,
/// and the policy of the page blocks it.
fn through_css(prefix: &str, css: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let (mut out, mut at) = (String::new(), 0);
    while let Some(start) = lower[at..].find("url(").map(|i| at + i + 4) {
        let Some(end) = lower[start..].find(')').map(|i| start + i) else {
            break;
        };
        let address = css[start..end].trim().trim_matches(['"', '\'']);
        out += &css[at..start];
        if is_remote(address) {
            out += &through(prefix, address);
        } else {
            out += &css[start..end];
        }
        at = end;
    }
    out + &css[at..]
}

/// First of two layers. The second is the frame: sandboxed, scripts off, and a policy that
/// blocks every request, which is why `<style>` can stay. With `remote`, pictures from the internet
/// come through that address.
fn sanitize(id: i64, html: &str, remote: Option<&str>) -> String {
    let prefix = remote.map(str::to_owned);
    let clean = ammonia::Builder::default()
        .add_tags(["style", "font", "center"])
        .rm_clean_content_tags(["style"])
        .add_generic_attributes([
            "style",
            "class",
            "align",
            "valign",
            "width",
            "height",
            "bgcolor",
            "background",
            "color",
            "border",
            "cellpadding",
            "cellspacing",
            "dir",
            "role",
        ])
        .add_tag_attributes("font", ["face", "size"])
        .url_schemes(["http", "https", "mailto", "cid", "data"].into())
        .set_tag_attribute_value("a", "target", "_blank")
        .attribute_filter(move |tag, attr, value| {
            let scheme = value.trim_start().to_ascii_lowercase();
            if let Some(cid) = value.trim().strip_prefix("cid:") {
                return (tag == "img" && attr == "src")
                    .then(|| format!("{PAGES}{id}/cid/{}", encode(cid)).into());
            }
            if scheme.starts_with("data:") && !(tag == "img" && scheme.starts_with("data:image/")) {
                return None;
            }
            match (&prefix, attr) {
                (Some(p), "src" | "background") if is_remote(value) => {
                    Some(through(p, value).into())
                }
                (Some(p), "style") => Some(through_css(p, value).into()),
                _ => Some(value.into()),
            }
        })
        .clean(html)
        .to_string();
    let Some(prefix) = remote else {
        return clean;
    };
    let mut parts = clean.split("<style");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (css, rest) = part.split_at(part.find("</style").unwrap_or(part.len()));
        out += &format!("<style{}{rest}", through_css(prefix, css));
    }
    out
}

fn wants_remote(clean: &str) -> bool {
    // Pictures inside the message are served by the app.
    let html = clean.replace(PAGES, "").to_ascii_lowercase();
    let quotes = ["", "'", "\"", "&quot;", "&#39;", " "];
    ["http://", "https://", "//"].iter().any(|u| {
        html.contains(&format!("src=\"{u}"))
            || html.contains(&format!("background=\"{u}"))
            || quotes.iter().any(|q| html.contains(&format!("url({q}{u}")))
    })
}

/// A page for a frame inside the app. The app attaches its shortcuts to it, so the frame counts as
/// part of the app; that is safe because nothing in it can run. The policy adds to the app's own.
pub fn frame(style: &str, body: &str) -> String {
    let own = PAGES.trim_end_matches('/');
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data: {own}; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'\">\
         <meta name=\"referrer\" content=\"no-referrer\"><meta name=\"color-scheme\" content=\"light\"><style>\
         body{{margin:0;background:#fff;color:#1d1e20;font:15px/1.5 \"Segoe UI\",system-ui,sans-serif;overflow-wrap:anywhere}}\
         img{{max-width:100%;height:auto}}a{{color:#2461c4}}{style}</style></head><body>{body}</body></html>"
    )
}

/// The page shown in the reader's frame. See `sanitize` for `remote`.
pub fn html_page(id: i64, raw: &[u8], remote: Option<&str>) -> Option<String> {
    let clean = guarded(|| html_body(&parse(raw)?).map(|h| sanitize(id, &h, remote))).flatten()?;
    Some(frame("body{padding:4px 0 24px}", &clean))
}

/// What a reply or forward starts from.
#[derive(Debug, Serialize)]
pub struct Origin {
    pub from: Person,
    pub reply_to: Vec<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub subject: String,
    pub date: i64,
    pub text: String,
    pub files: usize,
    #[serde(skip)]
    pub message_id: Option<String>,
    #[serde(skip)]
    pub references: Vec<String>,
}

pub fn origin(raw: &[u8]) -> Option<Origin> {
    guarded(|| {
        let m = parse(raw)?;
        Some(Origin {
            from: people(m.from()).into_iter().next().unwrap_or_default(),
            reply_to: people(m.reply_to()),
            to: people(m.to()),
            cc: people(m.cc()),
            subject: plain(m.subject().unwrap_or_default()),
            date: m.date().map_or(0, |d| d.to_timestamp()),
            text: text_of(&m),
            files: m.attachments().filter(listed).count(),
            message_id: m.message_id().map(str::to_owned),
            references: m
                .references()
                .or_else(|| m.in_reply_to())
                .map(|l| l.iter().map(str::to_owned).collect())
                .unwrap_or_default(),
        })
    })
    .flatten()
}

/// A draft found on the server, taken apart so that it can be edited.
pub struct Reopened {
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub text: String,
    /// As it came. Not clean.
    pub html: Option<String>,
    pub in_reply_to: Option<String>,
    pub parts: Vec<Carried>,
}

/// A file or picture carried over from one message into another.
pub struct Carried {
    pub name: String,
    pub mime: String,
    /// Set for pictures the HTML refers to.
    pub cid: Option<String>,
    pub data: Vec<u8>,
}

fn kind(p: &MessagePart<'_>) -> String {
    p.content_type().map_or_else(
        || "application/octet-stream".into(),
        |t| format!("{}/{}", t.ctype(), t.subtype().unwrap_or("octet-stream")).to_ascii_lowercase(),
    )
}

/// The parts besides the text: pictures inside it and attached files.
pub fn carried(raw: &[u8]) -> Vec<Carried> {
    guarded(|| {
        let m = parse(raw)?;
        let html = html_body(&m).unwrap_or_default();
        let parts = m.attachments().map(|p| {
            let cid = p
                .content_id()
                .map(|c| c.trim_matches(['<', '>']).to_owned())
                .filter(|c| kind(&p).starts_with("image/") && html.contains(&format!("cid:{c}")));
            Carried {
                name: file_name(p.attachment_name()),
                mime: kind(&p),
                cid,
                data: p.decoded().into_owned(),
            }
        });
        Some(parts.collect())
    })
    .flatten()
    .unwrap_or_default()
}

/// The HTML version as it came. Not clean.
pub fn html_of(raw: &[u8]) -> Option<String> {
    guarded(|| html_body(&parse(raw)?)).flatten()
}

pub fn reopen(raw: &[u8]) -> Option<Reopened> {
    guarded(|| {
        let m = parse(raw)?;
        let line = |list| {
            people(list)
                .iter()
                .map(|p| {
                    if p.name.is_empty() {
                        p.addr.clone()
                    } else {
                        format!("\"{}\" <{}>", p.name.replace(['"', '\\'], ""), p.addr)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        Some(Reopened {
            to: line(m.to()),
            cc: line(m.cc()),
            bcc: line(m.bcc()),
            subject: plain(m.subject().unwrap_or_default()),
            text: text_of(&m).replace("\r\n", "\n"),
            html: html_body(&m),
            in_reply_to: m
                .in_reply_to()
                .and_then(|l| l.iter().next().map(str::to_owned)),
            parts: carried(raw),
        })
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html(body: &str) -> String {
        let raw =
            format!("From: a@example.test\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}");
        html_page(7, raw.as_bytes(), None).unwrap()
    }

    #[test]
    fn encoded_headers_and_nested_parts_are_read() {
        let raw = b"From: =?utf-8?B?SsO2cmc=?= <joerg@example.test>\r\nTo: A <a@example.test>, b@example.test\r\nSubject: =?iso-8859-1?Q?Gr=FC=DFe?=\r\nMessage-ID: <1@x>\r\nDate: Mon, 28 Dec 2026 10:00:00 +0100\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=o\r\n\r\n--o\r\nContent-Type: multipart/alternative; boundary=i\r\n\r\n--i\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nHallo=20Welt\r\n--i\r\nContent-Type: text/html\r\n\r\n<b>Hallo</b>\r\n--i--\r\n--o\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"../../x.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nUERG\r\n--o--\r\n";
        let s = summarize(raw);
        assert_eq!(
            (s.from.name.as_str(), s.subject.as_str()),
            ("Jörg", "Grüße")
        );
        assert_eq!(s.to_text, "A, b@example.test");
        assert_eq!(s.snippet, "Hallo Welt");
        assert_eq!(s.date, Some(1_798_448_400));
        assert!(s.has_files);
        let v = view(raw).unwrap();
        assert!(v.text.is_none(), "HTML wins when both exist");
        assert_eq!(v.files[0].name, "x.pdf");
        assert_eq!(attachment(raw, v.files[0].index).unwrap().1, b"PDF");
    }

    #[test]
    fn active_content_is_removed() {
        let out = html(
            "<script>x()</script><img src=x onerror=x()><a href=\"javascript:x()\">a</a><iframe src=//e></iframe>\
             <form action=//e><input></form><meta http-equiv=refresh content=0><object data=x></object><svg onload=x()></svg>\
             <a href=\"data:text/html,x\">b</a><base href=//e><link rel=stylesheet href=//e>",
        );
        let body = out.split("<body>").nth(1).unwrap();
        for bad in [
            "script", "onerror", "onload", "iframe", "form", "input", "meta", "object", "svg",
            "data:", "base", "link", "x()",
        ] {
            assert!(!body.contains(bad), "{bad} survived: {body}");
        }
    }

    #[test]
    fn remote_images_are_noticed_and_inline_ones_rewritten() {
        for remote in [
            "<img src=\"https://e.test/a.png\">",
            "<img src=\"//e.test/a.png\">",
            "<td background=\"http://e.test/a\"></td><table background=\"http://e.test/a\"></table>",
            "<p style=\"background:url('https://e.test/a')\">x</p>",
            "<style>p{background:url(https://e.test/a)}</style>",
        ] {
            assert!(wants_remote(&sanitize(7, remote, None)), "{remote}");
        }
        let local = sanitize(
            7,
            "<img src=\"cid:logo@x\"><a href=\"https://e.test\">x</a>",
            None,
        );
        assert!(!wants_remote(&local));
        assert!(local.contains("/7/cid/6c6f676f4078"), "{local}");
        assert_eq!(decode("6c6f676f4078").unwrap(), "logo@x");
        assert!(decode("zz").is_none() && decode("é").is_none());
    }

    #[test]
    fn hostile_names_lose_their_tricks() {
        assert_eq!(file_name(Some("..\\..\\a\u{202e}fdp.exe")), "a fdp.exe");
        assert_eq!(file_name(Some("...")), "attachment");
        assert_eq!(file_name(Some("a:b?.txt")), "a_b_.txt");
        assert_eq!(plain("a\r\n\tb\u{200b}c"), "a b c");
    }

    #[test]
    fn broken_input_never_panics() {
        let seed = b"From: a <a@b>\r\nContent-Type: multipart/mixed; boundary=\"x\"\r\n\r\n--x\r\nContent-Type: text/html; charset=utf-7\r\nContent-Transfer-Encoding: base64\r\n\r\n=?&#\xff\xfe\r\n--x--";
        for end in 0..seed.len() {
            summarize(&seed[..end]);
            view(&seed[..end]);
            let mut flipped = seed.to_vec();
            flipped[end] ^= 0x55;
            summarize(&flipped);
            html_page(1, &flipped, Some("p/"));
        }
    }

    #[test]
    fn allowed_pictures_come_through_the_app() {
        let raw = b"Content-Type: text/html\r\n\r\n<style>p{background:URL( 'https://e.test/a' )}</style>\
            <img src=\"https://e.test/b\"><td background=\"//e.test/c\"><p style=\"background:url(&quot;http://e.test/d&quot;)\">x url(https://e.test/said)</p>\
            <a href=\"https://e.test/link\">y</a><i style=\"background:url(data:x)\">z</i>";
        let page = html_page(1, raw, Some("P/")).unwrap();
        for a in ["https://e.test/a", "https://e.test/b", "http://e.test/d"] {
            assert!(!page.contains(a), "{page}");
            assert!(page.contains(&format!("P/{}", encode(a))), "{a} in {page}");
        }
        for same in [
            "https://e.test/link",
            "url(https://e.test/said)",
            "url(data:x)",
        ] {
            assert!(page.contains(same), "{same} in {page}");
        }
        assert!(
            html_page(1, raw, None)
                .unwrap()
                .contains("https://e.test/b")
        );
        // Broken or odd addresses are left to the policy.
        assert_eq!(through_css("P/", "a{b:url(https://x"), "a{b:url(https://x");
        assert_eq!(through_css("P/", "url(\u{130})url()"), "url(\u{130})url()");
    }
}
