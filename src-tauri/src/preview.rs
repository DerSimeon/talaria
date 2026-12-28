//! Looks into attachments. They come from strangers: nothing here is ever run or written to disk,
//! and whatever a file claims about its size is checked while reading.

use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::engine::Engine;
use crate::error::{Fail, Result};
use crate::message;

const MOST_ENTRIES: usize = 10_000;
/// Of one file, unpacked. Files are unpacked one at a time, into memory.
const MOST_BYTES: u64 = 100_000_000;
/// Archives inside archives.
const DEEPEST: usize = 3;
const LONGEST_PATH: usize = 1000;
const MOST_FOLDERS: usize = 40;
/// Longer texts are cut; the whole file can still be saved.
const MOST_TEXT: usize = 1_000_000;

/// An attachment, or a file in an archive: `path` has the position of the entry at every level.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Spec {
    pub id: i64,
    pub index: usize,
    pub path: Vec<usize>,
}

pub struct File {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Markdown,
    Text,
    Code,
    Zip,
    Other,
}

#[derive(Debug, Serialize)]
pub struct Entry {
    index: usize,
    path: String,
    size: u64,
    folder: bool,
}

#[derive(Debug, Serialize)]
pub struct Shown {
    pub name: String,
    pub size: usize,
    pub kind: Kind,
    pub text: Option<String>,
    /// The text is only the beginning.
    pub cut: bool,
    /// Markdown as a page for a frame without scripts.
    pub page: Option<String>,
    pub entries: Vec<Entry>,
    /// Entries left out because their names point outside the archive.
    pub unsafe_names: usize,
}

/// Keeps the file on screen, because video asks for it piece by piece.
#[derive(Default)]
pub struct Viewer(Mutex<Option<(Spec, Arc<File>)>>);

impl Viewer {
    fn held(&self) -> std::sync::MutexGuard<'_, Option<(Spec, Arc<File>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn close(&self) {
        self.held().take();
    }

    pub async fn get(&self, core: &Engine, spec: &Spec) -> Result<Arc<File>> {
        if let Some((s, file)) = &*self.held()
            && s == spec
        {
            return Ok(file.clone());
        }
        let raw = core.raw(spec.id).await?;
        let wanted = spec.clone();
        let find = move || find(&raw, &wanted);
        let file = tauri::async_runtime::spawn_blocking(find)
            .await
            .map_err(|_| damaged())??;
        let file = Arc::new(file);
        *self.held() = Some((spec.clone(), file.clone()));
        Ok(file)
    }
}

fn damaged() -> Fail {
    Fail::other("This file is damaged and cannot be opened.")
}

fn find(raw: &[u8], spec: &Spec) -> Result<File> {
    let (name, bytes) = message::attachment(raw, spec.index)
        .ok_or_else(|| Fail::other("This attachment could not be read."))?;
    let mut file = File { name, bytes };
    if spec.path.len() > DEEPEST {
        return Err(Fail::other(format!(
            "Archives are only opened {DEEPEST} levels deep. Save this one to look inside."
        )));
    }
    for index in &spec.path {
        file = guarded(|| unpack(&file.bytes, *index))?;
    }
    Ok(file)
}

/// A bug in a parser must cost one preview, not the app.
fn guarded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(damaged()))
}

fn archive(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>> {
    let many = || {
        Fail::other(format!(
            "This archive has more than {MOST_ENTRIES} files. Save it to look inside."
        ))
    };
    // Counted before the archive is read, which reserves memory for every entry.
    let entries = bytes.windows(4).filter(|w| w == b"PK\x01\x02");
    if entries.take(2 * MOST_ENTRIES + 1).count() > 2 * MOST_ENTRIES {
        return Err(many());
    }
    let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| damaged())?;
    if zip.len() > MOST_ENTRIES {
        return Err(many());
    }
    Ok(zip)
}

