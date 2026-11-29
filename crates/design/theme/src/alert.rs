//! Callouts that carry a control: gpui-kit's alert with its buttons beside it.

// Rust guideline compliant 2026-11-29

use gpui::component::alert::Alert;
use gpui::prelude::*;
use gpui::{AnyElement, Div, div};

/// A gpui-kit [`Alert`] with the controls that act on it at its trailing edge.
///
/// gpui-kit 0.11's alert holds a message and nothing else, so a callout with a Retry or a
/// Dismiss button is the alert and its buttons in one row: the alert takes the width the
/// buttons leave, and the buttons stay centered on it.
pub fn alert_with_actions(alert: Alert, actions: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .child(div().flex_1().min_w_0().child(alert))
        .children(actions)
}
