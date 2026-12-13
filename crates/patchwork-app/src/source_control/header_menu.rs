//! The repository's own actions, from the header's menu: fetching and syncing, and its branches,
//! stashes, tags and remotes, with the field that takes a name for one.

use std::rc::Rc;

use gpui::{
    Div, Entity, Focusable, KeyDownEvent, Role, Stateful, WeakEntity, Window, div, prelude::*, px,
};
use patchwork_client::local::core::source_control::{CommitOptions, RepoAction};

use super::git_status::{ChangesView, GitAction};
use super::ref_pickers::{Pending, Pick, Picker, StashPick, load_pickers, picker};
use gpui::component::ActiveTheme as _;
use gpui::component::menu::{PopupMenu, PopupMenuItem};
use gpui::component::input::{Input, InputEvent, InputState};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_md, radius_sm};
use gpui::component::button::ButtonVariants as _;

use patchwork_ui::icons::icon;

/// What marks the repository's menu among the view's menus.
pub(super) const REPO_MENU: &str = "repository";

/// The repository's menu: fetching and syncing, then its branches, stashes, tags and remotes,
/// each a submenu. The lists they pick from are read once each time it opens.
pub(super) fn repo_menu(
    view: &WeakEntity<ChangesView>,
    m: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let (root, remotes) = view.upgrade().map_or((None, Vec::new()), |v| {
        let v = v.read(cx);
        let remotes = v.sync.as_ref().map_or_else(Vec::new, |s| s.remotes.clone());
        (v.root.clone(), remotes)
    });
    let pending = Pending::default();
    let m = m
        .min_w(px(180.))
        .item(
            item(view, "Fetch", |this, _, cx| {
                this.act("Fetching…", RepoAction::Fetch { all: false }, cx);
            })
            .icon(IconName::ArrowDown),
        )
        .item(item(view, "Fetch all remotes", |this, _, cx| {
            this.act("Fetching…", RepoAction::Fetch { all: true }, cx);
        }))
        .item(item(view, "Pull", |this, _, cx| {
            this.run(GitAction::Pull, None, CommitOptions::default(), cx);
        }))
        .item(
            item(view, "Push", |this, window, cx| {
                this.start(GitAction::Push, window, cx);
            })
            .icon(IconName::ArrowUp),
        )
        .item(
            item(view, "Sync", |this, _, cx| {
                this.act("Syncing…", RepoAction::Sync, cx);
            })
            .icon(IconName::ArrowsClockwise),
        )
        .item(
            item(view, "Force push…", |this, window, cx| {
                this.confirm(
                    "Force push",
                    "Replace the remote branch with yours? Commits it has that you don't are \
                 lost, unless someone pushed since you last fetched.",
                    "Force push",
                    |this, cx| {
                        let action = RepoAction::Push {
                            remote: None,
                            force: true,
                        };
                        this.act("Pushing…", action, cx);
                    },
                    window,
                    cx,
                );
            })
            .danger(),
        )
        .separator();
    let m = m.submenu_with_icon(Some(IconName::GitBranch.into()), "Branch", window, cx, {
        let (view, pending) = (view.clone(), Rc::clone(&pending));
        move |m, window, cx| branch_menu(&view, &pending, m, window, cx)
    });
    let m = m.submenu("Stash", window, cx, {
        let (view, pending) = (view.clone(), Rc::clone(&pending));
        move |m, window, cx| stash_menu(&view, &pending, m, window, cx)
    });
    let m = m.submenu("Tag", window, cx, {
        let (view, pending) = (view.clone(), Rc::clone(&pending));
        move |m, window, cx| tag_menu(&view, &pending, m, window, cx)
    });
    let m = m.submenu("Remote", window, cx, {
        let view = view.clone();
        move |m, _, _| remote_menu(&view, &remotes, m)
    });
    if let Some(root) = root {
        load_pickers(view.clone(), root, pending, window, cx);
    }
    m
}

/// A submenu that lists what `which` picks from.
fn pick_submenu(
    m: PopupMenu,
    label: &str,
    which: Picker,
    pending: &Pending,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let pending = Rc::clone(pending);
    m.submenu(label.to_string(), window, cx, move |m, _, cx| {
        picker(m, which, &pending, cx)
    })
}

fn branch_menu(
    view: &WeakEntity<ChangesView>,
    pending: &Pending,
    m: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let mut pick = |m, label, p| pick_submenu(m, label, Picker::Ref(p), pending, window, cx);
    let m = m.min_w(px(180.)).item(
        item(view, "New branch…", |this, window, cx| {
            this.ask(Ask::NewBranch { from: None }, window, cx);
        })
        .icon(IconName::Plus),
    );
    let m = pick(m, "Check out", Pick::Checkout);
    let m = m.item(item(view, "Rename branch…", |this, window, cx| {
        this.ask(Ask::RenameBranch, window, cx);
    }));
    let m = pick(m, "Delete branch", Pick::Delete).separator();
    let m = pick(m, "Set upstream", Pick::Upstream);
    let m = pick(m, "Merge into Current", Pick::Merge);
    pick(m, "Rebase current onto", Pick::Rebase)
}

