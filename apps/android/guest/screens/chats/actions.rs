//! What picked chats or projects offer: pin, archive with Undo, restore and delete chats, and
//! remove projects.

use std::rc::Rc;

use gpui::App;
use patchwork_client::{Features, Session};
use patchwork_domain::projects::ProjectSort;
use patchwork_protocol::chats::ChatStatus;
use crate::shared::prefs::MobilePrefs;
use crate::shared::{Haptic, count, haptic};

use crate::screens::chat::gate;
use crate::shell::{Confirm, Menu, MenuItem, Shell};
use crate::ui::{Action, Cx};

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
    if ids.is_empty() || !gate(shell, action, Features::CHATS, cx) {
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
    if ids.is_empty() || !gate(shell, "archive chats", Features::CHATS, cx) {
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
        if gate(shell, "restore chats", Features::CHATS, cx) {
            for id in &ids {
                Session::unarchive_chat(id.clone(), cx);
            }
        }
    });
    shell.toast(words, Some(undo), cx);
}

/// Brings archived chats `ids` back and says so, with Undo archiving them again.
pub(crate) fn restore_many(shell: &mut Shell, ids: Vec<String>, cx: &mut Cx<'_>) {
    if ids.is_empty() || !gate(shell, "restore chats", Features::CHATS, cx) {
        return;
    }
    for id in &ids {
        Session::unarchive_chat(id.clone(), cx);
    }
    haptic(Haptic::Confirm, cx);
    let words = format!("{} restored", chats_word(ids.len()));
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "archive chats", Features::CHATS, cx) {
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
    if ids.is_empty() || !gate(shell, "delete chats", Features::CHATS, cx) {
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
                if gate(shell, "delete chats", Features::CHATS, cx) {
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

/// Whether projects `ids` are all pinned, and there is one at least.
pub(crate) fn all_projects_pinned(ids: &[String], cx: &App) -> bool {
    let projects = &Session::get(cx).projects.list;
    !ids.is_empty()
        && ids
            .iter()
            .all(|id| projects.iter().any(|p| &p.id == id && p.pinned))
}

/// Pins projects `ids`, or unpins them when `pin` is false.
pub(crate) fn pin_projects(shell: &mut Shell, ids: &[String], pin: bool, cx: &mut Cx<'_>) {
    let action = if pin {
        "pin projects"
    } else {
        "unpin projects"
    };
    if ids.is_empty() || !gate(shell, action, Features::CHATS, cx) {
        return;
    }
    for id in ids {
        Session::pin_project(id.clone(), pin, cx);
    }
    haptic(Haptic::Confirm, cx);
}

fn projects_word(n: usize) -> String {
    count(n, "project", "projects")
}

/// Archives idle projects in `ids` and says so, with Undo bringing them back. Projects with a
/// running chat are left alone.
pub(crate) fn archive_projects(shell: &mut Shell, ids: Vec<String>, cx: &mut Cx<'_>) {
    if ids.is_empty() || !gate(shell, "archive projects", Features::CHATS, cx) {
        return;
    }
    let ids: Vec<String> = {
        let chats = &Session::get(cx).chats.list;
        ids.into_iter()
            .filter(|id| {
                !chats.iter().any(|c| {
                    c.project_id.as_deref() == Some(id.as_str()) && c.status == ChatStatus::Running
                })
            })
            .collect()
    };
    if ids.is_empty() {
        shell.toast("Stop running tasks before archiving", None, cx);
        return;
    }
    for id in &ids {
        Session::archive_project(id.clone(), true, cx);
    }
    haptic(Haptic::Confirm, cx);
    let words = format!("{} archived", projects_word(ids.len()));
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "restore projects", Features::CHATS, cx) {
            for id in &ids {
                Session::archive_project(id.clone(), false, cx);
            }
        }
    });
    shell.toast(words, Some(undo), cx);
}

/// Brings archived projects `ids` back and says so, with Undo archiving them again.
pub(crate) fn restore_projects(shell: &mut Shell, ids: Vec<String>, cx: &mut Cx<'_>) {
    if ids.is_empty() || !gate(shell, "restore projects", Features::CHATS, cx) {
        return;
    }
    for id in &ids {
        Session::archive_project(id.clone(), false, cx);
    }
    haptic(Haptic::Confirm, cx);
    let words = format!("{} restored", projects_word(ids.len()));
    let undo: Action = Rc::new(move |shell, cx| {
        if gate(shell, "archive projects", Features::CHATS, cx) {
            for id in &ids {
                Session::archive_project(id.clone(), true, cx);
            }
        }
    });
    shell.toast(words, Some(undo), cx);
}

/// Opens the native menu to pick how active projects are sorted.
pub(crate) fn project_sort_menu(shell: &mut Shell, cx: &App) {
    let current = MobilePrefs::get(cx).project_sort;
    let items = ProjectSort::ALL
        .into_iter()
        .map(|choice| {
            MenuItem::new(choice.label(), move |_, cx| {
                let mut prefs = MobilePrefs::get(cx);
                if prefs.project_sort != choice {
                    prefs.project_sort = choice;
                    MobilePrefs::set(prefs, cx);
                    haptic(Haptic::VirtualKey, cx);
                }
            })
        })
        .collect();
    shell.show_menu(
        Menu {
            title: Some(format!("Sort projects, {}", current.label())),
            items,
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
    if ids.is_empty() || !gate(shell, "remove projects", Features::CHATS, cx) {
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
                if gate(shell, "remove projects", Features::CHATS, cx) {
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
