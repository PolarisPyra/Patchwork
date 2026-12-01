//! The status above the composer of a task that works in its own worktree: what it changed that
//! the project doesn't have yet, how far behind the project it is, and Merge, Update and Discard.
//!
//! Its files open on their diffs, and its menu copies or opens its folder.

// Rust guideline compliant 2026-11-29

use gpui::component::button::ButtonCustomVariant;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui::component::tag::Tag;
use gpui::component::toolbar::Toolbar;
use gpui::component::tooltip::Tooltip;
use crate::prelude::*;
use patchwork_client::GitModel;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::oneshot;
use gpui::{
    Anchor, ClipboardItem, FontWeight, PromptButton, PromptLevel, Role, SharedString, Stateful,
    StyleRefinement, Window, div, prelude::*, px,
};
use patchwork_platform::ssh::is_remote;
use patchwork_client::local::core::merge_queue::MergeStage;
use patchwork_client::local::core::worktree::WorktreeState;
use patchwork_client::local::core::{Core, Error};

use super::goal_bar::strip_action;
use crate::composer::choices::{self, Choice};
use gpui::component::menu::DropdownMenu as _;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_sm, fs_xs, radius_sm};
use patchwork_design_icons::icon;
use crate::window::{is_working};

/// The tallest the list of files grows before it scrolls.
const FILES_MAX_HEIGHT: f32 = 140.;

/// How often a queued task's place in the merge queue is read again.
const QUEUE_POLL: Duration = Duration::from_secs(1);

/// What the strip does to the task's worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Merge,
    Update,
    Discard,
    SwitchBack,
    CleanUp,
}

impl Step {
    fn busy(self) -> &'static str {
        match self {
            Self::Merge => "Merging…",
            Self::Update => "Updating…",
            Self::Discard => "Discarding…",
            Self::SwitchBack => "Switching back…",
            Self::CleanUp => "Cleaning up…",
        }
    }

    /// Runs the step on task `id`, and returns what to tell the user when it went through.
    /// `waiting` is called when another merge holds a merge up.
    fn run(self, core: &Core, id: &str, waiting: impl FnOnce()) -> Result<Option<String>, Error> {
        match self {
            Self::Merge => core
                .merge_chat(id, waiting)
                .map(|into| Some(format!("Merged into {into}"))),
            Self::Update => core
                .update_worktree(id)
                .map(|from| Some(format!("Brought in {from}"))),
            Self::Discard => core.discard_chat_changes(id).map(|()| None),
            Self::SwitchBack => core.restore_worktree_branch(id).map(|()| None),
            Self::CleanUp => core
                .clean_up_worktree(id)
                .map(|_| Some("Cleaned up".to_owned())),
        }
    }
}

/// The open task's worktree as last read, and what the strip is doing with it.
pub struct WorktreeStrip {
    /// The task, and what it looked like when its worktree was read, so a change reads it again.
    key: (String, usize, bool),
    state: Option<WorktreeState>,
    /// Why the task has no worktree although it was to get one, so it edits the project itself.
    failed: Option<String>,
    busy: Option<&'static str>,
    error: Option<String>,
    /// The last merge conflicted, so the strip offers to have the task resolve it.
    conflicted: bool,
    /// The last step ran out of time, so the strip offers to run it again.
    retry: Option<Step>,
    note: Option<String>,
    /// Where the task stands in the merge queue, None when it isn't in it.
    queued: Option<MergeStage>,
    open: bool,
}

/// The key a task's worktree is read again on: its id, how many messages it has, and whether
/// it is working.
fn key_of<W: ChatWindow>(w: &W) -> Option<(String, usize, bool)> {
    let chat = w.chat.as_ref()?;
    chat.project_id.as_ref()?;
    Some((chat.id.clone(), chat.messages.len(), is_working(chat)))
}

/// The window's worktree status methods, for any [`ChatWindow`].
pub trait WorktreeStatusExt: ChatWindow {
    /// The folder the open task works in when that is its own worktree.
    fn chat_folder(&self) -> Option<String> {
        let id = &self.chat.as_ref()?.id;
        let strip = self.worktree.as_ref().filter(|s| &s.key.0 == id)?;
        strip.state.as_ref().map(|s| s.worktree.root.clone())
    }