fn stash_menu(
    view: &WeakEntity<ChangesView>,
    pending: &Pending,
    m: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let save = |label: &str, untracked: bool, staged_only: bool| {
        item(view, label, move |this, window, cx| {
            let what = Ask::Stash {
                untracked,
                staged_only,
            };
            this.ask(what, window, cx);
        })
    };
    let m = m
        .min_w(px(200.))
        .item(item(
            view,
            "Save workspace snapshot…",
            |this, window, cx| {
                this.ask(Ask::Snapshot, window, cx);
            },
        ))
        .separator()
        .item(save("Stash changes…", false, false))
        .item(save("Stash including new files…", true, false))
        .item(save("Stash staged…", false, true))
        .separator();
    let mut pick = |m, label, p| pick_submenu(m, label, Picker::Stash(p), pending, window, cx);
    let m = pick(m, "Apply stash", StashPick::Apply);
    let m = pick(m, "Pop stash", StashPick::Pop);
    pick(m, "Drop stash", StashPick::Drop)
}

fn tag_menu(
    view: &WeakEntity<ChangesView>,
    pending: &Pending,
    m: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let m = m.min_w(px(180.)).item(
        item(view, "New tag…", |this, window, cx| {
            this.ask(Ask::Tag { at: None }, window, cx);
        })
        .icon(IconName::Plus),
    );
    pick_submenu(
        m,
        "Delete tag",
        Picker::Ref(Pick::DeleteTag),
        pending,
        window,
        cx,
    )
    .separator()
    .item(item(view, "Push tags", |this, _, cx| {
        this.act("Pushing tags…", RepoAction::PushTags, cx);
    }))
}

fn remote_menu(view: &WeakEntity<ChangesView>, remotes: &[String], m: PopupMenu) -> PopupMenu {
    let m = m.min_w(px(180.)).item(
        item(view, "Add remote…", |this, window, cx| {
            this.ask(Ask::RemoteName, window, cx);
        })
        .icon(IconName::Plus),
    );
    let m = if remotes.is_empty() { m } else { m.separator() };
    remotes.iter().cloned().fold(m, |m, name| {
        m.item(
            item(
                view,
                format!("Remove {name}…"),
                move |this, window, cx| {
                    let name = name.clone();
                    this.confirm(
                        "Remove remote",
                        &format!("Remove the remote {name}, with the branches fetched from it?"),
                        "Remove",
                        move |this, cx| {
                            this.act("Removing…", RepoAction::RemoveRemote { name }, cx);
                        },
                        window,
                        cx,
                    );
                },
            )
            .danger(),
        )
    })
}

/// What a typed name or message is for.
pub(super) enum Ask {
    /// A new branch, at the commit `from` or the one checked out.
    NewBranch {
        from: Option<String>,
    },
    RenameBranch,
    Snapshot,
    /// A stash entry's message, which may be left empty.
    Stash {
        untracked: bool,
        staged_only: bool,
    },
    /// A new tag, on the commit `at` or the one checked out.
    Tag {
        at: Option<String>,
    },
    RemoteName,
    RemoteUrl {
        name: String,
    },
}

impl Ask {
    fn label(&self) -> &'static str {
        match self {
            Self::NewBranch { .. } => "New branch name",
            Self::RenameBranch => "Branch name",
            Self::Snapshot => "Snapshot name",
            Self::Stash { .. } => "Stash message",
            Self::Tag { .. } => "Tag name",
            Self::RemoteName => "Remote name",
            Self::RemoteUrl { .. } => "Remote URL",
        }
    }
}

/// The field a repository action waits on, and what it is for.
pub(super) struct Asking {
    field: Entity<InputState>,
    what: Ask,
}

/// A menu row that runs `run` on the view.
pub(super) fn item(
    view: &WeakEntity<ChangesView>,
    label: impl Into<String>,
    run: impl Fn(&mut ChangesView, &mut Window, &mut Context<ChangesView>) + 'static,
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(label.into()).on_click(move |_, window, cx| {
        let _ = view.update(cx, |this, cx| run(this, window, cx));
    })
}

/// A menu row whose label is drawn in the theme's danger colour, for an action that loses work.
pub(super) trait Danger {
    #[must_use]
    fn danger(self) -> Self;
}

