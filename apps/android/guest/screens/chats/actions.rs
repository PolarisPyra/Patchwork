//! What a long press on a chat or a project offers: pin, rename, archive with Undo, and delete,
//! or a new chat in the project and remove.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use patchwork_client::{Features, Session};
use patchwork_mobile::shared::compat;

use patchwork_mobile::shared::actions::title_of;
use patchwork_protocol::chats::Chat;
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

/// Archives chat `chat_id` and says so, with Undo bringing it back.
fn archive(shell: &mut Shell, chat_id: String, cx: &mut Cx<'_>) {
    if !gate(shell, "archive chats", cx) {
        return;
    }
    Session::archive_chat(chat_id.clone(), cx);
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "restore chats", cx) {
            Session::unarchive_chat(chat_id.clone(), cx);
        }
    });
    shell.toast("Chat archived", Some(undo), cx);
}

/// Brings archived chat `chat_id` back and says so, with Undo archiving it again.
fn restore(shell: &mut Shell, chat_id: String, cx: &mut Cx<'_>) {
    if !gate(shell, "restore chats", cx) {
        return;
    }
    Session::unarchive_chat(chat_id.clone(), cx);
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "archive chats", cx) {
            Session::archive_chat(chat_id.clone(), cx);
        }
    });
    shell.toast("Chat restored", Some(undo), cx);
}

/// Asks whether to delete chat `chat_id`, titled `title`, for good, and deletes it if so.
fn confirm_delete(shell: &mut Shell, chat_id: String, title: &str, cx: &mut Cx<'_>) {
    if !gate(shell, "delete chats", cx) {
        return;
    }
    let delete = MenuItem::new("trash", "Delete", move |shell, cx| {
        if gate(shell, "delete chats", cx) {
            Session::delete_chat(chat_id.clone(), cx);
            shell.toast("Chat deleted", None, cx);
        }
    })
    .danger();
    let cancel = MenuItem::new("x", "Cancel", |_, _| {});
    shell.show_menu(Menu {
        title: Some(format!(
            "Delete \u{201c}{title}\u{201d}? This cannot be undone."
        )),
        items: vec![delete, cancel],
    });
}

/// Opens chat `chat`'s menu: pin, rename, archive or restore, and delete.
pub(crate) fn chat_menu(shell: &mut Shell, chat: &Chat) {
    let shown = title_of(chat);
    let archived = chat.archived_at.is_some();
    let mut items = Vec::with_capacity(4);
    if !archived {
        let id = chat.id.clone();
        items.push(if chat.pinned {
            MenuItem::new("push-pin-slash", "Unpin", move |shell, cx| {
                if gate(shell, "unpin chats", cx) {
                    Session::pin_chat(id.clone(), false, cx);
                }
            })
        } else {
            MenuItem::new("push-pin", "Pin", move |shell, cx| {
                if gate(shell, "pin chats", cx) {
                    Session::pin_chat(id.clone(), true, cx);
                }
            })
        });
    }
    items.push({
        let (id, title) = (chat.id.clone(), chat.title.clone());
        MenuItem::new("pencil-simple", "Rename", move |shell, cx| {
            if gate(shell, "rename chats", cx) {
                let id = id.clone();
                shell.ask("Rename chat", title.clone(), "Save", move |_, title, cx| {
                    Session::rename_chat(id.clone(), &title, cx);
                });
            }
        })
    });
    items.push({
        let id = chat.id.clone();
        if archived {
            MenuItem::new("arrow-counter-clockwise", "Restore", move |shell, cx| {
                restore(shell, id.clone(), cx);
            })
        } else {
            MenuItem::new("archive", "Archive", move |shell, cx| {
                archive(shell, id.clone(), cx);
            })
        }
    });
    items.push({
        let (id, title) = (chat.id.clone(), shown.clone());
        MenuItem::new("trash", "Delete", move |shell, cx| {
            confirm_delete(shell, id.clone(), &title, cx);
        })
        .danger()
    });
    shell.show_menu(Menu {
        title: Some(shown),
        items,
    });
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

/// Asks whether to remove project `project_id`, named `name`, from Patchwork, and removes it
/// if so. Its folder stays on the computer.
fn confirm_remove(shell: &mut Shell, project_id: String, name: &str, cx: &mut Cx<'_>) {
    if !gate(shell, "remove projects", cx) {
        return;
    }
    let remove = MenuItem::new("x", "Remove", move |shell, cx| {
        if gate(shell, "remove projects", cx) {
            Session::remove_project(project_id.clone(), cx);
            shell.toast(
                "Project removed. Its folder is still on your computer.",
                None,
                cx,
            );
        }
    })
    .danger();
    let cancel = MenuItem::new("x", "Cancel", |_, _| {});
    shell.show_menu(Menu {
        title: Some(format!(
            "Remove \u{201c}{name}\u{201d}? Its folder stays on your computer."
        )),
        items: vec![remove, cancel],
    });
}

/// Opens project `project_id`'s menu: a new chat in it, which `new_chat` starts, and remove.
pub(crate) fn project_menu(
    shell: &mut Shell,
    project_id: String,
    name: &str,
    new_chat: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
) {
    let new = MenuItem::new("note-pencil", "New chat", new_chat);
    let remove = {
        let name = name.to_string();
        MenuItem::new("x", "Remove", move |shell, cx| {
            confirm_remove(shell, project_id.clone(), &name, cx);
        })
        .danger()
    };
    shell.show_menu(Menu {
        title: Some(name.to_string()),
        items: vec![new, remove],
    });
}
