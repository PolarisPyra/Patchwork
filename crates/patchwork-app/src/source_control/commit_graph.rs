//! The Graph pane: the commit history of the checked-out branch and its upstream, drawn as lanes. A
//! commit not pushed yet is a hollow dot, and the lines down from it are dashed.

use patchwork_client::AppState;
use patchwork_ui::logos::agent_logo;
use std::sync::Arc;

use quilt::ScrollableElement as _;
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use gpui::{
    Anchor, AnyElement, App, Bounds, FontWeight, Hsla, PathBuilder, Pixels, Point, Role,
    SharedString, WeakEntity, Window, canvas, div, list, point, prelude::*, px,
};
use patchwork_client::local::core::source_control::GitCommit;

use super::commit_details::commit_items;
use super::git_status::ChangesView;
use crate::source_control::host::SourceControlEvent;
use quilt::{Empty, EmptyHeader, EmptyTitle};
use quilt::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use patchwork_ui::icons::{IconName, Spinner};
use patchwork_ui::{fs_md, fs_sm, radius_sm, Theme, theme};

/// Row height, lane width, and the radius of the bends where a lane shifts over.
const ROW: f32 = 22.;
const LANE: f32 = 11.;
const BEND: f32 = 5.;

fn x(lane: usize) -> f32 {
    LANE * (lane as f32 + 1.)
}

/// Theme-independent lane color slot, resolved against the current theme at paint time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LaneColor {
    Head,
    Slot(u8),
}

impl LaneColor {
    fn resolve(self, head: Hsla, palette: &[Hsla; 4]) -> Hsla {
        match self {
            Self::Head => head,
            Self::Slot(i) => palette[usize::from(i)],
        }
    }
}

/// A lane waiting for the commit `id` further down, drawn in `color`; `pending` while it leads
/// down from a commit not pushed yet.
#[derive(Clone)]
struct Lane {
    id: String,
    color: LaneColor,
    pending: bool,
}

/// Precomputed theme-independent lane strokes and dot geometry for a single commit row.
pub(super) struct GraphRow {
    lanes: Arc<[Stroke]>,
    width: f32,
    dot: f32,
    color: LaneColor,
    head: bool,
    pushed: bool,
}

fn is_head(commit: &GitCommit) -> bool {
    commit.refs.iter().any(|r| r.kind == "head")
}

/// The checked-out branch's lane is the accent; every other lane takes a muted shade of it, in
/// the order lanes open.
fn lane_colors(t: &Theme) -> [Hsla; 4] {
    [
        patchwork_ui::mix_oklab(t.accent, t.text_subtle, 0.45),
        t.text_muted,
        patchwork_ui::mix_oklab(t.accent, t.text_subtle, 0.2),
        t.text_subtle,
    ]
}

/// Which lanes run through each commit's row, read top to bottom from commits in graph order,
/// precomputing the row strokes once per commit list load.
fn layout_rows(commits: &[GitCommit]) -> Vec<GraphRow> {
    let mut rows = Vec::with_capacity(commits.len());
    let mut input: Vec<Lane> = Vec::new();
    let mut color_index: u8 = 3;
    let mut next_color = || {
        color_index = (color_index + 1) % 4;
        LaneColor::Slot(color_index)
    };
    for commit in commits {
        let mut output = Vec::with_capacity(input.len() + commit.parents.len());
        let pending = !commit.pushed;
        let head = is_head(commit);
        let mut first_parent_added = false;
        for lane in &input {
            if lane.id != commit.hash {
                output.push(lane.clone());
            } else if !first_parent_added && let Some(parent) = commit.parents.first() {
                // The first lane reaching this commit carries on to its first parent.
                let color = if head { LaneColor::Head } else { lane.color };
                output.push(Lane {
                    id: parent.clone(),
                    color,
                    pending,
                });
                first_parent_added = true;
            }
        }
        // A branch tip no lane reached yet, and each further parent of a merge, opens a lane.
        for (i, parent) in commit
            .parents
            .iter()
            .enumerate()
            .skip(usize::from(first_parent_added))
        {
            let color = if i == 0 && head {
                LaneColor::Head
            } else {
                next_color()
            };
            output.push(Lane {
                id: parent.clone(),
                color,
                pending,
            });
        }
        let lane = input
            .iter()
            .position(|l| l.id == commit.hash)
            .unwrap_or(input.len());
        let color = output.get(lane).or(input.get(lane)).map_or(
            if head {
                LaneColor::Head
            } else {
                LaneColor::Slot(0)
            },
            |l| l.color,
        );
        let lanes: Arc<[Stroke]> = strokes(commit, &input, &output, lane, color).into();
        let width = LANE * (input.len().max(output.len()).max(1) as f32 + 1.);
        rows.push(GraphRow {
            lanes,
            width,
            dot: x(lane),
            color,
            head,
            pushed: commit.pushed,
        });
        input = output;
    }
    rows
}

