//! What picked chats or projects offer: pin, archive with Undo, restore and delete chats, and
//! remove projects.

use std::rc::Rc;

use gpui::App;
use patchwork_client::{Features, Session};
use patchwork_protocol::chats::ChatStatus;
use crate::shared::{Haptic, compat, count, haptic};

use crate::shell::{Confirm, Menu, MenuItem, Shell};
use crate::ui::{Action, Cx};

/// Whether `action` can run against the paired Patchwork. Says why not at the bottom when it
/// cannot.
fn gate(shell: &mut Shell, action: &str, cx: &mut Cx<'_>) -> bool {
    if compat::check(action, Features::CHATS, cx).is_none() {
        return true;
    }
    if Session::get(cx).server.is_none() {
        Session::load_server_info(cx);
        shell.toast(
            "Couldn't check Patchwork on your computer yet. Try again.",
            None,
            cx,
        );
    } else {
        shell.toast(format!("Update Patchwork to {action}"), None, cx);
    }
    false
}

/// Whether chats `ids` are all pinned, and there is one at least.
pub(crate) fn all_pinned(ids: &[String], cx: &App) -> bool {
    let chats = &Session::get(cx).chats.list;
    !ids.is_empty()
        && ids
            .iter()
            .all(|id| chats.iter().any(|chat| &chat.id == id && chat.pinned))
}

/// Pins chats `ids`, or unpins them when `pin` is false.
pub(crate) fn pin_many(shell: &mut Shell, ids: &[String], pin: bool, cx: &mut Cx<'_>) {
    let action = if pin { "pin chats" } else { "unpin chats" };
    if ids.is_empty() || !gate(shell, action, cx) {
        return;
    }
    for id in ids {
        Session::pin_chat(id.clone(), pin, cx);
    }
    haptic(Haptic::Confirm, cx);
}

fn chats_word(n: usize) -> String {
    count(n, "chat", "chats")
}

/// Archives idle chats in `ids` and says so, with Undo bringing them back. Working chats are
/// left alone.
pub(crate) fn archive_many(shell: &mut Shell, ids: Vec<String>, cx: &mut Cx<'_>) {
    if ids.is_empty() || !gate(shell, "archive chats", cx) {
        return;
    }
    let ids: Vec<String> = {
        let chats = &Session::get(cx).chats.list;
        ids.into_iter()
            .filter(|id| {
                chats
                    .iter()
                    .find(|c| &c.id == id)
                    .is_none_or(|c| c.status != ChatStatus::Running)
            })
            .collect()
    };
    if ids.is_empty() {
        shell.toast("Stop the reply before archiving", None, cx);
        return;
    }
    for id in &ids {
        Session::archive_chat(id.clone(), cx);
    }
    haptic(Haptic::Confirm, cx);
    let words = format!("{} archived", chats_word(ids.len()));
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "restore chats", cx) {
            for id in &ids {
                Session::unarchive_chat(id.clone(), cx);
            }
        }
    });
    shell.toast(words, Some(undo), cx);
}

/// Brings archived chats `ids` back and says so, with Undo archiving them again.
pub(crate) fn restore_many(shell: &mut Shell, ids: Vec<String>, cx: &mut Cx<'_>) {
    if ids.is_empty() || !gate(shell, "restore chats", cx) {
        return;
    }
    for id in &ids {
        Session::unarchive_chat(id.clone(), cx);
    }
    haptic(Haptic::Confirm, cx);
    let words = format!("{} restored", chats_word(ids.len()));
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "archive chats", cx) {
            for id in &ids {
                Session::archive_chat(id.clone(), cx);
            }
        }
    });
    shell.toast(words, Some(undo), cx);
}

/// Asks whether to delete chats `ids` for good, deletes them if so, then runs `done`.
pub(crate) fn confirm_delete_many(
    shell: &mut Shell,
    ids: Vec<String>,
    cx: &mut Cx<'_>,
    done: impl Fn(&mut Shell) + 'static,
) {
    if ids.is_empty() || !gate(shell, "delete chats", cx) {
        return;
    }
    let words = chats_word(ids.len());
    shell.show_confirm(
        Confirm {
            title: format!("Delete {words}?"),
            message: Some("This cannot be undone.".to_string()),
            action: "Delete".to_string(),
            danger: true,
            act: Rc::new(move |shell, cx| {
                if gate(shell, "delete chats", cx) {
                    for id in &ids {
                        Session::delete_chat(id.clone(), cx);
                    }
                    haptic(Haptic::EffectHeavyClick, cx);
                    done(shell);
                    shell.toast(format!("{words} deleted"), None, cx);
                }
            }),
        },
        cx,
    );
}

pub(crate) fn archive_menu(shell: &mut Shell, ids: &[String], cx: &Cx<'_>) {
    if ids.is_empty() {
        return;
    }
    let restore = {
        let ids = ids.to_vec();
        MenuItem::new("Restore all", move |shell, cx| {
            restore_many(shell, ids.clone(), cx);
        })
    };
    let delete = {
        let ids = ids.to_vec();
        MenuItem::new("Delete all", move |shell, cx| {
            confirm_delete_many(shell, ids.clone(), cx, |_| {});
        })
        .danger()
    };
    shell.show_menu(
        Menu {
            title: Some(format!("Archived, {}", chats_word(ids.len()))),
            items: vec![restore, delete],
        },
        cx,
    );
}

pub(crate) fn confirm_remove_many(
    shell: &mut Shell,
    ids: Vec<String>,
    cx: &mut Cx<'_>,
    done: impl Fn(&mut Shell) + 'static,
) {
    if ids.is_empty() || !gate(shell, "remove projects", cx) {
        return;
    }
    let words = count(ids.len(), "project", "projects");
    let folders = if ids.len() == 1 {
        "Its folder stays"
    } else {
        "Their folders stay"
    };
    shell.show_confirm(
        Confirm {
            title: format!("Remove {words}?"),
            message: Some(format!("{folders} on your computer.")),
            action: "Remove".to_string(),
            danger: true,
            act: Rc::new(move |shell, cx| {
                if gate(shell, "remove projects", cx) {
                    for id in &ids {
                        Session::remove_project(id.clone(), cx);
                    }
                    haptic(Haptic::EffectHeavyClick, cx);
                    done(shell);
                    shell.toast(
                        format!("{words} removed. {folders} on your computer."),
                        None,
                        cx,
                    );
                }
            }),
        },
        cx,
    );
}
