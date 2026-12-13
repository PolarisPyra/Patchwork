//! The banner over the chat box for the request that is waiting.

use crate::window::Workspace;
use crate::chat::transcript::reply::approvals::code_block;
use crate::chat::transcript::reply::approvals::shown_pattern;
use patchwork_client::local::core::permissions::PermissionScope;
use patchwork_ui::logos::agent_label;
use gpui::{Anchor, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use gpui::component::menu::DropdownMenu as _;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_ui::{Choice, fill_menu};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_sm, fs_xs, radius, radius_sm, theme};
use gpui::component::button::ButtonVariants as _;
use patchwork_ui::icons::icon;

impl Workspace {
    pub(crate) fn approval_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let pending = self.pending_permissions();
        let a = (*pending.first()?).clone();
        let t = *theme(cx);
        let can_save = !a.suggestions.is_empty();
        let chat = self.chat.as_ref()?;
        let (scope, scope_name) = self.chat_scope(cx);
        let source = format!("{} · {scope_name}", agent_label(chat.agent));
        let choices = [
            (scope, format!("Always allow in {scope_name}")),
            (
                PermissionScope::Everywhere,
                "Always allow everywhere".to_string(),
            ),
        ];
        let patterns = a
            .suggestions
            .iter()
            .map(|p| shown_pattern(p))
            .collect::<Vec<_>>()
            .join(", ");
        let (deny_id, allow_id) = (a.id.clone(), a.id.clone());
        let (deny_chat, allow_chat) = (chat.id.clone(), chat.id.clone());

        let btn = |id: &str, label: SharedString| {
            patchwork_ui::button(SharedString::from(format!("{id}-{}-{}", chat.id, a.id)))
                .accessibility_label(label.clone())
                .h_7()
                .px_3p5()
                .rounded(px(radius_sm()))
                .border_1()
                .child(div().text_size(px(patchwork_ui::fs_md())).child(label))
        };
        // The default variant is the editor's fill with the strong border, hovering in the hover
        // fill; the primary one is the accent, hovering in its hover shade.
        let deny = btn("approval-deny", "Deny".into())
            .border_color(t.border_strong)
            .bg(t.bg_editor)
            .text_color(t.text)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.respond_permission(&deny_chat, &deny_id, false, None, cx);
            }));
        let allow = btn("approval-allow", "Allow once".into())
            .primary()
            .border_color(t.accent)
            .bg(t.accent)
            .text_color(t.text_on_accent)
            .when(can_save, gpui::Styled::rounded_r_none)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.respond_permission(&allow_chat, &allow_id, true, None, cx);
            }));
        let more = can_save.then(|| {
            let this = cx.entity().downgrade();
            let (subtle, approval_id) = (t.text_muted, a.id.clone());
            let items: Vec<Choice> = choices
                .iter()
                .map(|(choice, label)| {
                    let (choice, label, patterns) =
                        (choice.clone(), label.clone(), patterns.clone());
                    let (this, approval_id) = (this.clone(), approval_id.clone());
                    let chat_id = chat.id.clone();
                    let shown = label.clone();
                    Choice::new(label, move |_, cx| {
                        let _ = this.update(cx, |w, cx| {
                            w.respond_permission(
                                &chat_id,
                                &approval_id,
                                true,
                                Some(choice.clone()),
                                cx,
                            );
                        });
                    })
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
                                    .whitespace_normal()
                                    .font_family(font_mono())
                                    .text_size(px(fs_xs()))
                                    .text_color(subtle)
                                    .child(patterns.clone()),
                            )
                            .into_any_element()
                    })
                })
                .collect();
            div().relative().child(
                patchwork_ui::button(SharedString::from(format!("approval-more-{}", a.id)))
                    .primary()
                    .accessibility_label("Always allow by rule")
                    .tooltip("Always allow by rule")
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
        });

        Some(
            div()
                .id(SharedString::from(format!(
                    "approval-request-{}-{}",
                    chat.id, a.id
                )))
                .role(Role::Group)
                .aria_label(format!("Approval request from {source}"))
                .mb_1p5()
                .flex()
                .flex_col()
                .gap_2()
                .rounded(px(radius()))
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
                .child(div().text_color(t.text_muted).child(source))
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