    /// Whether the open task's worktree holds anything yet: files changed there, or commits.
    fn chat_worktree_changed(&self) -> bool {
        let id = self.chat.as_ref().map(|t| &t.id);
        self.worktree
            .as_ref()
            .filter(|s| Some(&s.key.0) == id)
            .and_then(|s| s.state.as_ref())
            .is_some_and(|s| !s.changes.is_empty() || s.commits > 0)
    }

    /// Reads the open task's worktree off the main thread when the task changed since it was
    /// last read.
    fn load_worktree(&mut self, cx: &mut Context<Self>) {
        let Some(key) = key_of(self) else {
            self.park_worktree();
            return;
        };
        if self.worktree.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let same_task = self.worktree.as_ref().is_some_and(|s| s.key.0 == key.0);
        if let Some(strip) = self.worktree.as_mut().filter(|_| same_task) {
            strip.key = key.clone();
        } else {
            self.park_worktree();
            let strip = match self.parked_worktrees.remove(&key.0) {
                Some(parked) => WorktreeStrip {
                    key: key.clone(),
                    ..parked
                },
                None => WorktreeStrip {
                    key: key.clone(),
                    state: None,
                    failed: None,
                    busy: None,
                    error: None,
                    conflicted: false,
                    retry: None,
                    note: None,
                    queued: None,
                    open: false,
                },
            };
            self.worktree = Some(strip);
        }
        self.follow_merge(cx);
        let core = Arc::clone(&self.core);
        let id = key.0.clone();
        let task =
            cx.background_spawn(
                async move { (core.worktree_state(&id), core.worktree_failure(&id)) },
            );
        cx.spawn(async move |this, cx| {
            let (read, failed) = task.await;
            this.update(cx, |this, cx| {
                let Some(strip) = this.worktree.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                let had = strip.state.as_ref().map(|s| s.worktree.root.clone());
                strip.failed = failed;
                match read {
                    Ok(state) => strip.state = state,
                    Err(e) => {
                        log::warn!(error:% = e; "could not read the task's worktree: {{error}}");
                    }
                }
                // Replies' files were read from the project's folder before the worktree was known.
                if strip.state.as_ref().map(|s| s.worktree.root.clone()) != had {
                    GitModel::update(cx, |git, _| git.reply_files.clear());
                    // A task's first turn makes its worktree, which Source Control then shows.
                    this.read_git(false, cx);
                }
                this.sync_panel(cx);
                cx.notify();
            })
        })
        .detach();
    }

    /// Sets the open task's strip aside as another task opens, keeping it while a step runs or
    /// left something to say.
    fn park_worktree(&mut self) {
        let Some(strip) = self.worktree.take() else {
            return;
        };
        if strip.busy.is_some()
            || strip.queued.is_some()
            || strip.error.is_some()
            || strip.note.is_some()
            || strip.conflicted
        {
            self.parked_worktrees.insert(strip.key.0.clone(), strip);
        }
    }

    /// Task `id`'s strip, whether its task is open or was set aside.
    fn strip_for(&mut self, id: &str) -> Option<&mut WorktreeStrip> {
        let ui: &mut crate::ChatUi = self;
        match ui.worktree.as_mut() {
            Some(strip) if strip.key.0 == id => Some(strip),
            _ => ui.parked_worktrees.get_mut(id),
        }
    }

    /// Reads the open task's worktree again, whatever was read before.
    fn reload_worktree(&mut self, cx: &mut Context<Self>) {
        if let Some(strip) = self.worktree.as_mut() {
            strip.key.1 = usize::MAX;
        }
        self.load_worktree(cx);
    }

