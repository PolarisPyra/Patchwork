//! The banner over the chat box for the request that is waiting.

// Rust guideline compliant 2026-11-28

use crate::prelude::*;
use crate::transcript::reply::approvals::code_block;
use crate::transcript::reply::approvals::shown_pattern;
use crate::transcript::reply::approvals::AllowChoice;
use gpui::{Anchor, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use gpui::component::menu::DropdownMenu as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::separator::Separator;
use patchwork_design_theme::{Choice, fill_menu};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, fs_xs, radius, radius_sm, theme};
use gpui::component::button::ButtonVariants as _;
use patchwork_design_theme::icons::icon;

/// The window's approval banner methods, for any [`ChatWindow`].
pub trait ApprovalBannerExt: ChatWindow {
    /// The first request waiting, with Deny and Allow. Allow can also save a rule for the
    /// chat's project (or chats) or for everywhere, and offers the choice made last for the
    /// same kind of request.
    fn approval_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let pending = self.pending_permissions();
        let a = (*pending.first()?).clone();
        let t = *theme(cx);
        let can_save = !a.suggestions.is_empty();
        let scope_name = self.chat_scope(cx).1;
        let choices = [
            (AllowChoice::Once, "Allow once".to_string()),
            (AllowChoice::Local, format!("Always allow in {scope_name}")),
            (
                AllowChoice::Everywhere,
                "Always allow everywhere".to_string(),
            ),
        ];
        let saved = a
            .kind
            .and_then(|k| self.allow_choices.get(&k).copied())
            .unwrap_or(AllowChoice::Once);
        let main = if can_save { saved } else { AllowChoice::Once };
        let main_label = match main {
            AllowChoice::Once => "Allow".to_string(),
            _ => choices
                .iter()
                .find(|(c, _)| *c == main)
                .map_or(String::new(), |(_, l)| l.clone()),
        };
        let patterns = a
            .suggestions
            .iter()
            .map(|p| shown_pattern(p))
            .collect::<Vec<_>>()
            .join(", ");
        let (deny_id, allow_id) = (a.id.clone(), a.id.clone());
        let kind = a.kind;

        let btn = |id: &str, label: SharedString| {
            patchwork_design_theme::button(SharedString::from(id.to_string()))
                .accessibility_label(label.clone())
                .h_7()
                .px_3p5()
                .rounded(px(radius_sm()))
                .border_1()
                .child(
                    div()
                        .text_size(px(patchwork_design_theme::fs_md()))
                        .child(label),
                )
        };
        // The default variant is the editor's fill with the strong border, hovering in the hover
        // fill; the primary one is the accent, hovering in its hover shade.
        let deny = btn("approval-deny", "Deny".into())
            .border_color(t.border_strong)
            .bg(t.bg_editor)
            .text_color(t.text)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.respond_permission(&deny_id, false, None, cx);
            }));
        let allow = btn("approval-allow", main_label.into())
            .primary()
            .border_color(t.accent)
            .bg(t.accent)
            .text_color(t.text_on_accent)
            .when(can_save, gpui::Styled::rounded_r_none)
            .on_click(cx.listener(move |this, _, _, cx| this.allow(&allow_id, kind, main, cx)));
        let mut divider = t.text_on_accent;
        divider.a = 0.3;
        let more = can_save.then(|| {
            let this = cx.entity().downgrade();
            let (subtle, approval_id) = (t.text_muted, a.id.clone());
            let items: Vec<Choice> = choices
                .iter()
                .map(|(choice, label)| {
                    let (choice, label, patterns) = (*choice, label.clone(), patterns.clone());
                    let (this, approval_id) = (this.clone(), approval_id.clone());
                    let shown = label.clone();
                    Choice::new(label, move |_, cx| {
                        let _ = this.update(cx, |w, cx| w.allow(&approval_id, kind, choice, cx));
                    })
                    .radio(choice == main)
                    .body(move |_, _| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w(px(260.))
                            .child(shown.clone())
                            .when(choice != AllowChoice::Once, |r| {
                                r.child(
                                    div()
                                        .max_w(px(360.))
                                        .truncate()
                                        .font_family(font_mono())
                                        .text_size(px(fs_xs()))
                                        .text_color(subtle)
                                        .child(patterns.clone()),
                                )
                            })
                            .into_any_element()
                    })
                })
                .collect();
            div()
                .relative()
                .child(
                    patchwork_design_theme::button(SharedString::from(format!(
                        "approval-more-{}",
                        a.id
                    )))
                    .primary()
                    .accessibility_label("More ways to allow")
                    .tooltip("More ways to allow")
                    .h_7()
                    .px_1p5()
                    .rounded(px(0.))
                    .rounded_r(px(radius_sm()))
                    .border_1()
                    .border_color(t.accent)
                    .bg(t.accent)
                    .text_color(t.text_on_accent)
                    .child(icon(IconName::CaretDown, 12.))
                    .dropdown_menu_with_anchor(Anchor::BottomRight, move |m, window, cx| {
                        fill_menu(m.min_w(px(200.)), &items, window, cx)
                    }),
                )
                // The split line between Allow and its menu, over the button's left edge.
                .child(
                    Separator::vertical()
                        .color(divider)
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0(),
                )
        });

        Some(
            div()
                .id("approval-request")
                .role(Role::Group)
                .aria_label("Approval request")
                .mb_1p5()
                .flex()
                .flex_col()
                .gap_2()
                .rounded(px(radius()))
                .border_1()
                .border_color(t.warning)
                .bg(t.bg_panel)
                .p_2p5()
                .text_size(px(fs_sm()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_color(t.warning)
                        .child(icon(IconName::ShieldWarning, 15.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(a.title.clone()),
                        )
                        .when(pending.len() > 1, |row| {
                            row.child(
                                div()
                                    .ml_auto()
                                    .flex_none()
                                    .text_color(t.text_muted)
                                    .child(format!("1/{}", pending.len())),
                            )
                        }),
                )
                .when(!a.detail.is_empty(), |c| {
                    c.child(
                        div()
                            .id("approval-detail")
                            .max_h_40()
                            .overflow_y_scrollbar()
                            .child(code_block(&a.detail, &t)),
                    )
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(deny)
                        .child(div().flex().child(allow).children(more)),
                ),
        )
    }
}

impl<W: ChatWindow> ApprovalBannerExt for W {}
