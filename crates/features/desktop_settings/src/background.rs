//! A chat's or an agent's own background: the picker in a card over the chat or the agent's page,
//! which stays undimmed behind it to show each pick. Escape or a press outside closes it.

// Rust guideline compliant 2026-10-09

use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::base::Dialog;
use gpui::component::ThemeStyled as _;
use gpui::{Entity, EventEmitter, FocusHandle, FontWeight, SharedString, Window, div, prelude::*, px};

use crate::background_picker::BackgroundPicker;
use patchwork_design_theme::{fs_lg, radius_lg, theme};
use patchwork_design_icons::IconName;

/// The user closed the card.
#[derive(Debug, Clone, Copy)]
pub struct Closed;

/// The card around a background picker, named for whose background it picks.
pub struct BackgroundDialog {
    title: SharedString,
    picker: Entity<BackgroundPicker>,
    focus: FocusHandle,
}

impl std::fmt::Debug for BackgroundDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundDialog")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<Closed> for BackgroundDialog {}

impl BackgroundDialog {
    /// The card around `picker`, focused, for the chat or agent named `name`.
    #[must_use]
    pub fn new(
        name: impl Into<SharedString>,
        picker: Entity<BackgroundPicker>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            title: name.into(),
            picker,
            focus,
        }
    }
}

impl Render for BackgroundDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let viewport = window.viewport_size();
        let this = cx.entity().downgrade();
        Dialog::new(cx)
            .focus_handle(self.focus.clone())
            .accessibility_label(format!("Background of {}", self.title))
            // Undimmed, so each pick shows on the chat behind.
            .backdrop(div().size_full())
            .on_cancel(move |_, _, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(Closed));
                false
            })
            .popup(
                div()
                    .id("background-dialog")
                    .occlude()
                    .popover_style(cx)
                    .rounded(px(radius_lg()))
                    .bg(t.bg_elevated)
                    .text_color(t.text)
                    .flex()
                    .flex_col()
                    .gap_3()
                    // Three cards across, with the card padding making the edges even.
                    .w(px(482.))
                    .max_w(viewport.width - px(48.))
                    .px_2p5()
                    .pt_4()
                    .pb_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            // In line with the cards' pictures.
                            .pl(px(7.))
                            .pr(px(3.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(fs_lg()))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.title.clone()),
                            )
                            .child(
                                Button::new("background-dialog-close")
                                    .ghost()
                                    .small()
                                    .icon(IconName::X)
                                    .accessibility_label("Close")
                                    .tooltip("Close")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
                            ),
                    )
                    .child(self.picker.clone()),
            )
    }
}