/// One stroke of the row's drawing, in the row's own coordinates.
enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    /// An arc of radius `r` to the point, clockwise when `sweep`.
    Arc(f32, bool, f32, f32),
}

struct Stroke {
    segs: Vec<Seg>,
    color: LaneColor,
    dashed: bool,
}

/// The row's lanes, as `row_graph` draws them.
fn strokes(
    commit: &GitCommit,
    input: &[Lane],
    output: &[Lane],
    circle: usize,
    row_color: LaneColor,
) -> Vec<Stroke> {
    use Seg::{Move, Arc, Line};
    let mid = ROW / 2.;
    let mut out_strokes = Vec::new();
    let mut out = 0;
    for (i, lane) in input.iter().enumerate() {
        if lane.id == commit.hash {
            // Another lane waiting for this commit joins its dot here.
            if i == circle {
                out += 1;
            } else {
                out_strokes.push(Stroke {
                    segs: vec![
                        Move(x(i), 0.),
                        Arc(LANE, true, x(i) - LANE, mid),
                        Line(x(circle), mid),
                    ],
                    color: lane.color,
                    dashed: lane.pending,
                });
            }
        } else if out < output.len() && lane.id == output[out].id {
            let segs = if i == out {
                vec![Move(x(i), 0.), Line(x(i), ROW)]
            } else {
                vec![
                    Move(x(i), 0.),
                    Line(x(i), 6.),
                    Arc(BEND, true, x(i) - BEND, mid),
                    Line(x(out) + BEND, mid),
                    Arc(BEND, false, x(out), mid + BEND),
                    Line(x(out), ROW),
                ]
            };
            out_strokes.push(Stroke {
                segs,
                color: lane.color,
                dashed: lane.pending,
            });
            out += 1;
        }
    }
    // A merge's further parents branch off to their own lanes.
    for parent in commit.parents.iter().skip(1) {
        let Some(p) = output.iter().rposition(|l| &l.id == parent) else {
            continue;
        };
        out_strokes.push(Stroke {
            segs: vec![
                Move(x(p) - LANE, mid),
                Arc(LANE, true, x(p), ROW),
                Move(x(p) - LANE, mid),
                Line(x(circle), mid),
            ],
            color: output[p].color,
            dashed: output[p].pending,
        });
    }
    if let Some(lane) = input.get(circle) {
        out_strokes.push(Stroke {
            segs: vec![Move(x(circle), 0.), Line(x(circle), mid)],
            color: lane.color,
            dashed: lane.pending,
        });
    }
    if !commit.parents.is_empty() {
        out_strokes.push(Stroke {
            segs: vec![Move(x(circle), mid), Line(x(circle), ROW)],
            color: row_color,
            dashed: !commit.pushed,
        });
    }
    out_strokes
}

fn circle_path(c: Point<Pixels>, r: f32, stroke: Option<f32>) -> Option<gpui::Path> {
    let r = px(r);
    let mut path = match stroke {
        Some(width) => PathBuilder::stroke(px(width)),
        None => PathBuilder::fill(),
    };
    path.move_to(point(c.x + r, c.y));
    path.arc_to(point(r, r), px(0.), false, true, point(c.x - r, c.y));
    path.arc_to(point(r, r), px(0.), false, true, point(c.x + r, c.y));
    path.build().ok()
}

