//! The page that fills the window in place of the chat: the orchestrator over its backdrop.

// Rust guideline compliant 2026-10-09

use gpui::{Div, Stateful, StyleRefinement, div, prelude::*};

use patchwork_design_theme::{applied, in_scheme};
use crate::window::Workspace;

impl Workspace {
    /// The orchestrator page. The backdrop is its own view under the page, so as it moves the
    /// page's frame is reused.
    pub(super) fn home_panel(&self, cx: &gpui::App) -> Stateful<Div> {
        let page = self
            .orchestrator
            .clone()
            .cached(StyleRefinement::default().flex_1().min_w_0().min_h_0());
        // Drawn in its backdrop's scheme, as a chat is in its background's, so the chat box is
        // the same glass over both.
        let page = match applied(cx).backdrop.scheme {
            Some(scheme) => in_scheme(scheme, page).into_any_element(),
            None => page.into_any_element(),
        };
        div()
            .id("panels.home")
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                self.orchestrator_backdrop
                    .clone()
                    .cached(StyleRefinement::default().absolute().inset_0()),
            )
            .child(page)
    }
}
