//! Whose selection is the latest, of the chat's, the text fields' and the terminal's, and the
//! primary selection a middle click pastes.

use quilt_base::TextSelection;
use gpui::{App, EntityId, Task};

/// Which selection is the latest: only one is kept at a time, so Ctrl+C copies the one last made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Owner {
    #[default]
    None,
    /// The chat's marked text.
    Chat,
    /// A text field, by its entity.
    Field(EntityId),
    /// The terminal.
    Terminal,
}

impl gpui::Global for Owner {}

/// Makes `owner`'s selection the latest. The others drop theirs: a field or the terminal hears
/// of it by observing [`Owner`], and the chat's selection is cleared here, in every window.
pub fn claim(owner: Owner, cx: &mut App) {
    if cx.try_global::<Owner>() == Some(&owner) {
        return;
    }
    if owner != Owner::Chat {
        for window in cx.windows() {
            TextSelection::clear_for_window(window.window_id(), cx);
        }
    }
    cx.set_global(owner);
}

/// Whose selection is the latest.
pub fn owner(cx: &App) -> Owner {
    cx.try_global::<Owner>().copied().unwrap_or_default()
}

/// Puts `text` in the primary selection, which a middle click pastes, where the system has one.
pub fn to_primary(text: &str, cx: &mut App) {
    if !text.is_empty() {
        patchwork_clipboard::write_primary(text, cx);
    }
}

/// The text in the primary selection once it arrives, where the system has one.
pub fn from_primary(cx: &mut App) -> Task<Option<String>> {
    patchwork_clipboard::read_primary(cx)
}