/// The row's lanes and its commit's dot.
fn row_graph(
    row: &GraphRow,
    head_color: Hsla,
    palette: [Hsla; 4],
    panel: Hsla,
) -> impl IntoElement {
    let lanes = Arc::clone(&row.lanes);
    let width = row.width;
    let radius = if row.head { 4.5 } else { 3.5 };
    let (dot, color, pushed) = (row.dot, row.color.resolve(head_color, &palette), row.pushed);
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            for stroke in lanes.iter() {
                let mut path = PathBuilder::stroke(px(1.5));
                if stroke.dashed {
                    path = path.dash_array(&[px(2.), px(2.5)]);
                }
                for seg in &stroke.segs {
                    match *seg {
                        Seg::Move(x, y) => path.move_to(at(x, y)),
                        Seg::Line(x, y) => path.line_to(at(x, y)),
                        Seg::Arc(r, sweep, x, y) => {
                            path.arc_to(point(px(r), px(r)), px(0.), false, sweep, at(x, y));
                        }
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, stroke.color.resolve(head_color, &palette));
                }
            }
            let center = at(dot, ROW / 2.);
            if pushed {
                if let Some(path) = circle_path(center, radius, None) {
                    window.paint_path(path, color);
                }
            } else {
                if let Some(path) = circle_path(center, radius, None) {
                    window.paint_path(path, panel);
                }
                if let Some(path) = circle_path(center, radius, Some(1.5)) {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .w(px(width))
    .h(px(ROW))
    .flex_none()
}

/// A reply's request, cut to fit a menu item.
fn shorten(text: &str) -> String {
    if text.chars().count() > 48 {
        format!("{}…", text.chars().take(47).collect::<String>())
    } else {
        text.to_string()
    }
}

/// The undo menu's rows: one per reply the commit took in.
fn undo_items(
    entity: &WeakEntity<ChangesView>,
    commit: &GitCommit,
    chat: &str,
) -> Vec<PopupMenuItem> {
    commit
        .replies
        .iter()
        .map(|reply| {
            let label = if reply.prompt.is_empty() {
                "Undo reply".to_string()
            } else {
                format!("Undo “{}”", shorten(&reply.prompt))
            };
            let (entity, chat) = (entity.clone(), chat.to_string());
            let (message, prompt) = (reply.message_id.clone(), reply.prompt.clone());
            PopupMenuItem::new(label)
                .on_click(move |_, window, cx| {
                    let (chat, message, prompt) = (chat.clone(), message.clone(), prompt.clone());
                    let _ = entity.update(cx, |v, cx| {
                        v.undo_reply(chat, message, prompt, window, cx);
                    });
                })
                .icon(IconName::ArrowUUpLeft)
                .danger()
        })
        .collect()
}

/// Keeps a row's menu button shown while the menu `key` opened from it is open.
fn open_change(
    view: &WeakEntity<ChangesView>,
    key: String,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let view = view.clone();
    move |open, _, cx| {
        let _ = view.update(cx, |v, cx| v.set_menu_open(&key, *open, cx));
    }
}

impl ChangesView {
    /// Ensures cached theme-independent graph rows match the current commit list and search state.
    pub(super) fn ensure_graph_rows(&mut self, searching: bool) {
        let key = (self.commits_rev, searching);
        if self.graph_cache_key == Some(key) {
            return;
        }
        self.graph_rows = if searching || self.commits.is_empty() {
            Vec::new()
        } else {
            layout_rows(&self.commits)
        };
        self.graph_cache_key = Some(key);
    }

    /// Renders a single virtualized item of the commit history list (`0..commits.len()` for
    /// commit rows with optional expanded detail, and `commits.len()` for the Load more button).
    pub(super) fn graph_entry(
        &mut self,
        ix: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *theme(cx);
        if ix == self.commits.len() {
            if !self.more {
                return div().w_full().into_any_element();
            }
            return div()
                .w_full()
                .h(px(ROW))
                .flex()
                .items_center()
                .px_2()
                .child(
                    patchwork_ui::button("load-more")
                        .ghost()
                        .accessibility_label("Load more")
                        .h_auto()
                        .p_0()
                        .text_color(t.accent_text)
                        .child(div().text_size(px(fs_md())).child("Load more"))
                        .on_click(cx.listener(|v, _, _, cx| v.load_more(cx))),
                )
                .into_any_element();
        }
        let Some(commit) = self.commits.get(ix) else {
            return div().w_full().into_any_element();
        };
        let palette = lane_colors(&t);
        let head = commit.refs.iter().find(|r| r.kind == "head");
        // The branch is named once, at its commit; a remote only where it is somewhere else.
        let remotes: Vec<&str> = if head.is_some() {
            Vec::new()
        } else {
            commit
                .refs
                .iter()
                .filter(|r| r.kind == "remote" && !r.name.ends_with("/HEAD"))
                .map(|r| r.name.as_str())
                .collect()
        };
        let chat = commit.chat_id.as_deref().and_then(|id| {
            AppState::get(cx)
                .chats
                .iter()
                .find(|th| th.parent.is_none() && th.id == id)
                .cloned()
        });
        let is_live = chat.as_ref().is_some_and(|th| th.archived_at.is_none());
        // Only a live chat's replies can be undone; an archived one is restored first.
        let undoable = is_live && !commit.replies.is_empty();
        let menu_open = self.menu_for(&commit.hash);
        let more_key = format!("more:{}", commit.hash);
        let more_open = self.menu_for(&more_key);
        let hovered = self.hovered_commit.as_deref() == Some(commit.hash.as_str());
        let show_actions = hovered || menu_open || more_open;
        let group = SharedString::from(format!("commit:{}", commit.hash));
        let mark = chat.as_ref().map(|th| {
            let logo = agent_logo(th.agent, th.model.as_deref(), 12.);
            if is_live {
                let label = format!("Committed from {}", th.title);
                let id = th.id.clone();
                let view = cx.weak_entity();
                patchwork_ui::button(SharedString::from(format!("from:{}", commit.hash)))
                    .ghost()
                    .accessibility_label(label)
                    .size_4()
                    .p_0()
                    .flex_none()
                    .justify_center()
                    .rounded(px(radius_sm()))
                    .child(logo)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let id = id.clone();
                        let _ = view.update(cx, |_, cx| cx.emit(SourceControlEvent::OpenChat(id)));
                    })
                    .into_any_element()
            } else {
                let label = format!("Committed from {} (archived)", th.title);
                div()
                    .id(SharedString::from(format!("from:{}", commit.hash)))
                    .role(Role::Image)
                    .aria_label(label)
                    .flex()
                    .flex_none()
                    .child(logo)
                    .into_any_element()
            }
        });
        let chat_id = chat.as_ref().map(|th| th.id.clone());
        let weak = cx.entity().downgrade();
        let undo = (show_actions && undoable).then(|| {
            let (hash, chat) = (commit.hash.clone(), chat_id.clone().unwrap_or_default());
            let replies = commit.clone();
            patchwork_ui::button(SharedString::from(format!("undo:{hash}")))
                .text()
                .accessibility_label("Undo a reply")
                .size_4()
                .p_0()
                .flex_none()
                .justify_center()
                .rounded(px(radius_sm()))
                .text_color(if menu_open { t.text } else { t.text_muted })
                .aria_expanded(menu_open)
                .child(patchwork_ui::icons::icon(IconName::ArrowUUpLeft, 12.))
                .dropdown_menu_with_anchor(Anchor::TopLeft, {
                    let weak = weak.clone();
                    move |m, _, _| {
                        undo_items(&weak, &replies, &chat)
                            .into_iter()
                            .fold(m, PopupMenu::item)
                    }
                })
                .on_open_change(open_change(&weak, hash))
        });
        let detail_open = self.detail_open(&commit.hash);
        // A commit's menu, with the replies it can undo under a line.
        let menu = {
            let (commit, chat) = (commit.clone(), chat_id.clone().unwrap_or_default());
            let weak = weak.clone();
            move |m: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                let mut items = commit_items(&weak, &commit);
                if undoable {
                    let undo = undo_items(&weak, &commit, &chat);
                    if !undo.is_empty() {
                        items.push(PopupMenuItem::separator());
                    }
                    items.extend(undo);
                }
                items.into_iter().fold(m, PopupMenu::item)
            }
        };
        let more = show_actions.then(|| {
            patchwork_ui::button(SharedString::from(format!("more:{}", commit.hash)))
                .text()
                .accessibility_label("Commit actions")
                .size_4()
                .p_0()
                .flex_none()
                .justify_center()
                .rounded(px(radius_sm()))
                .text_color(if more_open { t.text } else { t.text_muted })
                .aria_expanded(more_open)
                .child(patchwork_ui::icons::icon(IconName::DotsThree, 12.))
                .dropdown_menu_with_anchor(Anchor::TopLeft, menu.clone())
                .on_open_change(open_change(&weak, more_key))
        });
        let detail_hash = commit.hash.clone();
        let refs = (!show_actions && (head.is_some() || !remotes.is_empty())).then(|| {
            let ref_names: SharedString = match head {
                Some(h) => h.name.clone().into(),
                None => remotes.join(", ").into(),
            };
            // Kept readable at rest and replaced by row actions on hover.
            div()
                .id(SharedString::from(format!("refs-{}", commit.hash)))
                .max_w(px(96.))
                .flex_none()
                .truncate()
                .text_size(px(fs_sm()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if head.is_some() {
                    t.accent_text
                } else {
                    self.graph_rows
                        .get(ix)
                        .map_or(t.text_muted, |row| row.color.resolve(t.accent, &palette))
                })
                .child(ref_names)
        });
        let hover = t.bg_hover;
        let hover_hash = commit.hash.clone();
        let dot_bg = if show_actions { hover } else { t.bg_panel };
        let row_line = div()
            .id(group.clone())
            .group(group)
            .role(Role::ListItem)
            .aria_label(commit.subject.clone())
            .h(px(ROW))
            .min_w_0()
            .overflow_hidden()
            .mx_1()
            .rounded(px(radius_sm()))
            .flex()
            .items_center()
            .gap_1p5()
            .pr_1p5()
            .when(self.graph_rows.get(ix).is_none(), gpui::Styled::pl_1p5)
            .when(menu_open || more_open, |d| d.bg(hover))
            .hover(move |s| s.bg(hover))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let now = over.then(|| hover_hash.clone());
                if *over || this.hovered_commit.as_ref() == Some(&hover_hash) {
                    this.hovered_commit = now;
                    cx.notify();
                }
            }))
            .when_some(self.graph_rows.get(ix), |d, row| {
                d.child(row_graph(row, t.accent, palette, dot_bg))
            })
            .children(mark)
            .child(
                patchwork_ui::button(SharedString::from(format!("subject:{}", commit.hash)))
                    .ghost()
                    .accessibility_label(commit.subject.clone())
                    .h_auto()
                    .p_0()
                    .min_w_0()
                    .flex_shrink(1.)
                    .text_color(t.text)
                    .when(head.is_some(), |d| d.font_weight(FontWeight::SEMIBOLD))
                    .aria_expanded(detail_open)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .child(commit.subject.clone()),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| v.toggle_detail(&detail_hash, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(commit.author.clone()),
            )
            .children(undo)
            .children(more)
            .children(refs)
            .context_menu(menu);
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(row_line)
            .children(self.detail_view(commit, &t, cx))
            .into_any_element()
    }
}

