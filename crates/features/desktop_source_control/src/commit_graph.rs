//! The Graph pane: the commit history of the checked-out branch and its upstream, drawn as lanes. A
//! commit not pushed yet is a hollow dot, and the lines down from it are dashed.

// Rust guideline compliant 2026-11-28

use patchwork_views_logos::agent_logo;
use std::sync::Arc;
use std::collections::HashMap;

use gpui::component::Colorize as _;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::{
    Anchor, AnyElement, App, Bounds, Div, FontWeight, Hsla, PathBuilder, Pixels, Point, Role,
    SharedString, WeakEntity, Window, canvas, div, point, prelude::*, px,
};
use patchwork_model::chats::Chat;
use patchwork_client::local::core::source_control::GitCommit;

use super::commit_details::commit_items;
use super::git_status::ChangesView;
use crate::host::SourceControlEvent;
use super::header_menu::Danger as _;
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui::component::tooltip::Tooltip;
use patchwork_design_icons::{IconName, Spinner};
use patchwork_design_theme::{fs_md, fs_sm, radius_sm, Theme};

/// Row height, lane width, and the radius of the bends where a lane shifts over.
const ROW: f32 = 22.;
const LANE: f32 = 11.;
const BEND: f32 = 5.;

fn x(lane: usize) -> f32 {
    LANE * (lane as f32 + 1.)
}

/// A lane waiting for the commit `id` further down, drawn in `color`; `pending` while it leads
/// down from a commit not pushed yet.
#[derive(Clone)]
struct Lane {
    id: String,
    color: Hsla,
    pending: bool,
}

struct GraphRow<'a> {
    commit: &'a GitCommit,
    input: Vec<Lane>,
    output: Vec<Lane>,
    lane: usize,
    color: Hsla,
}

fn is_head(commit: &GitCommit) -> bool {
    commit.refs.iter().any(|r| r.kind == "head")
}

/// The checked-out branch's lane is the accent; every other lane takes a muted shade of it, in
/// the order lanes open.
fn lane_colors(t: &Theme) -> [Hsla; 4] {
    [
        t.accent.mix_oklab(t.text_subtle, 0.45),
        t.text_muted,
        t.accent.mix_oklab(t.text_subtle, 0.2),
        t.text_subtle,
    ]
}