/// The path of an entry if it stays inside the archive.
fn safe_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.trim_end_matches('/').split(['/', '\\']).collect();
    let fine = name.len() <= LONGEST_PATH
        && parts.len() <= MOST_FOLDERS
        && !name.contains(['\0', ':'])
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != "..");
    fine.then(|| {
        let parts: Vec<String> = parts.into_iter().map(message::plain).collect();
        parts.join("/")
    })
}

fn unpack(bytes: &[u8], index: usize) -> Result<File> {
    let mut zip = archive(bytes)?;
    let entry = zip.by_index_raw(index).map_err(|_| damaged())?;
    if entry.encrypted() {
        return Err(Fail::other(
            "This file is protected with a password. Save the archive to open it.",
        ));
    }
    drop(entry);
    let entry = zip.by_index(index).map_err(|_| {
        Fail::other(
            "This file is packed in a way Talaria cannot read. Save the archive to open it.",
        )
    })?;
    let path = entry.name().ok().and_then(|n| safe_path(&n));
    let path = path.filter(|_| entry.is_file()).ok_or_else(damaged)?;
    let mut out = Vec::new();
    entry
        .take(MOST_BYTES + 1)
        .read_to_end(&mut out)
        .map_err(|_| damaged())?;
    if out.len() as u64 > MOST_BYTES {
        return Err(Fail::other(format!(
            "This file is larger than {} MB unpacked. Save the archive to open it.",
            MOST_BYTES / 1_000_000
        )));
    }
    Ok(File {
        name: message::file_name(Some(&path)),
        bytes: out,
    })
}

fn list(bytes: &[u8]) -> Result<(Vec<Entry>, usize)> {
    let mut zip = archive(bytes)?;
    let (mut all, mut unsafe_names) = (Vec::new(), 0);
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|_| damaged())?;
        match entry.name().ok().and_then(|n| safe_path(&n)) {
            Some(path) => all.push(Entry {
                index,
                path,
                size: entry.size(),
                folder: entry.is_dir(),
            }),
            None => unsafe_names += 1,
        }
    }
    Ok((all, unsafe_names))
}

const CODE: &[&str] = &[
    "asm",
    "bash",
    "bat",
    "c",
    "cc",
    "cfg",
    "clj",
    "cmd",
    "conf",
    "cpp",
    "cs",
    "css",
    "dart",
    "diff",
    "elm",
    "erl",
    "ex",
    "exs",
    "fs",
    "go",
    "gradle",
    "graphql",
    "h",
    "hpp",
    "hs",
    "htm",
    "html",
    "ini",
    "java",
    "jl",
    "js",
    "json",
    "jsonc",
    "jsx",
    "kt",
    "less",
    "lua",
    "m",
    "mjs",
    "ml",
    "nix",
    "patch",
    "php",
    "pl",
    "properties",
    "proto",
    "ps1",
    "py",
    "r",
    "rb",
    "rs",
    "sass",
    "scala",
    "scss",
    "sh",
    "sql",
    "svelte",
    "swift",
    "tf",
    "toml",
    "ts",
    "tsx",
    "vb",
    "vue",
    "xml",
    "xsd",
    "xsl",
    "yaml",
    "yml",
    "zig",
];

