//! The approvals waiting across chats, each with the chat it is in, and Allow and Deny.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, PendingApproval, Session};
use patchwork_design_theme::{fs_lg, fs_md, fs_sm, fs_xs, radius_lg, theme};
use patchwork_mobile::shared::actions::{UNTITLED, title_of};
use patchwork_mobile::shared::{Haptic, TOUCH, haptic};

use crate::screens::chat::gate;
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, row, scroll, spacer, text, top_bar};

/// Answers `approval`, allowing it when `allow`, if the paired Patchwork can take answers.
fn answer(shell: &mut Shell, approval: &PendingApproval, allow: bool, cx: &mut Cx<'_>) {
    if gate(shell, "answer approvals", Features::APPROVALS, cx) {
        haptic(Haptic::VirtualKey, cx);
        Session::answer(approval, allow, cx);
    }
}

/// Deny and Allow for `approval`, side by side.
pub(crate) fn answers(approval: PendingApproval, cx: &App) -> Element {
    let t = theme(cx);
    let denied = approval.clone();
    row()
        .gap(8.0)
        .with_child(spacer())
        .with_child(
            row()
                .with_key("deny")
                .h(TOUCH)
                .pad_h(20.0)
                .justify("center")
                .radius(TOUCH / 2.0)
                .bg(t.bg_hover)
                .with_child(text("Deny").size(fs_md()).bold().fg(t.text))
                .tap(move |shell, cx| answer(shell, &denied, false, cx)),
        )
        .with_child(
            row()
                .with_key("allow")
                .h(TOUCH)
                .pad_h(20.0)
                .justify("center")
                .radius(TOUCH / 2.0)
                .bg(t.accent)
                .with_child(text("Allow").size(fs_md()).bold().fg(t.text_on_accent))
                .tap(move |shell, cx| answer(shell, &approval, true, cx)),
        )
}

/// Approval `approval`'s card: the chat it is in, which opens it, what the agent asks, and the
/// answers.
fn card(approval: &PendingApproval, cx: &App) -> Element {
    let t = theme(cx);
    let chat = Session::get(cx)
        .chats
        .find(&approval.chat_id)
        .map_or_else(|| UNTITLED.to_string(), title_of);
    let id = approval.chat_id.clone();
    let mut card = col()
        .with_key(format!("a:{}:{}", approval.chat_id, approval.id))
        .bg(t.bg_panel)
        .radius(radius_lg())
        .pad(16.0)
        .gap(8.0)
        .with_child(
            text(chat)
                .size(fs_sm())
                .fg(t.text_muted)
                .lines(1)
                .label("Open chat")
                .tap(move |shell, cx| shell.open_chat(id.clone(), cx)),
        )
        .with_child(text(approval.title.clone()).size(fs_lg()).bold().fg(t.text));
    if !approval.detail.trim().is_empty() {
        card = card.with_child(
            text(approval.detail.trim().to_string())
                .prop("font_family", "mono")
                .size(fs_xs())
                .fg(t.text_muted)
                .lines(8),
        );
    }
    card.with_child(answers(approval.clone(), cx))
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let waiting = &Session::get(cx).approvals.list;
    let mut list = col().pad_h(16.0).pad_top(8.0).pad_bottom(16.0).gap(12.0);
    if waiting.is_empty() {
        list = list.with_child(
            text("Nothing waiting. Agents that ask before they act show here.")
                .size(fs_md())
                .fg(t.text_muted)
                .prop("text_align", "center")
                .fill_w()
                .pad_top(48.0),
        );
    }
    for approval in waiting {
        list = list.with_child(card(approval, cx));
    }
    col()
        .bg(t.bg_app)
        .with_child(top_bar(shell, "Approvals", Vec::new(), cx))
        .with_child(scroll().with_child(list))
}

/// Takes the back gesture for something of the screen's own. Returns whether it did.
pub(crate) fn back(_shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    false
}

/// Whether the screen has something of its own the back gesture would close.
pub(crate) fn has_back(_shell: &Shell) -> bool {
    false
}

/// The screen just came up.
pub(crate) fn shown(_shell: &mut Shell, _cx: &mut Cx<'_>) {}