/// Which lanes run through each commit's row, read top to bottom from commits in graph order.
fn layout<'a>(commits: &'a [GitCommit], t: &Theme) -> Vec<GraphRow<'a>> {
    let colors = lane_colors(t);
    let head = t.accent;
    let mut rows: Vec<GraphRow> = Vec::new();
    let mut color_index = colors.len() - 1;
    let mut next_color = || {
        color_index = (color_index + 1) % colors.len();
        colors[color_index]
    };
    for commit in commits {
        let input = rows.last().map(|r| r.output.clone()).unwrap_or_default();
        let mut output = Vec::new();
        let pending = !commit.pushed;
        let mut first_parent_added = false;
        if !commit.parents.is_empty() {
            for lane in &input {
                if lane.id != commit.hash {
                    output.push(lane.clone());
                } else if !first_parent_added {
                    // The first lane reaching this commit carries on to its first parent.
                    let color = if is_head(commit) { head } else { lane.color };
                    output.push(Lane {
                        id: commit.parents[0].clone(),
                        color,
                        pending,
                    });
                    first_parent_added = true;
                }
            }
        }
        // A branch tip no lane reached yet, and each further parent of a merge, opens a lane.
        for (i, parent) in commit
            .parents
            .iter()
            .enumerate()
            .skip(usize::from(first_parent_added))
        {
            let color = if i == 0 && is_head(commit) {
                head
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
        let color = output
            .get(lane)
            .or(input.get(lane))
            .map_or(if is_head(commit) { head } else { colors[0] }, |l| l.color);
        rows.push(GraphRow {
            commit,
            input,
            output,
            lane,
            color,
        });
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
    color: Hsla,
    dashed: bool,
}

/// The row's lanes, as `RowGraph` draws them.
fn strokes(row: &GraphRow) -> Vec<Stroke> {
    use Seg::{Move, Arc, Line};
    let (commit, circle) = (row.commit, row.lane);
    let mid = ROW / 2.;
    let mut out_strokes = Vec::new();
    let mut out = 0;
    for (i, lane) in row.input.iter().enumerate() {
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
        } else if out < row.output.len() && lane.id == row.output[out].id {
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
        let Some(p) = row.output.iter().rposition(|l| &l.id == parent) else {
            continue;
        };
        out_strokes.push(Stroke {
            segs: vec![
                Move(x(p) - LANE, mid),
                Arc(LANE, true, x(p), ROW),
                Move(x(p) - LANE, mid),
                Line(x(circle), mid),
            ],
            color: row.output[p].color,
            dashed: row.output[p].pending,
        });
    }
    if let Some(lane) = row.input.get(circle) {
        out_strokes.push(Stroke {
            segs: vec![Move(x(circle), 0.), Line(x(circle), mid)],
            color: lane.color,
            dashed: lane.pending,
        });
    }
    if !commit.parents.is_empty() {
        out_strokes.push(Stroke {
            segs: vec![Move(x(circle), mid), Line(x(circle), ROW)],
            color: row.color,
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
fn row_graph(row: &GraphRow, panel: Hsla) -> impl IntoElement {
    let lanes = strokes(row);
    let width = LANE * (row.input.len().max(row.output.len()).max(1) as f32 + 1.);
    let head = row.commit.refs.iter().any(|r| r.kind == "head");
    let radius = if head { 4.5 } else { 3.5 };
    let (dot, color, pushed) = (x(row.lane), row.color, row.commit.pushed);
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            for stroke in &lanes {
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
                    window.paint_path(path, stroke.color);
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

/// What the Graph pane shows for the history read so far.
#[derive(Debug, PartialEq, Eq)]
enum LogShown {
    Error,
    /// Nothing read yet for this folder.
    Loading,
    Empty,
    /// The commits, kept while they are read again.
    Rows,
}

fn log_shown(error: bool, loaded: bool, empty: bool) -> LogShown {
    match (error, loaded, empty) {
        (true, _, _) => LogShown::Error,
        (false, _, false) => LogShown::Rows,
        (false, false, true) => LogShown::Loading,
        (false, true, true) => LogShown::Empty,
    }
}

pub fn section(
    view: &ChangesView,
    live: &[Arc<Chat>],
    archived: &[Arc<Chat>],
    t: &Theme,
    cx: &mut Context<ChangesView>,
) -> AnyElement {
    if let Some(e) = &view.log_error {
        // What failed in words first, git's own reason under it, and a way to try again.
        return div()
            .id("graph-error")
            .role(Role::Alert)
            .px_2()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .text_size(px(fs_md()))
            .child(div().text_color(t.text).child("Couldn't read the history."))
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(e.clone()),
            )
            .child(
                patchwork_design_theme::button("graph-retry")
                    .small()
                    .label("Retry")
                    .on_click(cx.listener(|this, _, _, cx| this.load_log(cx))),
            )
            .into_any_element();
    }
    let rows = layout(&view.commits, t);
    if log_shown(false, view.log_loaded, rows.is_empty()) == LogShown::Loading {
        return div()
            .id("graph-loading")
            .role(Role::Status)
            .aria_label("Loading the history")
            .h(px(ROW))
            .px_2()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(fs_md()))
            .text_color(t.text_muted)
            .child(Spinner::new().with_size(px(12.)).color(t.text_muted))
            .child("Loading history…")
            .into_any_element();
    }
    if rows.is_empty() {
        return Empty::new()
            .p_4()
            .header(
                EmptyHeader::new().title(
                    EmptyTitle::new()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.text_muted)
                        .child("No commits"),
                ),
            )
            .into_any_element();
    }
    let live_by_id: HashMap<&str, &Chat> = live
        .iter()
        .map(|th| (th.id.as_str(), th.as_ref()))
        .collect();
    let archived_by_id: HashMap<&str, &Chat> = archived
        .iter()
        .map(|th| (th.id.as_str(), th.as_ref()))
        .collect();
    let hover = t.bg_hover;
    let mut list = div()
        .id("commit-history")
        .role(Role::List)
        .aria_label("Commit history")
        .flex()
        .flex_col();
    let weak = cx.entity().downgrade();
    for row in &rows {
        let commit = row.commit;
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
        let chat = commit
            .chat_id
            .as_deref()
            .and_then(|id| live_by_id.get(id).or(archived_by_id.get(id)).copied());
        let is_live = chat.is_some_and(|th| live_by_id.contains_key(th.id.as_str()));
        // Only a live chat's replies can be undone; an archived one is restored first.
        let undoable = is_live && !commit.replies.is_empty();
        let menu_open = view.menu_for(&commit.hash);
        let group = SharedString::from(format!("commit:{}", commit.hash));
        let mark = chat.map(|th| {
            let logo = agent_logo(th.agent, th.model.as_deref(), 12.);
            if is_live {
                let label = format!("Committed from {}", th.title);
                let id = th.id.clone();
                let view = cx.weak_entity();
                patchwork_design_theme::button(SharedString::from(format!("from:{}", commit.hash)))
                    .ghost()
                    .accessibility_label(label.clone())
                    .tooltip(label.clone())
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
                    .aria_label(label.clone())
                    .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                    .flex()
                    .flex_none()
                    .child(logo)
                    .into_any_element()
            }
        });
        let chat_id = chat.map(|th| th.id.clone());
        let undo = undoable.then(|| {
            let (hash, chat) = (commit.hash.clone(), chat_id.clone().unwrap_or_default());
            let replies = commit.clone();
            patchwork_design_theme::button(SharedString::from(format!("undo:{hash}")))
                .ghost()
                .accessibility_label("Undo a reply")
                .tooltip("Undo a reply")
                .size_4()
                .p_0()
                .flex_none()
                .justify_center()
                .rounded(px(radius_sm()))
                .text_color(t.text_muted)
                .aria_expanded(menu_open)
                .when(!menu_open, |b| {
                    b.opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .focus(|s| s.opacity(1.))
                })
                .child(patchwork_design_icons::icon(IconName::ArrowUUpLeft, 12.))
                .dropdown_menu_with_anchor(Anchor::TopRight, {
                    let weak = weak.clone();
                    move |m, _, _| {
                        undo_items(&weak, &replies, &chat)
                            .into_iter()
                            .fold(m, PopupMenu::item)
                    }
                })
                .on_open_change(open_change(&weak, hash))
        });
        let more_key = format!("more:{}", commit.hash);
        let more_open = view.menu_for(&more_key);
        let detail_open = view.detail_open(&commit.hash);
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
        let more = {
            patchwork_design_theme::button(SharedString::from(format!("more:{}", commit.hash)))
                .ghost()
                .accessibility_label("Commit actions")
                .tooltip("Commit actions")
                .size_4()
                .p_0()
                .flex_none()
                .justify_center()
                .rounded(px(radius_sm()))
                .text_color(t.text_muted)
                .aria_expanded(more_open)
                .when(!more_open, |b| {
                    b.opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .focus(|s| s.opacity(1.))
                })
                .child(patchwork_design_icons::icon(IconName::DotsThree, 12.))
                .dropdown_menu_with_anchor(Anchor::TopRight, menu.clone())
                .on_open_change(open_change(&weak, more_key))
        };
        let detail_hash = commit.hash.clone();
        let refs = (head.is_some() || !remotes.is_empty()).then(|| {
            let ref_names: SharedString = match head {
                Some(h) => h.name.clone().into(),
                None => remotes.join(", ").into(),
            };
            // Capped to keep the subject in view; the whole name shows on hover.
            div()
                .id(SharedString::from(format!("refs-{}", commit.hash)))
                .tooltip({
                    let ref_names = ref_names.clone();
                    move |window, cx| Tooltip::new(ref_names.clone()).build(window, cx)
                })
                .max_w(px(120.))
                .flex_none()
                .truncate()
                .text_size(px(fs_sm()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if head.is_some() {
                    t.accent_text
                } else {
                    row.color
                })
                .child(ref_names.clone())
        });
        list = list.child(
            div()
                .id(group.clone())
                .group(group.clone())
                .role(Role::ListItem)
                .aria_label(commit.subject.clone())
                .h(px(ROW))
                .flex()
                .items_center()
                .gap_1p5()
                .pr_2()
                .pl_1()
                .hover(move |s| s.bg(hover))
                .child(row_graph(row, t.bg_panel))
                .children(mark)
                .child(
                    patchwork_design_theme::button(SharedString::from(format!(
                        "subject:{}",
                        commit.hash
                    )))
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
                .child(more)
                .children(refs)
                .context_menu(menu),
        );
        list = list.children(view.detail_view(&commit.hash, t));
    }
    if view.more {
        list = list.child(
            div().h(px(ROW)).flex().items_center().px_2().child(
                patchwork_design_theme::button("load-more")
                    .ghost()
                    .accessibility_label("Load more")
                    .h_auto()
                    .p_0()
                    .text_color(t.accent_text)
                    .child(div().text_size(px(fs_md())).child("Load more"))
                    .on_click(cx.listener(|v, _, _, cx| v.load_more(cx))),
            ),
        );
    }
    let error: Option<Div> = view.undo_error.clone().map(|e| {
        div()
            .px_2()
            .pb_1()
            .text_size(px(fs_sm()))
            .text_color(t.danger)
            .child(e)
    });
    div()
        .children(error.map(|e| e.id("undo-error").role(Role::Alert)))
        .child(list)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_history_says_no_commits_only_once_read() {
        assert_eq!(log_shown(false, false, true), LogShown::Loading);
        assert_eq!(log_shown(false, true, true), LogShown::Empty);
    }

    #[test]
    fn rows_stay_while_the_history_is_read_again() {
        assert_eq!(log_shown(false, false, false), LogShown::Rows);
        assert_eq!(log_shown(false, true, false), LogShown::Rows);
    }

    #[test]
    fn a_failed_read_shows_its_error() {
        assert_eq!(log_shown(true, true, true), LogShown::Error);
        assert_eq!(log_shown(true, false, false), LogShown::Error);
    }
}
