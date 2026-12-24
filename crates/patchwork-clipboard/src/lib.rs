//! The system clipboard for Patchwork: copy and paste of text, pictures and files, and the primary
//! selection on Linux.
//!
//! On Linux the clipboard is served from a thread of its own, through the data-control protocol on
//! Wayland and ICCCM selections on X11, so a copy lands without a focused window and a paste never
//! blocks the window while another app sends what it copied. Everywhere else, and on a Wayland
//! compositor without data control, it is gpui's clipboard, as it is in the moment before that
//! thread is ready.

use gpui::{App, ClipboardItem, Global, Task};

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod linux;

/// The app's clipboard: the native one where it runs, else gpui's.
#[derive(Debug, Default)]
struct Clipboard {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    native: Option<linux::Native>,
}

impl Global for Clipboard {}

/// Starts the clipboard. Call once, as the app starts, before anything copies or pastes.
pub fn init(cx: &mut App) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        let server = match cx.compositor_name() {
            "Wayland" => Some(linux::Server::Wayland),
            "X11" => Some(linux::Server::X11),
            _ => None,
        };
        let native = server.and_then(|server| match linux::Native::start(server) {
            Ok(native) => Some(native),
            Err(e) => {
                log::warn!(error:% = e; "could not start the clipboard: {{error}}");
                None
            }
        });
        if native.is_some() {
            // On X11 what Patchwork copied goes when it quits unless a clipboard manager takes it.
            cx.on_app_quit(|cx| {
                if let Some(native) = cx
                    .try_global::<Clipboard>()
                    .and_then(|clipboard| clipboard.native.as_ref())
                {
                    native.hand_over();
                }
                async {}
            })
            .detach();
        }
        cx.set_global(Clipboard { native });
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    cx.set_global(Clipboard::default());
}

/// Puts `item` on the clipboard.
pub fn write(item: ClipboardItem, cx: &App) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if let Some(native) = native(cx, linux::Selection::Clipboard) {
        native.send(linux::Request::Write(linux::Selection::Clipboard, item));
        return;
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the fallback where Patchwork's own clipboard doesn't run"
    )]
    cx.write_to_clipboard(item);
}

/// Puts `text` on the clipboard.
pub fn write_text(text: impl Into<String>, cx: &App) {
    write(ClipboardItem::new_string(text.into()), cx);
}

/// What the clipboard holds, or `None` when it's empty or the app holding it didn't send it.
pub fn read(cx: &App) -> Task<Option<ClipboardItem>> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if let Some(native) = native(cx, linux::Selection::Clipboard) {
        let (reply, item) = futures::channel::oneshot::channel();
        native.send(linux::Request::Read(linux::Selection::Clipboard, reply));
        return cx
            .foreground_executor()
            .spawn(async move { item.await.ok().flatten() });
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "the fallback where Patchwork's own clipboard doesn't run"
    )]
    let read = cx.read_from_clipboard_async();
    cx.foreground_executor()
        .spawn(async move { read.await.ok().flatten() })
}

/// The text on the clipboard, or `None` when it holds none. Copied files read as their paths, one
/// per line.
pub fn read_text(cx: &App) -> Task<Option<String>> {
    let item = read(cx);
    cx.foreground_executor()
        .spawn(async move { item.await.and_then(|item| item.text()) })
}

/// Puts `text` in the primary selection, which a middle click pastes. Only Linux has one.
pub fn write_primary(text: impl Into<String>, cx: &App) {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        let item = ClipboardItem::new_string(text.into());
        if let Some(native) = native(cx, linux::Selection::Primary) {
            native.send(linux::Request::Write(linux::Selection::Primary, item));
            return;
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the fallback where Patchwork's own clipboard doesn't run"
        )]
        cx.write_to_primary(item);
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let _ = (text.into(), cx);
}

/// The text in the primary selection, or `None` when it holds none or the platform has none.
pub fn read_primary(cx: &App) -> Task<Option<String>> {
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        if let Some(native) = native(cx, linux::Selection::Primary) {
            let (reply, item) = futures::channel::oneshot::channel();
            native.send(linux::Request::Read(linux::Selection::Primary, reply));
            return cx
                .foreground_executor()
                .spawn(async move { item.await.ok().flatten().and_then(|item| item.text()) });
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "the fallback where Patchwork's own clipboard doesn't run"
        )]
        Task::ready(cx.read_from_primary().and_then(|item| item.text()))
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = cx;
        Task::ready(None)
    }
}

/// The clipboard thread, when it runs and serves `selection`.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn native(cx: &App, selection: linux::Selection) -> Option<&linux::Native> {
    cx.try_global::<Clipboard>()?
        .native
        .as_ref()
        .filter(|native| native.ready.serves(selection))
}
