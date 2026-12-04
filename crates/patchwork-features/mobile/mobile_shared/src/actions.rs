//! What can be done to a chat or a project from a list: the menus a long press opens, and the
//! archive that says so with Undo.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::{App, Bounds, Pixels, Window};
use patchwork_client::{Features, Session};
use patchwork_design_theme::icons::IconName;
use patchwork_protocol::chats::Chat;

use crate::compat;
use crate::hold::Run;
use crate::overlay::{self, Item, Menu};

/// The title a chat with none is listed under.
pub const UNTITLED: &str = "New chat";

/// The title chat `chat` is listed under.
#[must_use]
pub fn title_of(chat: &Chat) -> String {
    if chat.title.trim().is_empty() {
        UNTITLED.to_string()
    } else {
        chat.title.clone()
    }
}

/// Archives chat `chat_id` and says so at the bottom, with Undo bringing it back.
pub(crate) fn archive(chat_id: String, window: &mut Window, cx: &mut App) {
    if !compat::gate("archive chats", Features::CHATS, window, cx) {
        return;
    }
    Session::archive_chat(chat_id.clone(), cx);
    let undo: Run = Rc::new(move |window, cx| {
        if compat::gate("restore chats", Features::CHATS, window, cx) {
            Session::unarchive_chat(chat_id.clone(), cx);
        }
    });
    overlay::toast("Chat archived", Some(undo), cx);
}

/// Brings archived chat `chat_id` back to its list and says so, with Undo archiving it again.
pub(crate) fn restore(chat_id: String, window: &mut Window, cx: &mut App) {
    if !compat::gate("restore chats", Features::CHATS, window, cx) {
        return;
    }
    Session::unarchive_chat(chat_id.clone(), cx);
    let undo: Run = Rc::new(move |window, cx| {
        if compat::gate("archive chats", Features::CHATS, window, cx) {
            Session::archive_chat(chat_id.clone(), cx);
        }
    });
    overlay::toast("Chat restored", Some(undo), cx);
}

/// Asks whether to delete chat `chat_id`, titled `title`, for good, and deletes it if so.
pub(crate) fn confirm_delete(chat_id: String, title: &str, window: &mut Window, cx: &mut App) {
    if !compat::gate("delete chats", Features::CHATS, window, cx) {
        return;
    }
    let delete = Item::new("Delete", IconName::Trash, move |window, cx| {
        if compat::gate("delete chats", Features::CHATS, window, cx) {
            Session::delete_chat(chat_id.clone(), cx);
            overlay::toast("Chat deleted", None, cx);
        }
    })
    .danger();
    let menu = Menu::confirm(
        format!("Delete \u{201c}{title}\u{201d}?"),
        "This deletes the chat and its messages for good. It can't be undone.",
        delete,
    );
    overlay::menu(menu, window, cx);
}

/// The key a held chat's row is lit by while its menu is up, in any list.
#[must_use]
pub fn chat_key(chat_id: &str) -> String {
    format!("chat:{chat_id}")
}

/// The key a held project's row is lit by while its menu is up, in any list.
#[must_use]
pub fn project_key(project_id: &str) -> String {
    format!("project:{project_id}")
}

/// The key a held agent's row is lit by while its menu is up.
#[must_use]
pub fn agent_key(agent_id: &str) -> String {
    format!("agent:{agent_id}")
}

/// Asks whether to delete agent `agent_id`, named `name`, and deletes it if so. Its runs go to
/// the archive.
fn confirm_delete_agent(agent_id: String, name: &str, window: &mut Window, cx: &mut App) {
    if !compat::gate("delete agents", Features::CHATS, window, cx) {
        return;
    }
    let delete = Item::new("Delete", IconName::Trash, move |window, cx| {
        if compat::gate("delete agents", Features::CHATS, window, cx) {
            Session::delete_agent(agent_id.clone(), cx);
            overlay::toast("Agent deleted", None, cx);
        }
    })
    .danger();
    let menu = Menu::confirm(format!("Delete \u{201c}{name}\u{201d}?"), "", delete);
    overlay::menu(menu, window, cx);
}

/// Opens the menu of agent `agent_id`, named `name`, beside its row at `at`: delete.
pub fn agent_menu(
    agent_id: String,
    name: &str,
    at: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let held = agent_key(&agent_id);
    let name = name.to_string();
    let delete = Item::new("Delete", IconName::Trash, move |window, cx| {
        confirm_delete_agent(agent_id.clone(), &name, window, cx);
    })
    .danger();
    overlay::menu(Menu::at(at, held, vec![delete]), window, cx);
}