/// What a file is shown as, and the only type it is ever served with.
fn kind(file: &File) -> (Kind, &'static str) {
    let name = file.name.to_lowercase();
    let end = name.rsplit_once('.').map_or("", |(_, e)| e);
    match end {
        "png" => (Kind::Image, "image/png"),
        "jpg" | "jpeg" | "jfif" => (Kind::Image, "image/jpeg"),
        "gif" => (Kind::Image, "image/gif"),
        "webp" => (Kind::Image, "image/webp"),
        "avif" => (Kind::Image, "image/avif"),
        "bmp" => (Kind::Image, "image/bmp"),
        "ico" => (Kind::Image, "image/x-icon"),
        // Shown as an image, where scripts in it never run.
        "svg" => (Kind::Image, "image/svg+xml"),
        "mp4" | "m4v" | "mov" => (Kind::Video, "video/mp4"),
        "webm" => (Kind::Video, "video/webm"),
        "ogv" => (Kind::Video, "video/ogg"),
        "mp3" => (Kind::Audio, "audio/mpeg"),
        "wav" => (Kind::Audio, "audio/wav"),
        "m4a" => (Kind::Audio, "audio/mp4"),
        "aac" => (Kind::Audio, "audio/aac"),
        "flac" => (Kind::Audio, "audio/flac"),
        "ogg" | "oga" | "opus" => (Kind::Audio, "audio/ogg"),
        "weba" => (Kind::Audio, "audio/webm"),
        "pdf" => (Kind::Pdf, ""),
        "md" | "markdown" => (Kind::Markdown, ""),
        "zip" => (Kind::Zip, ""),
        _ if CODE.contains(&end) => (Kind::Code, ""),
        _ if file.bytes.starts_with(b"\x89PNG") => (Kind::Image, "image/png"),
        _ if file.bytes.starts_with(b"\xff\xd8\xff") => (Kind::Image, "image/jpeg"),
        _ if file.bytes.starts_with(b"%PDF-") => (Kind::Pdf, ""),
        "txt" | "log" | "csv" | "tsv" | "ics" | "vcf" | "eml" | "srt" => (Kind::Text, ""),
        _ if reads_as_text(&file.bytes) => (Kind::Text, ""),
        _ => (Kind::Other, ""),
    }
}

fn reads_as_text(bytes: &[u8]) -> bool {
    let utf16 = bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff");
    utf16 || (!bytes.is_empty() && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok())
}

/// The type for the frame that shows it. Only what plays or draws itself is served at all.
pub fn media(file: &File) -> Option<&'static str> {
    let (kind, mime) = kind(file);
    matches!(kind, Kind::Image | Kind::Video | Kind::Audio).then_some(mime)
}

fn text(bytes: &[u8]) -> (String, bool) {
    // Four bytes a character at most, so nothing that would be shown is left out.
    let part = &bytes[..bytes.len().min(4 * MOST_TEXT)];
    let wide = |read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = part[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| read(*c))
            .collect();
        String::from_utf16_lossy(&units)
    };
    let all = if part.starts_with(b"\xff\xfe") {
        wide(u16::from_le_bytes)
    } else if part.starts_with(b"\xfe\xff") {
        wide(u16::from_be_bytes)
    } else {
        match std::str::from_utf8(part) {
            Ok(s) => s.trim_start_matches('\u{feff}').into(),
            // Cut in the middle of a character.
            Err(e) if e.error_len().is_none() && part.len() < bytes.len() => {
                String::from_utf8_lossy(&part[..e.valid_up_to()]).into()
            }
            // Older Western files. Wrong for others, but the letters without accents are right.
            Err(_) => part.iter().map(|b| *b as char).collect(),
        }
    };
    match all.char_indices().nth(MOST_TEXT) {
        Some((at, _)) => (all[..at].into(), true),
        None => (all, part.len() < bytes.len()),
    }
}