pub fn section(view: &mut ChangesView, t: &Theme, cx: &mut Context<ChangesView>) -> AnyElement {
    if let Some(e) = &view.log_error {
        return div()
            .id("graph-error")
            .role(Role::Alert)
            .flex_1()
            .min_h_0()
            .px_2()
            .pb_1()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .text_size(px(fs_md()))
            .child(div().text_color(t.text).child("Couldn't read the history."))
            .child(super::git_warning("git-history-error", e.clone(), t))
            .child(
                patchwork_ui::button("graph-retry")
                    .small()
                    .label("Retry")
                    .on_click(cx.listener(|this, _, _, cx| this.load_log(cx))),
            )
            .overflow_y_scrollbar()
            .into_any_element();
    }
    let searching = !view.log_search.read(cx).value().trim().is_empty();
    if !view.log_loaded && view.commits.is_empty() {
        return div()
            .id("graph-loading")
            .role(Role::Status)
            .aria_label("Loading the history")
            .flex_1()
            .min_h_0()
            .h(px(ROW))
            .px_2()
            .flex()
            .items_start()
            .gap_1p5()
            .text_size(px(fs_md()))
            .text_color(t.text_muted)
            .child(
                div()
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(Spinner::new().with_size(px(12.)).color(t.text_muted))
                    .child("Loading history…"),
            )
            .into_any_element();
    }
    if view.commits.is_empty() {
        return div()
            .flex_1()
            .min_h_0()
            .child(
                Empty::new().p_4().header(
                    EmptyHeader::new().title(
                        EmptyTitle::new()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.text_muted)
                            .child(if searching {
                                "No matching commits"
                            } else {
                                "No commits"
                            }),
                    ),
                ),
            )
            .into_any_element();
    }
    view.ensure_graph_rows(searching);
    let error = view.undo_error.clone().map(|e| {
        div()
            .flex_none()
            .child(super::git_warning("undo-error", e, t))
    });
    let row: patchwork_ui::RenderRow = std::rc::Rc::new(
        cx.processor(|this, ix: usize, window, cx| this.graph_entry(ix, window, cx)),
    );
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .children(error)
        .child(
            div()
                .id("commit-history")
                .role(Role::List)
                .aria_label("Commit history")
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div().size_full().min_w_0().pr_2().pb_1().child(
                        list(view.graph_list.state().clone(), {
                            let row = std::rc::Rc::clone(&row);
                            move |ix, window, cx| row(ix, window, cx)
                        })
                        .size_full(),
                    ),
                )
                .child(view.graph_list.measurer(row))
                .vertical_scrollbar(&view.graph_list),
        )
        .into_any_element()
}
