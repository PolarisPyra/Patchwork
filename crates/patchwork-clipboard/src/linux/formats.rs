//! What goes on the clipboard and what comes off it: the formats Patchwork offers for an item,
//! the ones it takes from another app's offer, and the item it builds from their bytes.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, Image, ImageFormat};

/// UTF-8 text as Wayland apps name it, and the name most of them look for first.
pub(crate) const UTF8_PLAIN: &str = "text/plain;charset=utf-8";
/// UTF-8 text as X11 apps name it.
pub(crate) const UTF8_STRING: &str = "UTF8_STRING";
/// Latin-1 text, X11's oldest text format.
pub(crate) const STRING: &str = "STRING";
/// Text in whatever encoding the owner likes; Patchwork answers it with UTF-8.
pub(crate) const TEXT: &str = "TEXT";
const PLAIN: &str = "text/plain";
const URI_LIST: &str = "text/uri-list";
/// Files as GNOME's and KDE's file managers copy them, with the cut or copy on the first line.
const GNOME_FILES: &str = "x-special/gnome-copied-files";

/// The text formats Patchwork reads, best first.
const TEXT_PICKS: [&str; 5] = [UTF8_PLAIN, UTF8_STRING, PLAIN, TEXT, STRING];

/// Which of the two selections a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    /// The clipboard, which Copy and Paste use.
    Clipboard,
    /// The primary selection, which selecting text sets and a middle click pastes.
    Primary,
}

/// A format Patchwork offers and the bytes it answers with. Formats with the same bytes share
/// them.
pub(crate) type Target = (String, Arc<[u8]>);

/// The formats an item is offered in, in the order other apps should prefer them.
pub(crate) fn encode(item: &ClipboardItem) -> Vec<Target> {
    let mut targets = Vec::new();
    let mut text = String::new();
    let mut paths = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::String(string) => text.push_str(&string.text),
            ClipboardEntry::Image(image) => {
                if !image.bytes.is_empty() {
                    let bytes: Arc<[u8]> = Arc::from(image.bytes.as_slice());
                    targets.push((image.format.mime_type().to_owned(), bytes));
                }
            }
            ClipboardEntry::ExternalPaths(list) => paths.extend(list.0.iter().cloned()),
        }
    }
    if !paths.is_empty() {
        let uris: Vec<String> = paths.iter().map(|path| file_uri(path)).collect();
        let list: Arc<[u8]> = Arc::from(format!("{}\r\n", uris.join("\r\n")).into_bytes());
        let gnome: Arc<[u8]> = Arc::from(format!("copy\n{}", uris.join("\n")).into_bytes());
        targets.insert(0, (GNOME_FILES.to_owned(), gnome));
        targets.insert(0, (URI_LIST.to_owned(), list));
        if text.is_empty() {
            let shown: Vec<String> = paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            text = shown.join("\n");
        }
    }
    if !text.is_empty() {
        // ASCII reads the same in Latin-1, so it shares the bytes.
        let latin1 = if text.is_ascii() { None } else { latin1(&text) };
        let ascii = text.is_ascii();
        let utf8: Arc<[u8]> = Arc::from(text.into_bytes());
        for name in [UTF8_PLAIN, PLAIN, UTF8_STRING, TEXT] {
            targets.push((name.to_owned(), Arc::clone(&utf8)));
        }
        if ascii {
            targets.push((STRING.to_owned(), utf8));
        } else if let Some(latin1) = latin1 {
            targets.push((STRING.to_owned(), Arc::from(latin1)));
        }
    }
    targets
}

/// Text as Latin-1, when every character has a Latin-1 byte.
fn latin1(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| u8::try_from(u32::from(c)).ok())
        .collect()
}

