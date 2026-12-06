//! What picked chats or projects offer: pin, archive with Undo, restore and delete chats, and
//! remove projects.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::App;
use patchwork_client::{Features, Session};
use patchwork_mobile::shared::{Haptic, compat, haptic};

use crate::shell::{Menu, MenuItem, Shell};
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

fn chats_word(count: usize) -> String {
    if count == 1 {
        "1 chat".to_string()
    } else {
        format!("{count} chats")
    }
}

/// Archives chats `ids` and says so, with Undo bringing them back.
pub(crate) fn archive_many(shell: &mut Shell, ids: Vec<String>, cx: &mut Cx<'_>) {
    if ids.is_empty() || !gate(shell, "archive chats", cx) {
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
    let title = format!("Delete {words}? This cannot be undone.");
    let delete = MenuItem::new("trash", "Delete", move |shell, cx| {
        if gate(shell, "delete chats", cx) {
            for id in &ids {
                Session::delete_chat(id.clone(), cx);
            }
            haptic(Haptic::EffectHeavyClick, cx);
            done(shell);
            shell.toast(format!("{words} deleted"), None, cx);
        }
    })
    .danger();
    let cancel = MenuItem::new("x", "Cancel", |_, _| {});
    shell.show_menu(Menu {
        title: Some(title),
        items: vec![delete, cancel],
    });
}

/// Opens the archive's menu: restore all and delete all of archived chats `ids`.
pub(crate) fn archive_menu(shell: &mut Shell, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let restore = {
        let ids = ids.to_vec();
        MenuItem::new(
            "arrow-counter-clockwise",
            "Restore all",
            move |shell, cx| {
                restore_many(shell, ids.clone(), cx);
            },
        )
    };
    let delete = {
        let ids = ids.to_vec();
        MenuItem::new("trash", "Delete all", move |shell, cx| {
            confirm_delete_many(shell, ids.clone(), cx, |_| {});
        })
        .danger()
    };
    shell.show_menu(Menu {
        title: Some(format!("Archived, {}", chats_word(ids.len()))),
        items: vec![restore, delete],
    });
}

/// Asks whether to remove projects `ids` from Patchwork, removes them if so, then runs `done`.
/// Their folders stay on the computer.
pub(crate) fn confirm_remove_many(
    shell: &mut Shell,
    ids: Vec<String>,
    cx: &mut Cx<'_>,
    done: impl Fn(&mut Shell) + 'static,
) {
    if ids.is_empty() || !gate(shell, "remove projects", cx) {
        return;
    }
    let words = if ids.len() == 1 {
        "1 project".to_string()
    } else {
        format!("{} projects", ids.len())
    };
    let folders = if ids.len() == 1 {
        "Its folder stays"
    } else {
        "Their folders stay"
    };
    let title = format!("Remove {words}? {folders} on your computer.");
    let remove = MenuItem::new("minus-circle", "Remove", move |shell, cx| {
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
    })
    .danger();
    let cancel = MenuItem::new("x", "Cancel", |_, _| {});
    shell.show_menu(Menu {
        title: Some(title),
        items: vec![remove, cancel],
    });
}
