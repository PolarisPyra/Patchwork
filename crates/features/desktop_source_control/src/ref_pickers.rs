//! The lists a repository action picks from: branches, tags and stash entries, and what is done
//! with the one picked.

// Rust guideline compliant 2026-11-28

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{PromptLevel, WeakEntity, Window, prelude::*, px};
use patchwork_client::local::core::source_control::{GitBranch, GitStash, RepoAction};

use super::git_status::ChangesView;
use super::header_menu::item;
use gpui::component::menu::{PopupMenu, PopupMenuItem};

/// What a branch or tag picked from a list is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    Checkout,
    Delete,
    Upstream,
    Merge,
    Rebase,
    DeleteTag,
}

impl Pick {
    fn offers(self, r: &GitBranch) -> bool {
        match self {
            Self::Checkout | Self::Merge | Self::Rebase => !r.current,
            Self::Delete => r.kind == "local" && !r.current,
            Self::Upstream => r.kind == "remote",
            Self::DeleteTag => r.kind == "tag",
        }
    }

    /// What to say when there is nothing to pick.
    fn none(self) -> &'static str {
        match self {
            Self::Upstream => "No remote branches",
            Self::DeleteTag => "No tags",
            _ => "No other branches",
        }
    }
}

/// What a stash entry picked from the list is for.
#[derive(Clone, Copy)]
pub(super) enum StashPick {
    Apply,
    Pop,
    Drop,
}

/// A list in the repository's menu, filled once the branches and stashes are read.
#[derive(Clone, Copy)]
pub(super) enum Picker {
    Ref(Pick),
    Stash(StashPick),
}

/// The lists one opening of the repository's menu waits to fill.
pub(super) type Pending = Rc<RefCell<Vec<(WeakEntity<PopupMenu>, Picker)>>>;

/// A list shows this many rows before it scrolls.
const PICKER_MAX_H: f32 = 320.;

/// A list to pick from, saying it is loading until [`load_pickers`] fills it.
pub(super) fn picker(
    m: PopupMenu,
    picker: Picker,
    pending: &Pending,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    pending.borrow_mut().push((cx.weak_entity(), picker));
    m.min_w(px(180.))
        .max_h(px(PICKER_MAX_H))
        .scrollable(true)
        .item(PopupMenuItem::new("Loading…").disabled(true))
}

/// Reads the branches, tags and stash of `root` once, off the main thread, and fills every list
/// in `pending` from them.
pub(super) fn load_pickers(
    view: WeakEntity<ChangesView>,
    root: String,
    pending: Pending,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) {
    let read = cx.background_spawn(async move {
        use patchwork_client::local::core::source_control::{git_branches, git_stashes};
        let refs = git_branches(&root).map_err(|e| e.to_string());
        let stashes = git_stashes(&root).map_err(|e| e.to_string());
        (refs, stashes)
    });
    cx.spawn_in(window, async move |_, cx| {
        let (refs, stashes) = read.await;
        for (menu, picker) in pending.take() {
            let _ = menu.update_in(cx, |menu, window, cx| {
                menu.rebuild(window, cx, |m, _, _| {
                    let rows = match picker {
                        Picker::Ref(pick) => ref_rows(&view, pick, &refs),
                        Picker::Stash(pick) => stash_rows(&view, pick, &stashes),
                    };
                    rows.into_iter().fold(m, PopupMenu::item)
                });
            });
        }
    })
    .detach();
}

/// A row that says why there is nothing to pick.
fn note(text: impl Into<String>) -> PopupMenuItem {
    PopupMenuItem::new(text.into()).disabled(true)
}

