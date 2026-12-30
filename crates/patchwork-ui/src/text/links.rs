//! Where a click on a link in the chat's text goes.
//!
//! A web or mail address goes to the browser or mail client, a file a reply names to the window,
//! which shows it in its file panel, a file or folder a message names to the system's own app,
//! and a chat a message names to the window, which opens it.

use std::fmt::Write as _;
use std::rc::Rc;

use gpui::{App, Global, Window};

/// What opens a file a link names, given its path.
type OpenFile = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// What opens a file a link names. The window that shows files sets it.
struct FileOpener(OpenFile);

impl Global for FileOpener {}

/// What opens a chat a link names, given its id. The window that shows chats sets it.
struct ChatOpener(OpenFile);

impl Global for ChatOpener {}

/// The scheme of a link to a chat, followed by its id.
pub const CHAT_SCHEME: &str = "patchwork-chat:";

/// The scheme of a link that opens a file or folder in the system's own app, followed by its
/// path with the bytes outside `A-Z a-z 0-9 / - _ . ~` written as `%XX`.
pub const SYSTEM_SCHEME: &str = "patchwork-open:";

/// A link that opens `path` in the system's own app.
#[must_use]
pub fn system_link(path: &str) -> String {
    let mut url = String::from(SYSTEM_SCHEME);
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            url.push(char::from(b));
        } else {
            let _ = write!(url, "%{b:02X}");
        }
    }
    url
}

/// The path a [`system_link`] opens, or `None` for any other address.
#[must_use]
pub fn system_path(url: &str) -> Option<String> {
    let encoded = url.strip_prefix(SYSTEM_SCHEME)?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut i = 0;
    while i < encoded.len() {
        let hex = (encoded[i] == b'%')
            .then(|| encoded.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let Some(b) = hex {
            bytes.push(b);
            i += 3;
        } else {
            bytes.push(encoded[i]);
            i += 1;
        }
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|p| !p.is_empty() && !p.starts_with(r"\\") && !p.starts_with("//"))
}

/// Sets what opens a file a link in the chat's text names, given its path without a line.
pub fn on_file_link(cx: &mut App, open: impl Fn(String, &mut Window, &mut App) + 'static) {
    cx.set_global(FileOpener(Rc::new(open)));
}

/// Sets what opens a chat a link in the chat's text names, given its id.
pub fn on_chat_link(cx: &mut App, open: impl Fn(String, &mut Window, &mut App) + 'static) {
    cx.set_global(ChatOpener(Rc::new(open)));
}

/// The id of the chat a link names, or `None` for any other address.
#[must_use]
pub fn chat_link(url: &str) -> Option<&str> {
    url.strip_prefix(CHAT_SCHEME).filter(|id| !id.is_empty())
}

/// Whether `url` is a web or mail address, which the browser or mail client opens.
#[must_use]
pub fn is_web(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
}

/// The path a link to a file names, without the line it points at.
///
/// A file link reads as `src/main.rs`, `/home/me/app/main.rs`, `C:\me\app\main.rs` or
/// `file:///home/me/app/main.rs`, with a line as `#L12`, `:12` or `:12:4`. `None`
/// for a web address, an anchor or any other kind of address.
#[must_use]
pub fn file_link(url: &str) -> Option<String> {
    let url = url.trim();
    let from_file_url = url.starts_with("file://");
    let path = url.strip_prefix("file://").unwrap_or(url);
    let path = if from_file_url {
        path.strip_prefix("localhost").unwrap_or(path)
    } else {
        path
    };
    let path = path.split_once('#').map_or(path, |(path, _)| path);
    let mut path = strip_line(path).replace("%20", " ");
    if from_file_url && path.strip_prefix('/').is_some_and(has_windows_drive) {
        path.remove(0);
    }
    // Anything left with a colon outside a leading Windows drive prefix (`C:\` or `C:/`) names a
    // scheme (`javascript:`, `vscode:`), and `www.` a site without its `https://`, not a file.
    let no_scheme = if has_windows_drive(&path) {
        !path[2..].contains(':')
    } else {
        !path.contains(':')
    };
    let file = !path.is_empty() && no_scheme && !path.starts_with('?') && !path.starts_with("www.");
    file.then_some(path)
}

fn has_windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

/// `path` without a trailing `:line` or `:line:column`.
fn strip_line(path: &str) -> &str {
    let mut path = path;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
                path = head;
            }
            _ => break,
        }
    }
    path
}

/// Whether a click on `url` can open something, optionally permitting [`SYSTEM_SCHEME`] links
/// for trusted internal user-attachment chips.
#[must_use]
pub fn clickable_with_system(url: &str, allow_system: bool) -> bool {
    is_web(url)
        || file_link(url).is_some()
        || chat_link(url).is_some()
        || (allow_system && system_path(url).is_some())
}

/// Opens `url` in what shows that kind of address, disallowing [`SYSTEM_SCHEME`] links.
pub fn open_link(url: &str, window: &mut Window, cx: &mut App) {
    open_link_with_system(url, false, window, cx);
}

/// Opens `url` in what shows that kind of address.
///
/// A web or mail address goes to the browser or mail client, a file to the window's file panel,
/// a [`system_link`] to the system's own app (only when `allow_system` is true) and a chat to
/// the window. Any other address does nothing.
pub fn open_link_with_system(url: &str, allow_system: bool, window: &mut Window, cx: &mut App) {
    if is_web(url) {
        crate::open_url(url, cx);
    } else if allow_system && let Some(path) = system_path(url) {
        crate::open_with_system(std::path::Path::new(&path), cx);
    } else if let Some(id) = chat_link(url)
        && let Some(open) = cx.try_global::<ChatOpener>().map(|o| Rc::clone(&o.0))
    {
        open(id.to_owned(), window, cx);
    } else if let Some(path) = file_link(url)
        && let Some(open) = cx.try_global::<FileOpener>().map(|o| Rc::clone(&o.0))
    {
        open(path, window, cx);
    }
}