impl Danger for PopupMenuItem {
    fn danger(self) -> Self {
        let PopupMenuItem::Item {
            icon,
            label,
            disabled,
            checked,
            action,
            handler,
            ..
        } = self
        else {
            return self;
        };
        PopupMenuItem::ElementItem {
            icon,
            disabled,
            checked,
            action,
            render: Box::new(move |_, cx| {
                div()
                    .text_color(cx.theme().danger)
                    .child(label.clone())
                    .into_any_element()
            }),
            handler,
        }
    }
}

impl ChangesView {
    /// Does `action` in the repository off the main thread, showing `busy` meanwhile and what it
    /// did after, then reads the changes, the branch and the graph again.
    pub fn act(&mut self, busy: &'static str, action: RepoAction, cx: &mut Context<Self>) {
        let (Some(core), Some(id)) = (self.core(cx), self.project_id.clone()) else {
            return;
        };
        let chat = self.chat_id(cx);
        let shown = self.root.clone();
        self.error = None;
        self.result = None;
        self.busy = Some(busy.into());
        cx.notify();
        let task =
            cx.background_spawn(async move { core.repo_action(&id, chat.as_deref(), action) });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |this, cx| {
                // Another task's folder shows its own state; this one's result is not its.
                if this.root == shown {
                    match done {
                        Ok(note) => this.set_result(Some((note, None)), cx),
                        Err(e) => this.error = Some(e.to_string()),
                    }
                    this.busy = None;
                }
                // A failed action may have changed the files too, as a merge that conflicts.
                this.refresh_all(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows a field for the name or message `what` needs, and moves focus into it.
    pub(super) fn ask(&mut self, what: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let label = what.label();
        let current = match &what {
            Ask::RenameBranch => self.sync.as_ref().and_then(|s| s.branch.clone()),
            _ => None,
        };
        let field = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder(label);
            if let Some(current) = current {
                field.set_value(current, window, cx);
            }
            field
        });
        cx.subscribe_in(
            &field,
            window,
            |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.answer(window, cx),
                InputEvent::Change => cx.notify(),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        )
        .detach();
        window.focus(&field.read(cx).focus_handle(cx), cx);
        self.asking = Some(Asking { field, what });
        // The field is at the top of Changes, which may be closed or scrolled away.
        self.changes_open = true;
        self.list.scroll_to(gpui::ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    /// Acts on what was typed. A blank name drops the question; a stash needs no message.
    fn answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asking) = self.asking.take() else {
            return;
        };
        let text = asking.field.read(cx).value().trim().to_string();
        match asking.what {
            Ask::Snapshot => {
                self.act("Saving snapshot…", RepoAction::Snapshot { name: text }, cx);
            }
            Ask::Stash {
                untracked,
                staged_only,
            } => {
                let action = RepoAction::Stash {
                    message: text,
                    untracked,
                    staged_only,
                };
                self.act("Stashing…", action, cx);
            }
            _ if text.is_empty() => {}
            Ask::NewBranch { from } => {
                self.act(
                    "Creating…",
                    RepoAction::CreateBranch { name: text, from },
                    cx,
                );
            }
            Ask::RenameBranch => {
                self.act("Renaming…", RepoAction::RenameBranch { name: text }, cx);
            }
            Ask::Tag { at } => {
                let action = RepoAction::CreateTag {
                    name: text,
                    message: String::new(),
                    at,
                };
                self.act("Tagging…", action, cx);
            }
            Ask::RemoteName => self.ask(Ask::RemoteUrl { name: text }, window, cx),
            Ask::RemoteUrl { name } => {
                self.act("Adding…", RepoAction::AddRemote { name, url: text }, cx);
            }
        }
        cx.notify();
    }

    /// The field a repository action waits on, with a button that drops the question. Enter
    /// answers and Escape drops it.
    pub(super) fn ask_field(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let asking = self.asking.as_ref()?;

        Some(
            div()
                .id("repository-ask")
                .role(Role::Group)
                .aria_label(asking.what.label())
                .h_7()
                .flex()
                .items_center()
                .gap_1()
                .pl_2()
                .pr_1()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.accent)
                .bg(t.bg_input)
                .text_size(px(fs_md()))
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        this.asking = None;
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&asking.field)
                            .appearance(false)
                            .aria_label(asking.what.label()),
                    ),
                )
                .child(
                    patchwork_ui::button("repository-ask-cancel")
                        .ghost()
                        .accessibility_label("Cancel")
                        .tooltip("Cancel")
                        .size_5()
                        .p_0()
                        .rounded(px(radius_sm()))
                        .text_color(t.text_muted)
                        .child(icon(IconName::X, 12.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.asking = None;
                            cx.notify();
                        })),
                ),
        )
    }
}