/// The branches and tags `pick` can take, each kind under a line.
fn ref_rows(
    view: &WeakEntity<ChangesView>,
    pick: Pick,
    refs: &Result<Vec<GitBranch>, String>,
) -> Vec<PopupMenuItem> {
    let refs = match refs {
        Ok(refs) => refs,
        Err(e) => return vec![note(format!("Couldn't read branches: {e}"))],
    };
    let names = grouped(pick, refs);
    if names.is_empty() {
        return vec![note(pick.none())];
    }
    names
        .into_iter()
        .map(|name| match name {
            None => PopupMenuItem::separator(),
            Some(name) => item(view, name.clone(), move |this, window, cx| {
                this.picked(pick, name.clone(), window, cx);
            }),
        })
        .collect()
}

/// The names `pick` offers from `refs`, in order, with `None` where the kind changes.
fn grouped(pick: Pick, refs: &[GitBranch]) -> Vec<Option<String>> {
    let mut kind: Option<&str> = None;
    let mut rows = Vec::new();
    for r in refs.iter().filter(|r| pick.offers(r)) {
        if kind.is_some_and(|k| k != r.kind) {
            rows.push(None);
        }
        kind = Some(&r.kind);
        rows.push(Some(r.name.clone()));
    }
    rows
}

/// The stash's entries, to apply, pop or drop.
fn stash_rows(
    view: &WeakEntity<ChangesView>,
    pick: StashPick,
    stashes: &Result<Vec<GitStash>, String>,
) -> Vec<PopupMenuItem> {
    let stashes = match stashes {
        Ok(stashes) => stashes,
        Err(e) => return vec![note(format!("Couldn't read the stash: {e}"))],
    };
    if stashes.is_empty() {
        return vec![note("Nothing is stashed")];
    }
    stashes
        .iter()
        .map(|entry| {
            let (index, message) = (entry.index, entry.message.clone());
            item(view, entry.message.clone(), move |this, window, cx| {
                this.picked_stash(pick, index, &message, window, cx);
            })
        })
        .collect()
}

impl ChangesView {
    fn picked(&mut self, pick: Pick, name: String, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::Checkout => {
                let action = RepoAction::Checkout {
                    name,
                    detached: false,
                };
                self.act("Checking out…", action, cx);
            }
            Pick::Upstream => {
                self.act(
                    "Setting upstream…",
                    RepoAction::SetUpstream { upstream: name },
                    cx,
                );
            }
            Pick::Merge => self.act("Merging…", RepoAction::Merge { name }, cx),
            Pick::Rebase => self.act("Rebasing…", RepoAction::Rebase { onto: name }, cx),
            Pick::DeleteTag => self.confirm(
                "Delete tag",
                &format!("Delete the tag {name}? The remote keeps its own."),
                "Delete",
                move |this, cx| this.act("Deleting…", RepoAction::DeleteTag { name }, cx),
                window,
                cx,
            ),
            Pick::Delete => {
                let answer = window.prompt(
                    PromptLevel::Warning,
                    "Delete branch",
                    Some(&format!(
                        "Delete the branch {name}? Commits only it has are kept unless you \
                         delete it even if unmerged."
                    )),
                    &["Delete", "Delete even if unmerged", "Cancel"],
                    cx,
                );
                cx.spawn(async move |this, cx| {
                    let force = match answer.await {
                        Ok(0) => false,
                        Ok(1) => true,
                        _ => return,
                    };
                    let _ = this.update(cx, |this, cx| {
                        this.act("Deleting…", RepoAction::DeleteBranch { name, force }, cx);
                    });
                })
                .detach();
            }
        }
    }

    fn picked_stash(
        &mut self,
        pick: StashPick,
        index: usize,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            StashPick::Apply | StashPick::Pop => {
                let drop = matches!(pick, StashPick::Pop);
                self.act("Applying…", RepoAction::StashApply { index, drop }, cx);
            }
            StashPick::Drop => self.confirm(
                "Drop stash",
                &format!("Delete the stash “{message}”? Its changes are lost."),
                "Drop",
                move |this, cx| this.act("Dropping…", RepoAction::StashDrop { index }, cx),
                window,
                cx,
            ),
        }
    }
}
