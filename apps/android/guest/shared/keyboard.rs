//! Visibility after the native IME transition. Animated geometry stays in the view tree.

use gpui::{App, Global};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct KeyboardState(bool);

impl Global for KeyboardState {}

impl KeyboardState {
    pub(crate) fn is_active(self) -> bool {
        self.0
    }
}

pub(crate) fn report(visible: bool, cx: &mut App) {
    cx.set_global(KeyboardState(visible));
}

/// The keyboard's latest state.
#[must_use]
pub(crate) fn get(cx: &App) -> KeyboardState {
    cx.try_global::<KeyboardState>()
        .copied()
        .unwrap_or_default()
}