/// The formats to fetch from another app's offer, in the order to fetch them: its files, else its
/// picture, then its text unless it offered files. The primary selection is read as text only.
pub(crate) fn plan(offered: &[String], selection: Selection) -> Vec<&str> {
    let mut picked = Vec::new();
    let find = |want: &str| {
        offered
            .iter()
            .find(|name| same_mime(name, want))
            .map(String::as_str)
    };
    let mut files = false;
    if selection == Selection::Clipboard {
        if let Some(name) = find(GNOME_FILES).or_else(|| find(URI_LIST)) {
            picked.push(name);
            files = true;
        } else if let Some(name) = find("image/png").or_else(|| {
            offered
                .iter()
                .find(|name| ImageFormat::from_mime_type(name).is_some())
                .map(String::as_str)
        }) {
            picked.push(name);
        }
    }
    if !files && let Some(name) = TEXT_PICKS.iter().find_map(|want| find(want)) {
        picked.push(name);
    }
    picked
}

/// Whether two format names are the same, ignoring case and spaces around a parameter, as
/// `text/plain; charset=UTF-8` and `text/plain;charset=utf-8` are.
fn same_mime(name: &str, want: &str) -> bool {
    let mut name = name.bytes().filter(|b| *b != b' ');
    let mut want = want.bytes();
    loop {
        match (name.next(), want.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(&b) => {}
            _ => return false,
        }
    }
}

/// The item made from the formats fetched by [`plan`], each with the bytes another app sent.
/// Files come first, then a picture, then text; a copy of files with no text of its own gets
/// their paths as text, one per line, for the places that paste text only.
pub(crate) fn decode(parts: Vec<(String, Vec<u8>)>) -> Option<ClipboardItem> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut image = None;
    let mut text = None;
    for (name, bytes) in parts {
        if bytes.is_empty() {
            continue;
        }
        if same_mime(&name, GNOME_FILES) {
            paths.extend(
                uri_lines(&bytes)
                    .skip_while(|line| *line == "copy" || *line == "cut")
                    .filter_map(file_path),
            );
        } else if same_mime(&name, URI_LIST) {
            paths.extend(uri_lines(&bytes).filter_map(file_path));
        } else if let Some(format) = ImageFormat::from_mime_type(&name) {
            image = Some(Image::from_bytes(format, bytes));
        } else {
            text = Some(decode_text(&name, bytes));
        }
    }
    let mut entries = Vec::new();
    if !paths.is_empty() {
        if text.is_none() {
            let shown: Vec<String> = paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            text = Some(shown.join("\n"));
        }
        entries.push(ClipboardEntry::ExternalPaths(ExternalPaths(paths.into())));
    }
    if let Some(image) = image {
        entries.push(ClipboardEntry::Image(image));
    }
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        entries.push(ClipboardEntry::String(ClipboardString::new(text)));
    }
    (!entries.is_empty()).then_some(ClipboardItem { entries })
}

/// Text in the encoding its format names: Latin-1 for `STRING`, UTF-8 for the rest, with any
/// invalid bytes replaced and the trailing NULs some X11 apps send dropped.
pub(crate) fn decode_text(name: &str, bytes: Vec<u8>) -> String {
    let mut text = if name == STRING {
        bytes.iter().map(|b| char::from(*b)).collect()
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        }
    };
    let kept = text.trim_end_matches('\0').len();
    text.truncate(kept);
    text
}

/// The lines of a URI list, without the comments and blank lines it may hold.
fn uri_lines(bytes: &[u8]) -> impl Iterator<Item = &str> {
    std::str::from_utf8(bytes)
        .unwrap_or_default()
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// The local path a `file:` URI names, for a URI with no host or with `localhost`.
fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None;
    }
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = bytes
                .get(i + 1..i + 3)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            decoded.push(byte);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(OsString::from_vec(decoded)))
}

/// A path as a `file://` URI, with every byte outside the unreserved set and `/` escaped.
fn file_uri(path: &std::path::Path) -> String {
    use std::fmt::Write as _;
    use std::os::unix::ffi::OsStrExt as _;
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}