/// Opens the menu of chat `chat` beside its row at `at`: pin when it is in a project, rename,
/// archive or restore, and delete.
pub fn chat_menu(chat: &Chat, at: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let title = title_of(chat);
    let mut items = Vec::with_capacity(4);
    // Only chats in a project can be pinned; the Patchwork refuses the rest.
    if chat.project_id.is_some() && chat.archived_at.is_none() {
        let (id, pinned) = (chat.id.clone(), chat.pinned);
        items.push(if pinned {
            Item::new("Unpin", IconName::PushPinSlash, move |window, cx| {
                if compat::gate("unpin chats", Features::CHATS, window, cx) {
                    Session::pin_chat(id.clone(), false, cx);
                }
            })
        } else {
            Item::new("Pin", IconName::PushPin, move |window, cx| {
                if compat::gate("pin chats", Features::CHATS, window, cx) {
                    Session::pin_chat(id.clone(), true, cx);
                }
            })
        });
    }
    items.push({
        let (id, title) = (chat.id.clone(), chat.title.clone());
        Item::new("Rename", IconName::PencilSimple, move |window, cx| {
            if compat::gate("rename chats", Features::CHATS, window, cx) {
                overlay::rename(id.clone(), &title, window, cx);
            }
        })
    });
    items.push({
        let id = chat.id.clone();
        if chat.archived_at.is_some() {
            Item::new(
                "Restore",
                IconName::ArrowCounterClockwise,
                move |window, cx| {
                    restore(id.clone(), window, cx);
                },
            )
        } else {
            Item::new("Archive", IconName::Archive, move |window, cx| {
                archive(id.clone(), window, cx);
            })
        }
    });
    items.push({
        let id = chat.id.clone();
        Item::new("Delete", IconName::Trash, move |window, cx| {
            confirm_delete(id.clone(), &title, window, cx);
        })
        .danger()
    });
    overlay::menu(Menu::at(at, chat_key(&chat.id), items), window, cx);
}

/// Asks whether to remove project `project_id`, named `name`, from Patchwork, and removes it
/// if so. Its folder stays on the computer.
pub(crate) fn confirm_remove(project_id: String, name: &str, window: &mut Window, cx: &mut App) {
    if !compat::gate("remove projects", Features::CHATS, window, cx) {
        return;
    }
    let remove = Item::new("Remove", IconName::X, move |window, cx| {
        if compat::gate("remove projects", Features::CHATS, window, cx) {
            Session::remove_project(project_id.clone(), cx);
            overlay::toast(
                "Project removed. Its folder is still on your computer.",
                None,
                cx,
            );
        }
    })
    .danger();
    let menu = Menu::confirm(
        format!("Remove \u{201c}{name}\u{201d}?"),
        "Its chats leave Patchwork with it. The folder and its files stay on your computer.",
        remove,
    );
    overlay::menu(menu, window, cx);
}

/// Opens the menu of project `project_id`, named `name`, beside its row at `at`: a new chat in
/// it, which `new_chat` starts, and remove.
pub fn project_menu(
    project_id: String,
    name: &str,
    new_chat: Run,
    at: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let held = project_key(&project_id);
    let new = Item::new("New chat", IconName::NotePencil, move |window, cx| {
        new_chat(window, cx);
    });
    let remove = {
        let name = name.to_string();
        Item::new("Remove", IconName::X, move |window, cx| {
            confirm_remove(project_id.clone(), &name, window, cx);
        })
        .danger()
    };
    overlay::menu(Menu::at(at, held, vec![new, remove]), window, cx);
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};

    use super::{UNTITLED, title_of};

    fn chat(title: &str) -> Chat {
        Chat {
            id: "a".to_string(),
            project_id: None,
            title: title.to_string(),
            agent: "claude".to_string(),
            model: None,
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status: ChatStatus::Idle,
            position: 0,
            created_at: 0,
            updated_at: 0,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
            run_of: None,
        }
    }

    #[test]
    fn a_chat_with_a_blank_title_is_listed_as_a_new_chat() {
        assert_eq!(title_of(&chat("  ")), UNTITLED);
        assert_eq!(title_of(&chat("Fix the build")), "Fix the build");
    }
}
