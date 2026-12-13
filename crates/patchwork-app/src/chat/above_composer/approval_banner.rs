//! The banner over the chat box for the request that is waiting.

use crate::window::Workspace;
use crate::chat::transcript::reply::approvals::code_block;
use crate::chat::transcript::reply::approvals::shown_pattern;
use crate::chat::transcript::reply::approvals::AllowChoice;
use gpui::component::button::ButtonVariants as _;
use gpui::component::menu::DropdownMenu as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::{Anchor, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::logos::agent_label;
use patchwork_ui::{Choice, fill_menu, font_mono, fs_sm, fs_xs, radius, radius_sm, theme};

impl Workspace {
    /// The first request waiting, with Deny and Allow. Allow can also save a rule for the
    /// chat's project (or chats) or for everywhere, and offers the choice made last for the
    /// same kind of request.
    pub(crate) fn approval_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let pending = self.pending_permissions();
        let a = (*pending.first()?).clone();
        let t = *theme(cx);
        let can_save = !a.suggestions.is_empty();
        let scope_name = self.chat_scope(cx).1;
        let agent = self
            .chat
            .as_ref()
            .map_or("Agent", |chat| agent_label(chat.agent));
        let always_choices = [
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
        let patterns = a
            .suggestions
            .iter()
            .map(|p| shown_pattern(p))
            .collect::<Vec<_>>()
            .join(", ");
        let (deny_id, allow_id) = (a.id.clone(), a.id.clone());
        let kind = a.kind;

        let btn = |id: &str, label: SharedString| {
            patchwork_ui::button(SharedString::from(id.to_string()))
                .accessibility_label(label.clone())
                .tab_stop(false)
                .h_7()
                .px_3p5()
                .rounded(px(radius_sm()))
                .border_1()
                .child(div().text_size(px(patchwork_ui::fs_md())).child(label))
        };
        let deny = btn("approval-deny", "Deny".into())
            .border_color(t.border_strong)
            .bg(t.bg_editor)
            .text_color(t.text)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.respond_permission(&deny_id, false, None, cx);
            }));
        let allow = btn("approval-allow", "Allow once".into())
            .primary()
            .border_color(t.accent)
            .bg(t.accent)
            .text_color(t.text_on_accent)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.allow(&allow_id, kind, AllowChoice::Once, cx);
            }));
        let more = can_save.then(|| {
            let this = cx.entity().downgrade();
            let (subtle, approval_id) = (t.text_muted, a.id.clone());
            let items: Vec<Choice> = always_choices
                .iter()
                .map(|(choice, label)| {
                    let (choice, label, patterns) = (*choice, label.clone(), patterns.clone());
                    let (this, approval_id) = (this.clone(), approval_id.clone());
                    let shown = label.clone();
                    Choice::new(label, move |_, cx| {
                        let _ = this.update(cx, |w, cx| w.allow(&approval_id, kind, choice, cx));
                    })
                    .radio(choice == saved)
                    .body(move |_, _| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w(px(260.))
                            .child(shown.clone())
                            .child(
                                div()
                                    .max_w(px(360.))
                                    .truncate()
                                    .font_family(font_mono())
                                    .text_size(px(fs_xs()))
                                    .text_color(subtle)
                                    .child(patterns.clone()),
                            )
                            .into_any_element()
                    })
                })
                .collect();
            patchwork_ui::button(SharedString::from(format!("approval-more-{}", a.id)))
                .accessibility_label("Always allow")
                .tooltip("Save a persistent permission rule")
                .tab_stop(false)
                .h_7()
                .px_3()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.bg_editor)
                .text_color(t.text)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(patchwork_ui::fs_md()))
                        .child("Always allow")
                        .child(icon(IconName::CaretDown, 12.)),
                )
                .dropdown_menu_with_anchor(Anchor::BottomRight, move |m, window, cx| {
                    fill_menu(m.min_w(px(220.)), &items, window, cx)
                })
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
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.text)
                                .child(a.title.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .child(format!("{agent} · {scope_name}")),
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
                        .children(more)
                        .child(allow),
                ),
        )
    }
}
