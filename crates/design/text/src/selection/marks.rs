//! Copying, selecting all of and dropping the chat's selected text, which gpui-kit's window-wide
//! text selection keeps.

// Rust guideline compliant 2026-10-09

use gpui::base::TextSelection;
use gpui::{App, ClipboardItem, Global, KeyBinding, Window, actions};

use super::owner::{Owner, claim, to_primary};
use crate::markdown::select_all_texts;

actions!(selection, [CopySelection, SelectAllText, ClearSelection]);

/// The keys that copy, select all and drop the selected text, where no text field has the keys.
#[must_use]
pub fn bindings() -> Vec<KeyBinding> {
    let context = Some("Workspace");
    vec![
        KeyBinding::new("ctrl-c", CopySelection, context),
        KeyBinding::new("ctrl-a", SelectAllText, context),
        KeyBinding::new("escape", ClearSelection, context),
    ]
}

/// The whole chat's text while Ctrl+A has it all selected: more than the texts drawn, so it is
/// what a copy takes.
#[derive(Default)]
struct AllText(Option<String>);

impl Global for AllText {}

/// Forgets the whole chat's text that Ctrl+A selected, as a new selection or a press in the text
/// replaces it.
pub(crate) fn forget_all_text(cx: &mut App) {
    if cx
        .try_global::<AllText>()
        .is_some_and(|all| all.0.is_some())
    {
        cx.set_global(AllText(None));
    }
}

/// Whether the chat has text selected.
pub fn has_marks(window: &mut Window, cx: &mut App) -> bool {
    cx.try_global::<AllText>()
        .is_some_and(|all| all.0.is_some())
        || TextSelection::has_selection(window, cx)
}

/// The selected text, as a copy takes it: empty when none is.
pub fn selected_text(window: &mut Window, cx: &mut App) -> String {
    match cx.try_global::<AllText>().and_then(|all| all.0.clone()) {
        Some(all) => all,
        None => TextSelection::selected_text(window, cx),
    }
}

/// Copies the selected text, if any is.
pub fn copy(window: &mut Window, cx: &mut App) {
    let text = selected_text(window, cx);
    copy_text(text, cx);
}

/// Copies `text`, as taken from a selection earlier: a press on a menu drops the selection
/// before the menu's item runs. Empty text copies nothing.
pub fn copy_text(text: String, cx: &mut App) {
    if !text.is_empty() {
        to_primary(&text, cx);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}

/// Selects every text, as Ctrl+A does, copying as `text`: the whole chat, which holds more than
/// is drawn.
pub fn select_all(text: String, window: &mut Window, cx: &mut App) {
    to_primary(&text, cx);
    // The texts drawn show as selected; the rest of the chat is only in what a copy takes.
    select_all_texts(cx);
    claim(Owner::Chat, cx);
    cx.set_global(AllText(Some(text)));
    window.refresh();
}

/// Drops the selected text, as Escape does. Returns whether any was selected.
pub fn clear(window: &mut Window, cx: &mut App) -> bool {
    let had = has_marks(window, cx);
    forget_all_text(cx);
    TextSelection::clear(window, cx);
    if had {
        window.refresh();
    }
    had
}