    /// Runs `step` on the open task's worktree off the main thread, then reads it again.
    fn worktree_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(id) = self.worktree.as_ref().map(|s| s.key.0.clone()) {
            self.worktree_step_on(&id, step, cx);
        }
    }

    /// Runs `step` on task `id`'s worktree, while its strip is still around.
    fn worktree_step_on(&mut self, id: &str, step: Step, cx: &mut Context<Self>) {
        let Some(strip) = self.strip_for(id) else {
            return;
        };
        if strip.busy.is_some() {
            return;
        }
        strip.busy = Some(step.busy());
        strip.error = None;
        strip.note = None;
        strip.retry = None;
        let id = strip.key.0.clone();
        let core = Arc::clone(&self.core);
        let (waiting, waited) = oneshot::channel::<()>();
        let task = {
            let id = id.clone();
            cx.background_spawn(async move {
                step.run(&core, &id, move || {
                    let _ = waiting.send(());
                })
            })
        };
        // A merge held up by another says so until it gets its turn.
        let held_id = id.clone();
        cx.spawn(async move |this, cx| {
            if waited.await.is_err() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(strip) = this.strip_for(&held_id)
                    && strip.busy.is_some()
                {
                    strip.busy = Some("Waiting for another merge…");
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let done = task.await;
            this.update(cx, |this, cx| {
                if let Some(strip) = this.strip_for(&id) {
                    strip.busy = None;
                    match done {
                        Ok(note) => {
                            strip.note = note;
                            strip.conflicted = false;
                        }
                        Err(e) => {
                            strip.retry = e.is_timed_out().then_some(step);
                            let e = e.to_string();
                            strip.conflicted = e.starts_with("Merging would conflict")
                                || e.starts_with("Updating would conflict");
                            strip.error = Some(e);
                        }
                    }
                }
                this.reload_worktree(cx);
                this.reload_worktree_marks(cx);
                this.load_git(cx);
            })
        })
        .detach();
        cx.notify();
    }

    /// Puts the open task in the merge queue, or takes it out.
    fn queue_worktree(&mut self, queue: bool, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let Some(strip) = self.worktree.as_mut() else {
            return;
        };
        let id = strip.key.0.clone();
        if queue {
            strip.note = None;
            strip.conflicted = false;
            strip.retry = None;
            strip.error = core.queue_merge(&id).err().map(|e| e.to_string());
        } else {
            core.leave_merge_queue(&id);
        }
        self.follow_merge(cx);
        cx.notify();
    }

    /// Shows what came of the open task's time in the merge queue, and follows it while it is
    /// queued.
    fn follow_merge(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let Some(strip) = self.worktree.as_mut() else {
            return;
        };
        let id = strip.key.0.clone();
        match core.take_merge_outcome(&id) {
            Some(Ok(into)) => strip.note = Some(format!("Merged into {into}")),
            Some(Err(e)) => strip.error = Some(format!("Not merged: {e}")),
            None => {}
        }
        let followed = strip.queued.is_some();
        strip.queued = core.merge_stage(&id);
        if followed || strip.queued.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(QUEUE_POLL).await;
                let more = this.update(cx, |this, cx| this.merge_moved(&id, cx));
                if !more.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Reads where task `id` stands in the merge queue, and returns whether it still is in it.
    fn merge_moved(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let stage = self.core.merge_stage(id);
        let Some(strip) = self.strip_for(id) else {
            return false;
        };
        if strip.queued != stage {
            strip.queued = stage;
            cx.notify();
        }
        if stage.is_some() {
            return true;
        }
        // One that was set aside shows what came of it when its task opens.
        if self.worktree.as_ref().is_some_and(|s| s.key.0 == id) {
            self.reload_worktree(cx);
        }
        self.reload_worktree_marks(cx);
        self.load_git(cx);
        false
    }

    fn discard_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(strip) = self.worktree.as_ref() else {
            return;
        };
        let Some(state) = strip.state.as_ref() else {
            return;
        };
        // The answer may come after another task opened; it discards this one's or nothing.
        let id = strip.key.0.clone();
        let detail = discard_detail(state);
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard this task's changes?",
            Some(&detail),
            &[PromptButton::ok("Discard"), PromptButton::cancel("Keep")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| this.worktree_step_on(&id, Step::Discard, cx));
        })
        .detach();
    }

    /// Runs the step that ran out of time again.
    fn retry_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.worktree.as_ref().and_then(|s| s.retry) {
            Some(Step::Discard) => self.discard_worktree(window, cx),
            Some(step) => self.worktree_step(step, cx),
            None => {}
        }
    }

    /// Asks the task to bring in the project's branch and resolve what conflicts.
    fn resolve_worktree(&mut self, cx: &mut Context<Self>) {
        let into = GitModel::read(cx)
            .branch
            .clone()
            .unwrap_or_else(|| "the project's branch".into());
        if let Some(strip) = self.worktree.as_mut() {
            strip.conflicted = false;
            strip.error = None;
        }
        self.send(
            format!("Merge {into} into this branch, resolve the conflicts, and commit the result."),
            Vec::new(),
            None,
            None,
            cx,
        );
    }
}

