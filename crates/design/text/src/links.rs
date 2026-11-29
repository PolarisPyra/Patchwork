//! Where a click on a link in the chat's text goes: a web or mail address to the browser or mail
//! client, and a file a reply names to the window, which shows it in its file panel.

// Rust guideline compliant 2026-11-28

use std::rc::Rc;

use gpui::{App, Global, Window};

/// What opens a file a link names, given its path.
type OpenFile = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// What opens a file a link names. The window that shows files sets it.
struct FileOpener(OpenFile);

impl Global for FileOpener {}

/// Sets what opens a file a link in the chat's text names, given its path without a line.
pub fn on_file_link(cx: &mut App, open: impl Fn(String, &mut Window, &mut App) + 'static) {
    cx.set_global(FileOpener(Rc::new(open)));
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
/// A file link reads as `src/main.rs`, `/home/me/app/main.rs` or
/// `file:///home/me/app/main.rs`, with a line as `#L12`, `:12` or `:12:4`. `None`
/// for a web address, an anchor or any other kind of address.
#[must_use]
pub fn file_link(url: &str) -> Option<String> {
    let url = url.trim();
    let path = url.strip_prefix("file://").unwrap_or(url);
    let path = path.split_once('#').map_or(path, |(path, _)| path);
    let path = strip_line(path).replace("%20", " ");
    // Anything left with a colon names a scheme (`javascript:`, `vscode:`), and `www.` a site
    // without its `https://`, not a file.
    let file = !path.is_empty()
        && !path.contains(':')
        && !path.starts_with('?')
        && !path.starts_with("www.");
    file.then_some(path)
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

/// Whether a click on `url` can open something: a web or mail address, or a file.
#[must_use]
pub fn clickable(url: &str) -> bool {
    is_web(url) || file_link(url).is_some()
}

/// Opens `url`: a web or mail address in the browser or mail client, a file in the window's file
/// panel. Does nothing for any other kind of address.
pub fn open_link(url: &str, window: &mut Window, cx: &mut App) {
    if is_web(url) {
        cx.open_url(url);
    } else if let Some(path) = file_link(url)
        && let Some(open) = cx.try_global::<FileOpener>().map(|o| Rc::clone(&o.0))
    {
        open(path, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{clickable, file_link, is_web};

    #[test]
    fn web_and_mail_addresses_are_web() {
        assert!(is_web("https://example.com"));
        assert!(is_web("HTTP://example.com"));
        assert!(is_web("mailto:me@example.com"));
        assert!(!is_web("ftp://example.com"));
        assert!(!is_web("src/main.rs"));
    }

    #[test]
    fn file_links_drop_their_line() {
        assert_eq!(file_link("src/main.rs").as_deref(), Some("src/main.rs"));
        assert_eq!(file_link("src/main.rs:12").as_deref(), Some("src/main.rs"));
        assert_eq!(
            file_link("src/main.rs:12:4").as_deref(),
            Some("src/main.rs")
        );
        assert_eq!(file_link("src/main.rs#L12").as_deref(), Some("src/main.rs"));
        assert_eq!(
            file_link("file:///home/me/My%20App/main.rs").as_deref(),
            Some("/home/me/My App/main.rs")
        );
    }

    #[test]
    fn other_addresses_are_not_files() {
        for url in [
            "https://example.com",
            "javascript:alert(1)",
            "vscode:open",
            "www.example.com",
            "#top",
            "?q=1",
            "",
        ] {
            assert_eq!(file_link(url), None, "{url}");
        }
    }

    #[test]
    fn clickable_is_web_or_file() {
        assert!(clickable("https://example.com"));
        assert!(clickable("README.md"));
        assert!(!clickable("javascript:alert(1)"));
    }
}
