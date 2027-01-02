//! The host reports when the keyboard is up. The composer does not rebuild from that.
//! Its position comes from the window padding, and its shape comes from the draft.

use gpui::App;

pub(crate) fn report(_visible: bool, _cx: &mut App) {}