impl<W: ChatWindow> WorktreeStatusExt for W {}

/// What discarding drops: "3 changed files go back to how the project has them, and 2 unmerged
/// commits are dropped."
fn discard_detail(state: &WorktreeState) -> String {
    let files = match state.changes.len() {
        0 => None,
        1 => Some("1 changed file goes back to how the project has it".to_owned()),
        n => Some(format!(
            "{n} changed files go back to how the project has them"
        )),
    };
    let commits = match state.commits {
        0 => None,
        1 => Some("1 unmerged commit is dropped".to_owned()),
        n => Some(format!("{n} unmerged commits are dropped")),
    };
    let parts: Vec<String> = files.into_iter().chain(commits).collect();
    let shared = match state.shared_with.as_slice() {
        [] => String::new(),
        [one] => format!(" \"{one}\" works in this worktree too and loses its changes as well."),
        many => format!(
            " {} other tasks work in this worktree too and lose their changes as well: {}.",
            many.len(),
            many.iter()
                .map(|t| format!("\"{t}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    format!("{}.{shared}", parts.join(", and "))
}

/// Where a queued task stands.
fn queue_label(stage: MergeStage) -> String {
    match stage {
        MergeStage::Waiting { ahead: 0 } => "Queued to merge".into(),
        MergeStage::Waiting { ahead } => format!("Queued to merge · {ahead} ahead"),
        MergeStage::Updating => "Bringing in the project…".into(),
        MergeStage::Checking => "Running the project's checks…".into(),
        MergeStage::Merging => "Merging…".into(),
        MergeStage::Returned => "Queued · the agent is fixing it".into(),
    }
}

/// "3 files changed · 1 commit · 2 behind".
fn summary(state: &WorktreeState) -> String {
    let mut parts = Vec::new();
    match state.changes.len() {
        0 => {}
        1 => parts.push("1 file changed".to_owned()),
        n => parts.push(format!("{n} files changed")),
    }
    match state.commits {
        0 => {}
        1 => parts.push("1 commit".to_owned()),
        n => parts.push(format!("{n} commits")),
    }
    if state.behind > 0 {
        parts.push(format!("{} behind", state.behind));
    }
    parts.join(" · ")
}

/// One line of the strip's status as a tag: red with a warning for what went wrong, quiet for
/// what went through. A line too long for the strip is cut short, so its owner shows it whole
/// in a tooltip.
fn status_tag(text: SharedString, failed: bool) -> Tag {
    if failed {
        Tag::danger()
    } else {
        Tag::secondary()
    }
    .outline()
    .small()
    .min_w_0()
    .gap_1()
    .text_size(px(fs_xs()))
    .when(failed, |tag| {
        tag.child(icon(IconName::Warning, 12.).flex_none())
    })
    .child(div().min_w_0().truncate().child(text))
}

/// The status of a task that was to get a worktree and edits the project's own folder instead.
fn no_worktree(error: &str) -> Stateful<gpui::Div> {
    let text: SharedString = format!("No worktree, so this task edits the project: {error}").into();
    div()
        .id("worktree")
        .role(Role::Alert)
        .aria_label(text.clone())
        .flex()
        .min_w_0()
        .items_center()
        .tooltip({
            let text = text.clone();
            move |window, cx| Tooltip::new(text.clone()).build(window, cx)
        })
        .child(status_tag(text, true))
}

/// The open task's worktree, when it works in one and there is something to say about it.
///
/// That is its status for the composer's controls, before Format, and its changed files when
/// that status is opened, which go above the composer.
pub fn worktree_strip<W: ChatWindow>(
    w: &W,
    t: &Theme,
    cx: &mut Context<W>,
) -> (Option<Stateful<gpui::Div>>, Option<Stateful<gpui::Div>>) {
    let working = w.chat.as_ref().is_some_and(is_working);
    let Some(strip) = w.worktree.as_ref() else {
        return (None, None);
    };
    if strip.state.is_none()
        && let Some(failed) = &strip.failed
    {
        return (Some(no_worktree(failed)), None);
    }
    let Some(state) = strip.state.clone() else {
        return (None, None);
    };
    let pending = !state.changes.is_empty() || state.commits > 0;
    let off_branch = state.off_branch.clone();
    let landed_on = state.landed_on.clone();
    let queued = strip.queued;
    let idle = strip.busy.is_none() && !working && queued.is_none();
    let can_queue = strip.busy.is_none() && queued.is_none();
    let (open, conflicted, retry) = (strip.open, strip.conflicted, strip.retry.is_some());
    let message = strip
        .error
        .clone()
        .map(|e| (e, true))
        .or_else(|| {
            off_branch.clone().filter(|_| idle).map(|on| {
                let branch = &state.worktree.branch;
                (format!("On {on} instead of {branch}"), true)
            })
        })
        .or_else(|| strip.note.clone().map(|n| (n, false)))
        .or_else(|| {
            landed_on
                .clone()
                .filter(|_| idle)
                .map(|on| (format!("{on} already has these changes"), false))
        });
    let retry = idle && retry && strip.error.is_some();
    // Nothing to merge or bring in, nothing running and nothing to report: the line stays blank.
    if !pending
        && state.behind == 0
        && strip.busy.is_none()
        && queued.is_none()
        && message.is_none()
        && !conflicted
    {
        return (None, None);
    }
    let (muted, fg) = (t.text_muted, t.text);
    // Opening it shows the changed files and the Discard and Merge buttons.
    let can_open = pending;
    let branch: SharedString = state.worktree.branch.clone().into();
    // While only a note or an error shows, it still says the task works in its own worktree.
    let label: SharedString = strip
        .busy
        .map(str::to_owned)
        .or_else(|| queued.map(queue_label))
        .or_else(|| (pending || state.behind > 0).then(|| summary(&state)))
        .unwrap_or_else(|| "Worktree".to_owned())
        .into();
    let toggle = patchwork_design_theme::button("worktree-toggle")
        .custom(ButtonCustomVariant::new(cx).foreground(fg))
        .accessibility_label(label.clone())
        .when(can_open, |b| b.aria_expanded(open))
        .flex_none()
        .h_auto()
        .px_0()
        .line_height(px(16.))
        .text_color(muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_xs()))
                .child(
                    icon(IconName::Folders, 13.)
                        .flex_none()
                        .text_color(t.accent_text),
                )
                .child(
                    div()
                        .id("worktree-state")
                        .role(Role::Status)
                        .aria_label(label.clone())
                        .flex_none()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(label),
                )
                .child(
                    Tag::secondary()
                        .outline()
                        .min_w_0()
                        .child(div().min_w_0().truncate().child(branch)),
                )
                .when(can_open, |b| {
                    b.child(
                        icon(
                            if open {
                                IconName::CaretDown
                            } else {
                                IconName::CaretRight
                            },
                            12.,
                        )
                        .flex_none(),
                    )
                }),
        )
        .on_click(cx.listener(|w, _, _, cx| {
            if let Some(strip) = w.worktree.as_mut() {
                strip.open = !strip.open;
            }
            cx.notify();
        }));
    let items = worktree_menu(&state.worktree.root, cx);
    let more = patchwork_design_theme::button("worktree-menu")
        .ghost()
        .small()
        .icon(IconName::DotsThree)
        .accessibility_label("Worktree actions")
        .tooltip("Worktree actions")
        .flex_none()
        .dropdown_menu_with_anchor(Anchor::TopLeft, move |m, window, cx| {
            choices::fill(m.min_w(px(200.)), &items, window, cx)
        });
    let message = message.map(|(text, failed)| {
        let shown: SharedString = text.into();
        div()
            .id("worktree-message")
            .role(if failed { Role::Alert } else { Role::Status })
            .aria_label(shown.clone())
            .flex()
            .min_w_0()
            .tooltip({
                let shown = shown.clone();
                move |window, cx| Tooltip::new(shown.clone()).build(window, cx)
            })
            .child(status_tag(shown, failed))
            .into_any_element()
    });
    let controls = Toolbar::new("worktree-controls")
        // One line of the composer's controls, so the bar takes no room of its own and gives
        // way to them: a long message is cut short instead of pushing them out.
        .min_h_0()
        .p_0()
        .gap_2()
        .min_w_0()
        .flex_shrink(1.)
        // Its buttons keep their own look and height, which hosting them as sized controls
        // would replace with the bar's.
        .content(toggle)
        .content(more)
        .when(queued.is_some_and(|q| q != MergeStage::Merging), |d| {
            d.content(
                strip_action("worktree-leave-queue", "Leave queue", t)
                    .on_click(cx.listener(|w, _, _, cx| w.queue_worktree(false, cx))),
            )
        })
        .when(idle && conflicted, |d| {
            d.content(
                strip_action("worktree-resolve", "Ask to resolve", t)
                    .on_click(cx.listener(|w, _, _, cx| w.resolve_worktree(cx))),
            )
        })
        .when(idle && off_branch.is_some(), |d| {
            d.content(
                strip_action("worktree-switch-back", "Switch back", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::SwitchBack, cx))),
            )
        })
        .when(idle && landed_on.is_some(), |d| {
            d.content(
                strip_action("worktree-clean-up", "Clean up", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::CleanUp, cx))),
            )
        })
        .when(idle && state.behind > 0 && off_branch.is_none(), |d| {
            d.content(
                strip_action("worktree-update", "Update", t)
                    .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::Update, cx))),
            )
        })
        .contents(message)
        .when(retry, |d| {
            d.content(
                strip_action("worktree-retry", "Retry", t)
                    .on_click(cx.listener(|w, _, window, cx| w.retry_worktree(window, cx))),
            )
        });
    let status = div()
        .id("worktree")
        .role(Role::Region)
        .aria_label("Worktree")
        .flex()
        .min_w_0()
        .items_center()
        .child(controls);
    let root = state.worktree.root.clone();
    let hover = t.bg_hover;
    let file_look = ButtonCustomVariant::new(cx)
        .foreground(t.text)
        .hover(hover)
        .active(hover);
    let list = (!state.changes.is_empty()).then(|| {
        div()
            .id("worktree-files")
            .role(Role::List)
            .aria_label("Changed files")
            .max_h(px(FILES_MAX_HEIGHT))
            .overflow_y_scrollbar()
            .py_1()
            .children(state.changes.iter().map(|change| {
                let path = change.path.clone();
                let root = root.clone();
                let counts = format!("+{} −{}", change.additions, change.deletions);
                let name: SharedString = change.path.clone().into();
                patchwork_design_theme::button(SharedString::from(format!(
                    "worktree-file-{}",
                    change.path
                )))
                .custom(file_look)
                .accessibility_label(format!("{} {counts}", change.path))
                .role(Role::ListItem)
                .w_full()
                .h_auto()
                .px_2p5()
                .py_1()
                .rounded(px(0.))
                .child(
                    div()
                        .size_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(fs_sm()))
                        .child(
                            icon(IconName::GitDiff, 12.)
                                .flex_none()
                                .text_color(t.text_subtle),
                        )
                        .child(div().min_w_0().flex_1().truncate().child(name))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_subtle)
                                .child(counts),
                        ),
                )
                .on_click(cx.listener(move |w, _, window, cx| {
                    w.open_file_at(&path, root.clone(), None, true, window, cx);
                }))
            }))
    });
    let actions = (can_queue && off_branch.is_none()).then(|| {
        div()
            .flex()
            .justify_end()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .when(list.is_some(), |d| d.border_t_1().border_color(t.border))
            .when(idle, |d| {
                d.child(
                    strip_action("worktree-discard", "Discard…", t)
                        .text_color(t.danger)
                        .on_click(cx.listener(|w, _, window, cx| w.discard_worktree(window, cx))),
                )
            })
            .child(
                strip_action("worktree-queue", "Queue merge", t)
                    .tooltip("Merges it in its turn, once the project's checks pass on it")
                    .on_click(cx.listener(|w, _, _, cx| w.queue_worktree(true, cx))),
            )
            .when(idle, |d| {
                d.child(
                    strip_action("worktree-merge", "Merge", t)
                        .on_click(cx.listener(|w, _, _, cx| w.worktree_step(Step::Merge, cx))),
                )
            })
    });
    let panel = (open && can_open && (list.is_some() || actions.is_some())).then(|| {
        div()
            .id("worktree-panel")
            .role(Role::Region)
            .aria_label("Worktree changes")
            .mb_1p5()
            .text_size(px(fs_sm()))
            .child(
                GroupBox::new()
                    .id("worktree-changes")
                    .outline()
                    // The files run edge to edge and sit on the row above the actions, so the
                    // box drops its own padding and the gap between its children.
                    .content_style(
                        StyleRefinement::default()
                            .p_0()
                            .gap_0()
                            .rounded(px(radius_sm()))
                            .border_color(t.border)
                            .bg(t.bg_panel),
                    )
                    .children(list)
                    .children(actions),
            )
    });
    (Some(status), panel)
}

