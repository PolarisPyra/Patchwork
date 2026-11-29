//! The open file's past: who last changed each line, beside the code, and the list of commits
//! that changed the file, each opening what it changed.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonCustomVariant;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::list::ListItem;
use gpui::component::skeleton::Skeleton;
use gpui::component::tooltip::Tooltip;
use std::rc::Rc;

use gpui::{AnyElement, FontWeight, Role, SharedString, Stateful, div, prelude::*, px};
use patchwork_client::local::core::source_control::{self as ws, BlameRange, FileRevision};

use super::body::{centered, empty_state};
use super::open_file::{Canvas, CanvasTab};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, font_ui, fs_md, fs_sm, radius};
use patchwork_design_text::format_date;
use patchwork_design_icons::icon;

/// How many of a file's commits are read at once.
const PAGE: usize = 100;

/// The width of the column that names each line's commit.
const BLAME_WIDTH: f32 = 230.;

/// How many placeholder rows stand in for the commits while they are read.
const LOADING_ROWS: usize = 6;

/// How many characters of a hash are shown.
const SHORT_HASH: usize = 7;

/// A hash as it is shown.
fn short(hash: &str) -> &str {
    hash.get(..SHORT_HASH).unwrap_or(hash)
}

impl Canvas {
    /// Shows or hides who last changed each line, reading it the first time.
    pub(super) fn toggle_blame(&mut self, cx: &mut Context<Self>) {
        self.blame_on = !self.blame_on;
        if self.blame_on && self.blame.is_none() {
            self.load_blame(cx);
        }
        cx.notify();
    }

