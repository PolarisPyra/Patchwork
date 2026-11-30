//! Selecting all of and dropping the chat's selected text, through gpui-kit's window-wide text
//! selection. Copying it is gpui-kit's too: its root copies the selection on Ctrl+C.

// Rust guideline compliant 2026-11-30

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::base::{TextSelection, TextSelectionHandle, TextSelectionRegistration};
use gpui::{
    App, Bounds, Global, HitboxBehavior, IntoElement, KeyBinding, Styled as _, Window, WindowId,
    actions, canvas, point, px, size,
};

use super::owner::{Owner, claim, to_primary};
use crate::markdown::show_all_selected;

actions!(selection, [SelectAllText, ClearSelection]);

/// The keys that select all and drop the selected text, where no text field has the keys.
#[must_use]
pub fn bindings() -> Vec<KeyBinding> {
    let context = Some("Workspace");
    vec![
        KeyBinding::new("ctrl-a", SelectAllText, context),
        KeyBinding::new("escape", ClearSelection, context),
    ]
}

/// The whole chat as one part of a window's text selection, which Ctrl+A selects.
///
/// The chat holds more than its texts drawn, so while all of it is selected this part alone
/// copies: as the chat's text, kept here. The texts drawn only show as selected.
#[derive(Clone)]
struct Whole {
    handle: TextSelectionHandle,
    /// The chat's text while all of it is selected, else empty.
    text: Rc<RefCell<String>>,
}

/// Each window's [`Whole`].
#[derive(Default)]
struct Wholes(HashMap<WindowId, Whole>);

impl Global for Wholes {}

/// `window`'s [`Whole`], made the first time it is asked for.
fn whole(window: &Window, cx: &mut App) -> Whole {
    let id = window.window_handle().window_id();
    if let Some(whole) = cx.default_global::<Wholes>().0.get(&id) {
        return whole.clone();
    }
    let handle = TextSelectionHandle::new("", cx);
    let text = Rc::new(RefCell::new(String::new()));
    // Empty unless all is selected: a copy drops a blank part.
    let copied = Rc::clone(&text);
    handle.copy_with(move |_| copied.borrow().clone(), cx);
    // A press in the window, Escape, or a selection made elsewhere lets all of it go.
    let cleared = Rc::clone(&text);
    handle.clear_with(
        move |cx| {
            cleared.borrow_mut().clear();
            show_all_selected(false, cx);
        },
        cx,
    );
    let whole = Whole { handle, text };
    cx.default_global::<Wholes>().0.insert(id, whole.clone());
    whole
}

/// Takes part in the window's text selection as the whole chat, so Ctrl+A can select it. Drawn
/// with the transcript, as gpui-kit forgets a part not drawn in a frame.
///
/// It takes no room and no press: a drag selects the texts drawn, as before.
#[must_use]
pub fn whole_chat() -> impl IntoElement {
    canvas(
        |_, window, cx| {
            let whole = whole(window, cx);
            // Below anything drawn, so a press or drag never lands in it.
            let bounds = Bounds::new(point(px(0.), px(1.0e7)), size(px(0.), px(0.)));
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
            let registration = TextSelectionRegistration::new(hitbox, bounds)
                .with_rendered_element(&whole.handle, window, cx);
            whole.handle.register(registration, window, cx);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

/// Selects all of the chat, as Ctrl+A does, copying as `text`: the whole chat, which holds more
/// than is drawn.
pub fn select_all(text: String, window: &mut Window, cx: &mut App) {
    // What was selected before lets go, the whole chat with it.
    TextSelection::clear(window, cx);
    to_primary(&text, cx);
    let whole = whole(window, cx);
    *whole.text.borrow_mut() = text;
    whole.handle.set_local_selection(true, cx);
    // The texts drawn show as selected; the rest of the chat is only in what a copy takes.
    show_all_selected(true, cx);
    claim(Owner::Chat, cx);
    window.refresh();
}

/// Drops the selected text, as Escape does. Returns whether any was selected.
pub fn clear(window: &mut Window, cx: &mut App) -> bool {
    let had = TextSelection::has_selection(window, cx);
    TextSelection::clear(window, cx);
    if had {
        window.refresh();
    }
    had
}

#[cfg(test)]
mod tests {
    use gpui::base::{Root, TextSelection};
    use gpui::{FocusHandle, TestAppContext, VisualTestContext, div, prelude::*};
    use patchwork_design_theme::Theme;

    use super::{select_all, whole_chat};
    use crate::markdown::markdown;

    /// A transcript of one text, drawn with the whole chat's part in the selection. It has the
    /// focus, as the workspace does where Ctrl+C is pressed.
    struct Chat(FocusHandle);

    impl Render for Chat {
        fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .track_focus(&self.0)
                .key_context("Workspace")
                .w_full()
                .child(markdown("A **drawn** text.", "whole-chat-test"))
                .child(whole_chat())
        }
    }

    fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(Theme::dark());
        });
        let window = cx.add_window(|window, cx| {
            let chat = cx.new(|cx| Chat(cx.focus_handle()));
            let focus = chat.read(cx).0.clone();
            window.focus(&focus, cx);
            Root::new(chat, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.run_until_parked();
        cx
    }

    #[gpui::test]
    fn ctrl_c_copies_the_whole_chat_once_ctrl_a_selects_it(cx: &mut TestAppContext) {
        let cx = open(cx);
        let chat = "Fix it\n\nYou\n\nA drawn text.\n";
        cx.update(|window, cx| select_all(chat.to_owned(), window, cx));
        cx.run_until_parked();
        // The text drawn shows as selected, but only the whole chat copies: not the text twice.
        let selected = cx.update(TextSelection::selected_text);
        assert_eq!(selected, chat);
        cx.simulate_keystrokes("ctrl-c");
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some(chat.trim()));
    }

    #[gpui::test]
    fn a_clear_lets_the_whole_chat_go(cx: &mut TestAppContext) {
        let cx = open(cx);
        cx.update(|window, cx| select_all("Fix it".to_owned(), window, cx));
        cx.run_until_parked();
        assert!(cx.update(TextSelection::has_selection));
        assert!(cx.update(super::clear));
        cx.run_until_parked();
        assert!(!cx.update(TextSelection::has_selection));
        assert_eq!(cx.update(TextSelection::selected_text), "");
        // Selected again, it copies again: the part is still drawn.
        cx.update(|window, cx| select_all("Again".to_owned(), window, cx));
        assert_eq!(cx.update(TextSelection::selected_text), "Again");
    }
}
