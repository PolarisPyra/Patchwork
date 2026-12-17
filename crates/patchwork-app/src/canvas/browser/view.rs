//! The page in a view of the system's own in the window, on macOS.
//!
//! The view takes the mouse and, while it has focus, the keys. Those the page has no use for come
//! back to the window.

#![expect(unsafe_code, reason = "the window is given a view of the system's")]
// Rust guideline compliant 2026-10-09

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, App, Bounds, Focusable as _, KeyDownEvent, Keystroke, NativeView, Pixels, Window,
    div, prelude::*,
};
use patchwork_ui::theme;
use patchwork_webview::{Display, Edit, Target};

use super::{BrowserPane, Heard};

/// The page in front in the window, which the browser gets back when this is dropped.
pub(super) struct Shown {
    display: Display,
    tell: UnboundedSender<Heard>,
    view: Option<(Target, NativeView)>,
}

impl Drop for Shown {
    fn drop(&mut self) {
        // The window lets go of the view before the browser takes it.
        self.view = None;
        self.display.detach();
    }
}

impl Shown {
    /// Puts the page in front of `display` in `window`.
    pub(super) fn new(
        display: &Display,
        tell: &UnboundedSender<Heard>,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<Self> {
        let mut this = Self {
            display: display.clone(),
            tell: tell.clone(),
            view: None,
        };
        this.borrow(window, cx)?;
        Ok(this)
    }

    /// Borrows the view of the page in front, when there is one.
    fn borrow(&mut self, window: &mut Window, cx: &mut App) -> anyhow::Result<()> {
        // The window lets go of the view it had first.
        self.view = None;
        let tell = self.tell.clone();
        let Some(target) = self.display.lend(move || {
            let _ = tell.unbounded_send(Heard::Changed);
        }) else {
            return Ok(());
        };
        // SAFETY: the view is a live one that the browser took out of its own window, and it
        // leaves it alone until the window has let go of it.
        let view = unsafe { NativeView::new(target.view(), window, cx) }?;
        view.set_background(theme(cx).bg_app, cx);
        self.view = Some((target, view));
        Ok(())
    }

    /// Takes the page off the window.
    pub(super) fn remove(self, _: &Window) {
        drop(self);
    }

    /// Shows the page that is in front now, when it is another one.
    pub(super) fn renew(&mut self, window: &mut Window, cx: &mut App) -> anyhow::Result<()> {
        if self.display.target().as_ref() == self.view.as_ref().map(|(target, _)| target) {
            return Ok(());
        }
        let focused = self
            .view
            .as_ref()
            .is_some_and(|(_, view)| view.focus_handle(cx).is_focused(window));
        self.borrow(window, cx)?;
        if focused && let Some((_, view)) = &self.view {
            view.focus_handle(cx).focus(window, cx);
        }
        Ok(())
    }

    /// The page for the next frame of the window.
    pub(super) fn frame(&self) -> Frame {
        Frame(self.view.as_ref().map(|(_, view)| view.clone()))
    }
}

/// The page in one frame of the window.
pub(super) struct Frame(Option<NativeView>);

impl Frame {
    /// Puts the page at `page`.
    pub(super) fn place(self, page: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> Placed {
        Placed(self.0.map(|view| {
            let mut view = div()
                .w(page.size.width)
                .h(page.size.height)
                .child(view)
                .into_any_element();
            view.prepaint_as_root(page.origin, page.size.into(), window, cx);
            view
        }))
    }
}

/// The page where it goes in a frame.
pub(super) struct Placed(Option<AnyElement>);

impl Placed {
    pub(super) fn paint(self, window: &mut Window, cx: &mut App) {
        if let Some(mut view) = self.0 {
            view.paint(window, cx);
        }
    }
}

impl BrowserPane {
    /// Gives the page the keys.
    pub(super) fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.shown.as_ref().and_then(|shown| shown.view.as_ref());
        let focus = view.map_or_else(|| self.focus.clone(), |(_, view)| view.focus_handle(cx));
        focus.focus(window, cx);
    }

    /// Does what the Edit menu of a browser does, as Patchwork has none whose keys the system
    /// would give to the page.
    pub(super) fn key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(shown) = &self.shown
            && let Some(edit) = edit_of(&e.keystroke)
        {
            shown.display.edit(edit);
            cx.stop_propagation();
        }
    }
}

/// What the keys of `stroke` do to a text.
fn edit_of(stroke: &Keystroke) -> Option<Edit> {
    let held = stroke.modifiers;
    if !held.platform || held.control || held.alt {
        return None;
    }
    match (stroke.key.as_str(), held.shift) {
        ("c", false) => Some(Edit::Copy),
        ("x", false) => Some(Edit::Cut),
        ("v", false) => Some(Edit::Paste),
        ("a", false) => Some(Edit::SelectAll),
        ("z", false) => Some(Edit::Undo),
        ("z", true) => Some(Edit::Redo),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use gpui::Keystroke;
    use patchwork_webview::Edit;

    use super::edit_of;

    #[test]
    fn command_keys_edit() {
        let edit = |keys| edit_of(&Keystroke::parse(keys).expect("keys gpui knows"));
        assert_eq!(edit("cmd-v"), Some(Edit::Paste));
        assert_eq!(edit("cmd-shift-z"), Some(Edit::Redo));
        assert_eq!(edit("v"), None);
        assert_eq!(edit("cmd-alt-v"), None);
    }
}