/// The worktree's menu: copy its path, and on this machine open a terminal or the file manager
/// there.
fn worktree_menu<W: ChatWindow>(root: &str, cx: &Context<W>) -> Vec<Choice> {
    let mut items = vec![{
        let root = root.to_owned();
        Choice::new("Copy path", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(root.clone()));
        })
        .icon(IconName::Copy)
    }];
    if !is_remote(root) {
        let this = cx.entity().downgrade();
        let (terminal, folder) = (root.to_owned(), root.to_owned());
        items.push(
            Choice::new("Open terminal here", move |window, cx| {
                let _ = this.update(cx, |w, cx| w.new_terminal_in(terminal.clone(), window, cx));
            })
            .icon(IconName::Terminal),
        );
        items.push(
            Choice::new("Open in file manager", move |_, cx| {
                cx.open_with_system(std::path::Path::new(&folder));
            })
            .icon(IconName::FolderOpen),
        );
    }
    items
}

#[cfg(test)]
mod tests {
    use super::no_worktree;
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{Pixels, TestAppContext, Window, div, prelude::*, px};

    /// The width of the composer's control row the status is drawn in.
    const ROW: f32 = 240.;

    /// The status of a task without its worktree in a row as the composer's, saying `error`.
    struct Status(&'static str);

    impl Render for Status {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(ROW)).flex().child(
                div()
                    .id("status")
                    .test_support()
                    .flex()
                    .min_w_0()
                    .child(no_worktree(self.0)),
            )
        }
    }

    /// How wide the status is drawn when it says `error`.
    fn drawn(cx: &mut TestAppContext, error: &'static str) -> Pixels {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (_, cx) = cx.add_window_view(move |_, _| Status(error));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("status").bounds().size.width
        })
    }

    #[gpui::test]
    fn a_missing_worktree_is_cut_short_to_fit_its_row(cx: &mut TestAppContext) {
        let short = drawn(cx, "no git");
        assert!(short > px(0.) && short <= px(ROW), "{short:?}");
        let long = drawn(
            cx,
            "the folder is not a git repository, and none of the folders above it is one either",
        );
        assert_eq!(long, px(ROW), "a long reason runs past its row");
    }
}
