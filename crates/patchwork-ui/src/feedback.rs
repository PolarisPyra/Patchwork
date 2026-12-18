//! Callouts that carry a control: Quilt's alert with its buttons beside it.

use quilt::Alert;
use gpui::prelude::*;
use gpui::{AnyElement, Div, div};

/// A Quilt [`Alert`] with the controls that act on it at its trailing edge.
///
/// The alert takes the width left by its action buttons.
pub fn alert_with_actions(alert: Alert, actions: impl IntoIterator<Item = AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .child(div().flex_1().min_w_0().child(alert))
        .children(actions)
}