    /// Reads who last changed each line of the file, off the main thread.
    pub(super) fn load_blame(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let (root, seq) = (self.root.clone(), self.load_seq);
        let task =
            cx.background_spawn(
                async move { ws::git_blame(&root, &path).map_err(|e| e.to_string()) },
            );
        cx.spawn(async move |this, cx| {
            let blame = task.await;
            this.update(cx, |this, cx| {
                if this.load_seq == seq {
                    this.blame = Some(blame.map(Rc::new));
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// Reads the commits that changed the file, off the main thread: the first of them, or with
    /// `more` the ones after those already listed.
    pub(super) fn load_history(&mut self, more: bool, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let skip = match (&self.history, more) {
            (Some(Ok(listed)), true) => listed.len(),
            _ => 0,
        };
        let (root, seq) = (self.root.clone(), self.load_seq);
        patchwork_design_tasks::off_thread(
            cx,
            move || ws::file_log(&root, &path, skip, PAGE).map_err(|e| e.to_string()),
            move |this, read, cx| {
                if this.load_seq != seq {
                    return;
                }
                this.history_more = read.as_ref().is_ok_and(|page| page.len() == PAGE);
                this.history = Some(match (this.history.take(), read) {
                    (Some(Ok(mut listed)), Ok(page)) if skip > 0 => {
                        listed.extend(page);
                        Ok(listed)
                    }
                    (_, read) => read,
                });
                cx.notify();
            },
        );
    }

    /// Shows what `revision` changed in the file, in place of its uncommitted changes.
    pub(super) fn show_revision(&mut self, revision: FileRevision, cx: &mut Context<Self>) {
        self.revision = Some(revision);
        self.tab = CanvasTab::Diff;
        self.diff = None;
        self.load(cx);
        cx.notify();
    }

    /// Goes back to the file's uncommitted changes.
    pub(super) fn clear_revision(&mut self, cx: &mut Context<Self>) {
        self.revision = None;
        self.diff = None;
        self.load(cx);
        cx.notify();
    }

    /// The run of lines line `i` is in, once the blame is read.
    fn blame_at(&self, i: usize) -> Option<&BlameRange> {
        let ranges = self.blame.as_ref()?.as_ref().ok()?;
        let at = ranges.partition_point(|r| r.start <= i).checked_sub(1)?;
        ranges.get(at).filter(|r| i < r.start + r.lines)
    }

    /// The cell left of line `i` that names the commit that last changed it, on the first line of
    /// each run. Pressing it shows what that commit changed in the file.
    pub(super) fn blame_cell(
        &self,
        i: usize,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<gpui::Div>> {
        if !self.blame_on {
            return None;
        }
        let cell = div()
            .id(("blame", i))
            .flex_none()
            .w(px(BLAME_WIDTH))
            .pl_3()
            .pr_2()
            .truncate()
            .font_family(font_ui())
            .text_size(px(fs_sm()))
            .text_color(t.text_subtle);
        let Some(range) = self.blame_at(i).filter(|r| r.start == i) else {
            return Some(cell);
        };
        if range.hash.is_empty() {
            return Some(cell.child("Not committed yet"));
        }
        let date = format_date(range.time);
        let day = date.rsplit_once(", ").map_or(date.as_str(), |(day, _)| day);
        let revision = FileRevision {
            hash: range.hash.clone(),
            author: range.author.clone(),
            time: range.time,
            subject: range.subject.clone(),
            path: self.path.clone().unwrap_or_default(),
        };
        let (fg, last) = (t.text, range.start + range.lines);
        // The cell is cut to its column; the commit reads in full on hover.
        let tip: SharedString = format!("{} · {}, {date}", range.subject, range.author).into();
        Some(
            cell.role(Role::Button)
                .aria_label(format!(
                    "Lines {} to {last}: {} by {}, {date}. Show the commit's changes",
                    i + 1,
                    range.subject,
                    range.author
                ))
                .tab_index(0)
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .hover(move |s| s.text_color(fg))
                .focus(move |s| s.text_color(fg))
                .child(format!("{} · {day}", range.author))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show_revision(revision.clone(), cx);
                })),
        )
    }

    /// The commit whose changes the diff shows, with the way back to the uncommitted ones.
    pub(super) fn revision_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let revision = self.revision.as_ref()?;
        Some(
            div()
                .id("canvas-revision")
                .role(Role::Status)
                .aria_label(format!(
                    "Showing commit {}: {}",
                    short(&revision.hash),
                    revision.subject
                ))
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .py_1p5()
                .px_5()
                .border_b_1()
                .border_color(t.border)
                .bg(t.bg_panel)
                .text_size(px(fs_sm()))
                .child(icon(IconName::GitCommit, 14.).text_color(t.text_muted))
                .child(
                    div()
                        .flex_none()
                        .text_color(t.text_muted)
                        .child(short(&revision.hash).to_string()),
                )
                .child({
                    let subject: SharedString = revision.subject.clone().into();
                    div()
                        .id("canvas-revision-subject")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .tooltip({
                            let subject = subject.clone();
                            move |window, cx| Tooltip::new(subject.clone()).build(window, cx)
                        })
                        .child(subject)
                })
                .child(
                    patchwork_design_theme::button("close-revision")
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .accessibility_label("Show uncommitted changes")
                        .tooltip("Show uncommitted changes")
                        .on_click(cx.listener(|this, _, _, cx| this.clear_revision(cx))),
                )
                .into_any_element(),
        )
    }

    /// The commits that changed the file, newest first.
    pub(super) fn history_view(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let revisions = match &self.history {
            None => {
                return div()
                    .id("canvas-history-loading")
                    .role(Role::Status)
                    .aria_label("Loading the file's history")
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .p_3()
                    .children((0..LOADING_ROWS).map(|_| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .py_1p5()
                            .px_2p5()
                            .child(Skeleton::new().w_3_4().h_3p5())
                            .child(Skeleton::new().secondary().w_1_2().h_3())
                    }))
                    .into_any_element();
            }
            Some(Err(e)) => {
                return centered(div())
                    .id("canvas-history-error")
                    .role(Role::Alert)
                    .flex_col()
                    .gap_3()
                    .max_w(px(420.))
                    .text_center()
                    .child("Couldn't read this file's history.")
                    .child(div().text_color(t.text_muted).child(e.clone()))
                    .child(
                        patchwork_design_theme::button("canvas-history-retry")
                            .label("Retry")
                            .small()
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.load_history(false, cx))),
                    )
                    .into_any_element();
            }
            Some(Ok(revisions)) if revisions.is_empty() => {
                return centered(div())
                    .child(empty_state("No commit has changed this file", t))
                    .into_any_element();
            }
            Some(Ok(revisions)) => revisions,
        };
        let shown = self.revision.as_ref().map(|r| r.hash.as_str());
        let hover = t.bg_hover;
        let rows = revisions.iter().map(|revision| {
            let on = shown == Some(revision.hash.as_str());
            let date = format_date(revision.time);
            let open = revision.clone();
            ListItem::new(SharedString::from(format!("revision-{}", revision.hash)))
                .role(Role::ListItem)
                .accessibility_label(format!(
                    "{}, {} by {}, {date}",
                    revision.subject,
                    short(&revision.hash),
                    revision.author
                ))
                .aria_selected(on)
                .selected(on)
                .tab_index(0)
                .py_1p5()
                .px_2p5()
                .rounded(px(radius()))
                .text_size(px(fs_md()))
                .text_color(t.text)
                .focus(move |s| s.bg(hover))
                .child({
                    let subject: SharedString = revision.subject.clone().into();
                    div()
                        .id(SharedString::from(format!(
                            "revision-subject-{}",
                            revision.hash
                        )))
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        // The subject is cut to the pane; it reads in full on hover.
                        .tooltip({
                            let subject = subject.clone();
                            move |window, cx| Tooltip::new(subject.clone()).build(window, cx)
                        })
                        .child(subject)
                })
                .child({
                    let byline: SharedString =
                        format!("{} · {} · {date}", short(&revision.hash), revision.author).into();
                    div()
                        .id(SharedString::from(format!(
                            "revision-byline-{}",
                            revision.hash
                        )))
                        .mt_0p5()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .tooltip({
                            let byline = byline.clone();
                            move |window, cx| Tooltip::new(byline.clone()).build(window, cx)
                        })
                        .child(byline)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show_revision(open.clone(), cx);
                }))
        });
        div()
            .id("canvas-history")
            .role(Role::List)
            .aria_label("Commits that changed this file")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_3()
            .children(rows)
            .when(self.history_more, |d| {
                d.child(
                    patchwork_design_theme::button("more-history")
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(t.text_muted)
                                .hover(hover)
                                .active(hover),
                        )
                        .accessibility_label("Show older commits")
                        .h_auto()
                        .mt_1p5()
                        .py_1p5()
                        .px_2p5()
                        .rounded(px(radius()))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(fs_md()))
                                .child("Show older commits"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.load_history(true, cx))),
                )
            })
            .into_any_element()
    }
}