pub fn markdown(text: &str) -> String {
    use pulldown_cmark::{Options, Parser, html};
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(text, options));
    // Pictures would have to come from the internet, which would tell somebody that this was opened.
    let clean = ammonia::Builder::default()
        .rm_tags(["img"])
        .add_tags(["input"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .url_schemes(["http", "https", "mailto"].into())
        .url_relative(ammonia::UrlRelative::Deny)
        .set_tag_attribute_value("a", "target", "_blank")
        .clean(&out)
        .to_string();
    message::frame(
        "body{padding:1.5rem 2rem;max-width:46rem;margin:auto}pre,code{font-family:Consolas,monospace;font-size:.93em;background:#f3f3f4}\
         pre{padding:.8rem;overflow-x:auto}blockquote{margin:0;border-left:3px solid #ccc;padding-left:1rem}\
         table{border-collapse:collapse}td,th{border:1px solid #ccc;padding:.3rem .6rem}",
        &clean,
    )
}

pub fn show(file: &File) -> Result<Shown> {
    guarded(|| {
        let (kind, _) = kind(file);
        let mut shown = Shown {
            name: file.name.clone(),
            size: file.bytes.len(),
            kind,
            text: None,
            cut: false,
            page: None,
            entries: Vec::new(),
            unsafe_names: 0,
        };
        match kind {
            Kind::Zip => (shown.entries, shown.unsafe_names) = list(&file.bytes)?,
            Kind::Text | Kind::Code | Kind::Markdown => {
                let (all, cut) = text(&file.bytes);
                shown.cut = cut;
                if kind == Kind::Markdown {
                    shown.page = Some(markdown(&all));
                } else {
                    shown.text = Some(all);
                }
            }
            _ => {}
        }
        Ok(shown)
    })
}

/// The part of a file a player asks for, with its position. Never everything at once.
pub fn range(header: &str, len: usize) -> Option<(usize, usize)> {
    const PIECE: usize = 4_000_000;
    let (from, to) = header.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.parse::<usize>(), to.parse::<usize>()) {
        (Ok(a), Ok(b)) => (a, b.saturating_add(1)),
        (Ok(a), Err(_)) => (a, len),
        (Err(_), Ok(last)) => (len.saturating_sub(last), len),
        _ => return None,
    };
    let to = to.min(len).min(from.saturating_add(PIECE));
    (from < to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::{SimpleFileOptions, ZipWriter};

    fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            let how =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file(*name, how).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn file(name: &str, bytes: &[u8]) -> File {
        File {
            name: name.into(),
            bytes: bytes.into(),
        }
    }

    fn mail(name: &str, bytes: &[u8]) -> Vec<u8> {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        format!("From: a@x.test\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhi\r\n--b\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{data}\r\n--b--\r\n").into_bytes()
    }

    fn at(path: &[usize]) -> Spec {
        Spec {
            id: 1,
            index: 0,
            path: path.into(),
        }
    }

    #[test]
    fn archives_are_listed_and_opened() {
        let inner = zipped(&[("deep.txt", b"found")]);
        let z = zipped(&[("docs/read me.md", b"# Hi"), ("inner.zip", &inner)]);
        let raw = mail("all.zip", &z);
        let shown = show(&find(&raw, &at(&[])).unwrap()).unwrap();
        assert_eq!(shown.kind, Kind::Zip);
        let paths: Vec<_> = shown.entries.iter().map(|e| &*e.path).collect();
        assert_eq!(paths, ["docs/read me.md", "inner.zip"]);
        let md = find(&raw, &at(&[0])).unwrap();
        assert_eq!(md.name, "read me.md");
        assert!(show(&md).unwrap().page.unwrap().contains("<h1>Hi</h1>"));
        assert_eq!(find(&raw, &at(&[1, 0])).unwrap().bytes, b"found");
        assert!(find(&raw, &at(&[9])).is_err());
    }

    #[test]
    fn names_that_leave_the_archive_are_refused() {
        let bad = [
            "../up.txt",
            "a/../../b",
            "/etc/passwd",
            "C:/x.txt",
            "a\\..\\..\\b",
            "\\\\host\\share",
            "x:stream",
        ];
        for name in bad {
            assert_eq!(safe_path(name), None, "{name}");
        }
        assert_eq!(safe_path("a/b/"), Some("a/b".into()));
        let z = zipped(&[("../up.txt", b"x"), ("ok.txt", b"y")]);
        let shown = show(&file("a.zip", &z)).unwrap();
        assert_eq!((shown.entries.len(), shown.unsafe_names), (1, 1));
        assert!(unpack(&z, 0).is_err(), "not by its number either");
        assert_eq!(unpack(&z, 1).unwrap().bytes, b"y");
    }

    #[test]
    fn bombs_do_not_go_off() {
        // A lot of nothing: small packed, over the limit unpacked.
        let zeros = vec![0; MOST_BYTES as usize + 1];
        let z = zipped(&[("zeros", &zeros)]);
        assert!(z.len() < 200_000);
        drop(zeros);
        assert!(unpack(&z, 0).err().unwrap().message.contains("100 MB"));
        // The same with a header that claims to be tiny.
        let mut lying = z.clone();
        let size = (MOST_BYTES as u32 + 1).to_le_bytes();
        while let Some(i) = lying.windows(4).position(|w| w == size) {
            lying[i..i + 4].copy_from_slice(&5u32.to_le_bytes());
        }
        assert!(unpack(&lying, 0).map_or(0, |f| f.bytes.len()) <= MOST_BYTES as usize);

        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..=MOST_ENTRIES {
            z.start_file(format!("{i}"), SimpleFileOptions::default())
                .unwrap();
        }
        let many = z.finish().unwrap().into_inner();
        assert!(show(&file("a.zip", &many)).is_err());

        let mut nested = zipped(&[("x.txt", b"x")]);
        for _ in 0..DEEPEST {
            nested = zipped(&[("n.zip", &nested)]);
        }
        let raw = mail("n.zip", &nested);
        assert!(find(&raw, &at(&[0; DEEPEST])).is_ok());
        assert!(find(&raw, &at(&[0; DEEPEST + 1])).is_err());
    }

    #[test]
    fn damaged_archives_fail_quietly() {
        let good = zipped(&[("a.txt", b"some text that is long enough"), ("b/c", b"y")]);
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0xff;
            if let Ok(s) = show(&file("a.zip", &bad)) {
                for e in s.entries {
                    let _ = guarded(|| unpack(&bad, e.index));
                }
            }
            let _ = show(&file("a.zip", &good[..i]));
        }
    }

    #[test]
    fn files_are_shown_as_what_they_are() {
        let is = |name: &str, bytes: &[u8]| kind(&file(name, bytes)).0;
        assert_eq!(is("A.PNG", b""), Kind::Image);
        assert_eq!(is("noname", b"\x89PNG.."), Kind::Image);
        assert_eq!(is("main.rs", b"fn"), Kind::Code);
        assert_eq!(is("LICENSE", b"plain"), Kind::Text);
        assert_eq!(is("setup.exe", b"MZ\0\0"), Kind::Other);
        assert_eq!(is("page.html", b"<script>"), Kind::Code);
        assert_eq!(
            media(&file("page.html", b"<script>")),
            None,
            "never as a page"
        );
        assert_eq!(media(&file("x.pdf", b"")), None);

        assert_eq!(text(b"\xff\xfeh\0i\0"), ("hi".into(), false));
        assert_eq!(text(b"caf\xe9"), ("caf\u{e9}".into(), false));
        let long = "\u{e4}".repeat(MOST_TEXT + 5);
        let (cut, was_cut) = text(long.as_bytes());
        assert_eq!((cut.chars().count(), was_cut), (MOST_TEXT, true));
        let page =
            markdown("[x](javascript:1) ![p](https://e.test/p) <script>1</script>\n\n- [x] ok");
        let bad = ["javascript:", "<script", "<img", "e.test"];
        assert!(bad.iter().all(|b| !page.contains(b)), "{page}");
    }

    #[test]
    fn players_get_the_part_they_ask_for() {
        assert_eq!(range("bytes=0-", 10), Some((0, 10)));
        assert_eq!(range("bytes=2-4", 10), Some((2, 5)));
        assert_eq!(range("bytes=-3", 10), Some((7, 10)));
        assert_eq!(range("bytes=0-", 9_000_000), Some((0, 4_000_000)));
        for bad in ["bytes=10-", "bytes=5-2", "bytes=x", "", "bytes=-"] {
            assert_eq!(range(bad, 10), None, "{bad}");
        }
        assert_eq!(range("bytes=0-18446744073709551615", 10), Some((0, 10)));
    }
}
