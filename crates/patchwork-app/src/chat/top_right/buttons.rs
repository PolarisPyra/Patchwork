//! What floats over the top right of a chat's transcript: search and "Open in editor", with
//! the subagents card under them.

use std::sync::Arc;

use crate::window::Workspace;
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use quilt::menu::{DropdownMenu as _, PopupMenuItem};
use gpui::{Anchor, App, Div, Hsla, Window, div, prelude::*, px};
use patchwork_client::AppState;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::text::display_title;
use patchwork_ui::{Theme, fs_sm, radius};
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
    patchwork_ui::button(id)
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

fn branches_button(
    w: &mut Workspace,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement> {
    let (chat_id, last_message) = {
        let chat = w.chat.as_ref()?;
        (chat.id.clone(), chat.messages.last().map(|m| m.id.clone()))
    };
    if w.fork_lineage_chat.as_deref() != Some(chat_id.as_str()) {
        w.fork_lineage_chat = Some(chat_id.clone());
        w.fork_lineage = patchwork_services::core::chats::ForkLineage::default();
        let core = Arc::clone(&w.core);
        let id = chat_id.clone();
        let expected_id = chat_id.clone();
        let task = cx.background_spawn(async move { core.fork_lineage(&id) });
        cx.spawn(async move |this, cx| {
            let lineage = task.await;
            let _ = this.update(cx, |w, cx| {
                if w.fork_lineage_chat.as_deref() == Some(expected_id.as_str()) {
                    w.fork_lineage = lineage;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    let chats = &AppState::get(cx).chats;
    let origin = w
        .fork_lineage
        .origin
        .as_ref()
        .and_then(|id| chats.iter().find(|c| &c.id == id))
        .map(|c| (c.id.clone(), display_title(&c.title)));
    let branches: Vec<(String, String)> = w
        .fork_lineage
        .branches
        .iter()
        .filter_map(|id| {
            chats
                .iter()
                .find(|c| &c.id == id)
                .map(|c| (c.id.clone(), display_title(&c.title)))
        })
        .collect();
    if origin.is_none() && branches.is_empty() {
        return None;
    }
    let current_id = chat_id;
    let total = usize::from(origin.is_some()) + branches.len();
    let label = if total == 1 {
        "1 branch".to_string()
    } else {
        format!("{total} branches")
    };
    let workspace = cx.entity();
    Some(
        header_button("chat-branches", "Conversation branches", t.text, t, cx)
            .px_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(fs_sm()))
                    .child(icon(IconName::GitFork, 14.))
                    .child(label),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                if let Some((id, title)) = &origin {
                    let workspace = workspace.clone();
                    let id = id.clone();
                    menu = menu.item(PopupMenuItem::new(format!("Parent: {title}")).on_click(
                        move |_, _, cx| {
                            let id = id.clone();
                            workspace.update(cx, |w, cx| w.open_chat(&id, cx));
                        },
                    ));
                }
                for (id, title) in &branches {
                    let workspace = workspace.clone();
                    let id = id.clone();
                    menu = menu.item(PopupMenuItem::new(format!("Branch: {title}")).on_click(
                        move |_, _, cx| {
                            let id = id.clone();
                            workspace.update(cx, |w, cx| w.open_chat(&id, cx));
                        },
                    ));
                }
                if let Some(msg_id) = &last_message {
                    let workspace = workspace.clone();
                    let chat_id = current_id.clone();
                    let msg_id = msg_id.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new("Fork from latest message").on_click(move |_, _, cx| {
                            let chat_id = chat_id.clone();
                            let msg_id = msg_id.clone();
                            workspace.update(cx, |w, cx| w.fork(&chat_id, &msg_id, None, cx));
                        }),
                    );
                }
                menu.min_w(px(220.))
            }),
    )
}

/// Search and "Open in editor" at the right, with the subagents card under them,
/// floating over the transcript, which scrolls under them.
///
/// Only the controls and the card take
/// clicks; the gaps between them pass through to the transcript.
pub fn header(
    w: &mut Workspace,
    v: &crate::chat::ChatView,
    t: &Theme,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let lineage = subagent_list::lineage_card(w, t, window, cx);
    // A task with its own worktree opens that; a project on an SSH host has no folder here
    // for an editor to open.
    let open = w
        .project(cx)
        .map(|p| w.chat_folder().unwrap_or_else(|| p.path.clone()))
        .filter(|root| !patchwork_services::platform::ssh::is_remote(root))
        .map(|root| {
            open_in_editor_button(t, cx).on_click(cx.listener(move |_, _, _, cx| {
                let root = root.clone();
                cx.spawn(async move |_, cx| {
                    let opened = cx
                        .background_spawn(async move {
                            patchwork_services::platform::open_in_editor(&root, "", None)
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
    let branches = branches_button(w, t, cx);
    let bar = div()
        .block_mouse_except_scroll()
        .max_w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
        .children(branches)
        .child(find_bar::find_field(v, t, cx))
        .children(open)
        .child(quilt::ShimmerCover::new("header-cover"));
    div()
        .absolute()
        .top_0()
        .left_0()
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
