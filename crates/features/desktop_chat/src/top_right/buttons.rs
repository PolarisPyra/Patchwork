//! What floats over the top right of a chat's transcript: search, Android devices, "Continue in
//! terminal", "Open in editor" and an agent's details, with the subagents card under them.

// Rust guideline compliant 2026-11-28

use crate::prelude::*;
use patchwork_client::AppState;
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::{App, Div, Hsla, Window, div, prelude::*, px};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_sm, radius};
use patchwork_design_icons::icon;
use super::find_bar;
use super::subagent_list;

/// The soft shadow under the header's buttons.
fn shadow(t: &Theme) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: t.shadow_soft(),
        offset: gpui::point(px(0.), px(1.)),
        blur_radius: px(3.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// One of the header's bordered buttons on the panel's fill, with the soft shadow under it: in
/// `rest` until hovered, then in the full text on the hover fill.
fn header_button(id: &'static str, label: &'static str, rest: Hsla, t: &Theme, cx: &App) -> Button {
    let look = ButtonCustomVariant::new(cx)
        .color(t.border)
        .foreground(t.text)
        .hover(t.bg_hover)
        .active(t.bg_hover);
    patchwork_design_theme::button(id)
        .custom(look)
        .accessibility_label(label)
        .h_7()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .text_color(rest)
        .shadow(shadow(t))
}

/// "Open in editor", its icon beside its name.
fn open_in_editor_button(t: &Theme, cx: &App) -> Button {
    header_button("open-in-editor", "Open in editor", t.text, t, cx)
        .px_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_sm()))
                .child(icon(IconName::Code, 14.))
                .child("Open in editor"),
        )
}

/// A square header button that shows only `name`.
fn header_icon_button(
    id: &'static str,
    label: &'static str,
    name: IconName,
    rest: Hsla,
    t: &Theme,
    cx: &App,
) -> Button {
    header_button(id, label, rest, t, cx)
        .size_7()
        .tooltip(label)
        .px_0()
        .child(icon(name, 14.))
}

/// Search, Android devices and "Open in editor" at the right, with the subagents card under them,
/// floating over the transcript, which scrolls under them.
///
/// Only the controls and the card take
/// clicks; the gaps between them pass through to the transcript.
pub fn header<W: ChatWindow>(
    w: &mut W,
    v: &crate::ChatView<W>,
    t: &Theme,
    window: &Window,
    cx: &mut Context<W>,
) -> Div {
    let lineage = subagent_list::lineage_card(w, t, window, cx);
    // A task with its own worktree opens that; a project on an SSH host has no folder here
    // for an editor to open.
    let open = w
        .project(cx)
        .map(|p| w.chat_folder().unwrap_or_else(|| p.path.clone()))
        .filter(|root| !patchwork_platform::ssh::is_remote(root))
        .map(|root| {
            open_in_editor_button(t, cx).on_click(cx.listener(move |_, _, _, cx| {
                let root = root.clone();
                cx.spawn(async move |_, cx| {
                    let opened = cx
                        .background_spawn(async move {
                            patchwork_platform::open_in_editor(&root, "", None)
                        })
                        .await;
                    if let Err(e) = opened {
                        log::warn!(error:% = e; "could not open the editor: {{error}}");
                        // Said where the person looks, not only in the log.
                        cx.update(|cx| {
                            AppState::set_error(cx, Some(format!("Couldn't open the editor. {e}")));
                        });
                    }
                })
                .detach();
            }))
        });
    // An agent's chat without a project opens the agent's own folder.
    let agent = w.chat_agent(cx).map(|b| b.id.clone());
    let open = open.or_else(|| {
        let id = agent.clone()?;
        let project = w.chat.as_ref().and_then(|t| t.project_id.clone());
        Some(
            open_in_editor_button(t, cx).on_click(cx.listener(move |w, _, _, cx| {
                let (core, id, project) =
                    (std::sync::Arc::clone(&w.core), id.clone(), project.clone());
                cx.spawn(async move |_, cx| {
                    let opened = cx
                        .background_spawn(async move {
                            core.open_agent_in_editor(&id, project.as_deref())
                        })
                        .await;
                    if let Err(e) = opened {
                        log::warn!(error:% = e; "could not open the editor: {{error}}");
                        cx.update(|cx| {
                            AppState::set_error(cx, Some(format!("Couldn't open the editor. {e}")));
                        });
                    }
                })
                .detach();
            })),
        )
    });
    let details = agent.map(|_| {
        let shown = w.agent_details;
        header_icon_button(
            "agent-details-toggle",
            "Agent details",
            IconName::GearSix,
            t.text,
            t,
            cx,
        )
        .aria_expanded(shown)
        .on_click(cx.listener(|w, _, _, cx| w.toggle_agent_details(cx)))
    });
    let android = w.mobile.is_some().then(|| {
        let shown = w.android_open(cx);
        header_icon_button(
            "android-devices",
            "Android devices",
            IconName::DeviceMobile,
            t.text_muted,
            t,
            cx,
        )
        .aria_expanded(shown)
        .on_click(cx.listener(|w, _, window, cx| w.toggle_android(window, cx)))
    });
    let terminal = w.can_continue_in_cli().then(|| {
        header_icon_button(
            "continue-in-cli",
            "Continue in terminal",
            IconName::Terminal,
            t.text_muted,
            t,
            cx,
        )
        .on_click(cx.listener(|w, _, _, cx| w.continue_in_cli(cx)))
    });
    let bar = div()
        .block_mouse_except_scroll()
        .flex()
        .items_center()
        .gap_2()
        .child(find_bar::find_field(v, t, cx))
        .children(android)
        .children(terminal)
        .children(open)
        .children(details);
    div()
        .absolute()
        .top_0()
        .right_0()
        .pt_3()
        .px_4()
        .flex()
        .flex_col()
        .items_end()
        .gap_2()
        .child(bar)
        .children(lineage)
}
