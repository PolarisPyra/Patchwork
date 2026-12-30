//! Find in chat: a search button over the chat that widens into a find field.
//!
//! It counts the matches in the chat's texts as quilt-base's text view renders them and steps
//! through them with Enter, Shift+Enter or its arrows; the texts mark them and scroll to the
//! current one. Ctrl+F opens it, and Esc closes it.

use crate::window::Workspace;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui::{
    App, Div, Entity, FocusHandle, Focusable, KeyDownEvent, ListOffset, Role, SharedString,
    Stateful, Window, div, point, prelude::*, px,
};
use patchwork_client::local::core::chats::{Chat, Message, Role as MessageRole};
use std::sync::Arc;
use patchwork_client::local::core::orchestration::{Upkeep, upkeep};

use crate::chat::ChatView;
use crate::chat::transcript::message_list::text_key;
use crate::chat::transcript::reply::pieces::{TEXT_PER_PIECE, clears_goal};
use crate::chat::transcript::user_message::{project_root, shown_text, user_text_key};
use std::path::Path;
use quilt::Disableable as _;
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::editor::{Input, InputEvent, TextArea};
use patchwork_ui::icons::IconName;
use patchwork_ui::icons::icon;
use patchwork_ui::text::markdown::{
    Found, found_in, is_cached, is_parsing, mark_found, parts_of, reveal,
};
use patchwork_ui::{Theme, fs_sm, fs_xs, radius, radius_sm};
use patchwork_ui::chat::{turn_contents::Step, turn_contents::steps_of};

/// What `current` holds after the query changes: the newest match, since a chat is read from its
/// end.
const NEWEST: usize = usize::MAX;

#[derive(Default)]
pub struct FindState {
    field: Option<Entity<TextArea>>,
    open: bool,
    /// What had the keys when the field opened, which gets them back when it closes.
    came_from: Option<FocusHandle>,
    current: usize,
    /// The current match changed and has not been scrolled to yet.
    reveal: bool,
    /// The matches as of the last frame drawn.
    found: Vec<Match>,
    /// Cached per-text match map passed to [`mark_found`], rebuilt only when `found` or
    /// `current` changes.
    by_text: Arc<HashMap<SharedString, Found>>,
    /// The `current` index baked into `by_text`, if any.
    marked_current: Option<usize>,
    /// Whether any text has matches marked.
    marked: bool,
    /// What each shown message matched, for the query, chat and notes they were found with.
    searched: Searched,
}

/// The matches of one query in one chat, by shown message.
#[derive(Default)]
struct Searched {
    needle: String,
    chat: String,
    notes: patchwork_ui::chat::turn_contents::StepView,
    rows: Vec<RowFound>,
}

/// What one shown message matched. One settled and unchanged since is not searched again unless an
/// off-screen match's text later enters the rendered cache; one still streaming, or with a text
/// still parsing, keeps no message and is searched every frame.
struct RowFound {
    of: Option<Arc<Message>>,
    expanded: bool,
    live: bool,
    found: Vec<Match>,
}

/// One place the query was found: the message's row, the text's key, and where in that text as
/// it is rendered.
#[derive(Clone)]
struct Match {
    row: usize,
    key: SharedString,
    range: Range<usize>,
}

/// Updates `searched` with every match of `needle` in the chat's texts as the transcript draws
/// them, in order: a user's message as it shows, and each part of a reply's text steps. Returns
/// whether any row changed.
fn matches(
    searched: &mut Searched,
    chat: &Chat,
    notes: patchwork_ui::chat::turn_contents::StepView,
    expanded: &HashSet<String>,
    needle: &str,
    cx: &mut App,
) -> bool {
    let mut changed = false;
    if searched.needle != needle || searched.chat != chat.id || searched.notes != notes {
        searched.needle.clear();
        searched.needle.push_str(needle);
        searched.chat.clone_from(&chat.id);
        searched.notes = notes;
        searched.rows.clear();
        changed = true;
    }
    let mut root: Option<Option<std::path::PathBuf>> = None;
    let mut shown = 0;
    for (row, m) in chat.messages.iter().filter(|m| !m.queued).enumerate() {
        shown = row + 1;
        let open = expanded.contains(&m.id);
        let kept = searched.rows.get(row).is_some_and(|r| {
            r.expanded == open
                && r.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, m))
                && (r.live || !r.found.iter().any(|hit| is_cached(&hit.key, cx)))
        });
        if kept {
            continue;
        }
        changed = true;
        let root = root.get_or_insert_with(|| project_root(chat, cx));
        let found = matches_in(row, m, root.as_deref(), notes, open, needle, cx);
        let settled = !m.is_streaming() && !found.1;
        let next = RowFound {
            of: settled.then(|| Arc::clone(m)),
            expanded: open,
            live: found.2,
            found: found.0,
        };
        match searched.rows.get_mut(row) {
            Some(r) => *r = next,
            None => searched.rows.push(next),
        }
    }
    if searched.rows.len() != shown {
        searched.rows.truncate(shown);
        changed = true;
    }
    changed
}

/// Every match of `needle` in the shown message `m` at `row`, whether any of its texts is still
/// parsing, and whether every matched text came from a live cached `TextViewState`.
fn matches_in(
    row: usize,
    m: &Message,
    root: Option<&Path>,
    notes: patchwork_ui::chat::turn_contents::StepView,
    expanded: bool,
    needle: &str,
    cx: &mut App,
) -> (Vec<Match>, bool, bool) {
    let mut found = Vec::new();
    let mut parsing = false;
    let mut live = true;
    let mut add = |key: SharedString, ranges: Vec<Range<usize>>, cx: &App| {
        parsing |= is_parsing(&key, cx);
        if !ranges.is_empty() && !is_cached(&key, cx) {
            live = false;
        }
        found.extend(ranges.into_iter().map(|range| Match {
            row,
            key: key.clone(),
            range,
        }));
    };
    if m.role == MessageRole::User {
        // A goal continuation and a /compact draw no text of their own.
        if patchwork_ui::chat::turns::is_goal_upkeep(&m.text)
            || upkeep(&m.text) == Some(Upkeep::Compact)
        {
            return (found, false, true);
        }
        let key = user_text_key(&m.id);
        let text = shown_text(m, root, expanded, cx);
        let ranges = found_in(&key, &text, expanded, needle, cx);
        add(key, ranges, cx);
        return (found, parsing, live);
    }
    let steps = steps_of(m, notes);
    if clears_goal(&steps) {
        return (found, false, true);
    }
    for (i, step) in steps.iter().enumerate() {
        match step {
            Step::Text(text) | Step::Said(text) => {
                for part in parts_of(text, TEXT_PER_PIECE) {
                    let key = text_key(&m.id, i, part.start);
                    let ranges = found_in(&key, &text[part], false, needle, cx);
                    add(key, ranges, cx);
                }
            }
            Step::Plan(text) => {
                let body = crate::chat::above_composer::proposed_plan::plan_body(text);
                let key = SharedString::from(format!("{}-plan-{i}-body", m.id));
                let ranges = found_in(&key, &body, false, needle, cx);
                add(key, ranges, cx);
            }
            _ => {}
        }
    }
    (found, parsing, live)
}

impl ChatView {
    fn find_query(&self, cx: &App) -> String {
        self.find
            .field
            .as_ref()
            .map(|f| f.read(cx).value().to_ascii_lowercase())
            .unwrap_or_default()
    }

    /// Opens the field, or focuses it when open, with its text selected so typing replaces the
    /// last search.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = if let Some(field) = &self.find.field {
            field.clone()
        } else {
            let field = cx.new(|cx| TextArea::input(cx).placeholder("Find"));
            cx.subscribe(&field, |this, _, event: &InputEvent, cx| match event {
                // The newest match first, since a chat is read from its end.
                InputEvent::Change => {
                    this.find.current = NEWEST;
                    this.find.reveal = true;
                    cx.notify();
                }
                // Enter steps to the next match, Shift+Enter back.
                InputEvent::PressEnter { shift, .. } => {
                    this.step_find(if *shift { -1 } else { 1 }, cx);
                }
            })
            .detach();
            self.find.field = Some(field.clone());
            field
        };
        if !self.find.open {
            self.find.open = true;
            self.find.reveal = true;
            self.find.came_from = window.focused(cx);
        }
        window.focus(&field.read(cx).focus_handle(cx), cx);
        field.update(cx, |f, cx| f.select_everything(window, cx));
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.open = false;
        // Back to where the keys were, not into the composer: closing a search is not a wish to
        // write a message.
        let back = self
            .find
            .came_from
            .take()
            .unwrap_or_else(|| self.home_focus.clone());
        window.focus(&back, cx);
        cx.notify();
    }

    /// Moves `delta` matches on, wrapping around.
    fn step_find(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.find.found.len();
        if count == 0 {
            return;
        }
        let at = self.find.current.min(count - 1) as isize;
        self.find.current = (at + delta).rem_euclid(count as isize) as usize;
        self.find.reveal = true;
        cx.notify();
    }

    /// Finds the query in `chat` and marks the matches in its texts, the current one stronger.
    /// Unmarks every text while the field is closed or empty, or no chat is open.
    ///
    /// `notes` is whether the transcript shows notes, and `expanded` the long user messages
    /// expanded, so the texts searched are the texts drawn.
    pub fn mark_find(
        &mut self,
        chat: Option<&Chat>,
        notes: patchwork_ui::chat::turn_contents::StepView,
        expanded: &HashSet<String>,
        cx: &mut App,
    ) {
        let needle = if self.find.open {
            self.find_query(cx)
        } else {
            String::new()
        };
        let active = match chat {
            Some(chat) if self.find.open && !needle.trim().is_empty() => Some(chat),
            _ => None,
        };
        let Some(chat) = active else {
            if !self.find.searched.needle.is_empty() {
                self.find.searched = Searched::default();
                patchwork_ui::text::markdown::clear_search_cache(cx);
            }
            self.find.found.clear();
            self.find.by_text = Arc::default();
            self.find.marked_current = None;
            if self.find.marked {
                mark_found("", &self.find.by_text, cx);
                self.find.marked = false;
            }
            return;
        };
        let changed = matches(&mut self.find.searched, chat, notes, expanded, &needle, cx);
        if changed {
            self.find.found = self
                .find
                .searched
                .rows
                .iter()
                .flat_map(|r| r.found.iter().cloned())
                .collect();
        }
        if self.find.found.is_empty() {
            self.find.by_text = Arc::default();
            self.find.marked_current = None;
            if self.find.marked {
                mark_found("", &self.find.by_text, cx);
                self.find.marked = false;
            }
            return;
        }
        self.find.current = self.find.current.min(self.find.found.len() - 1);
        if changed || self.find.marked_current != Some(self.find.current) || !self.find.marked {
            let mut by_text: HashMap<SharedString, Found> = HashMap::new();
            for (i, m) in self.find.found.iter().enumerate() {
                let found = by_text.entry(m.key.clone()).or_default();
                if i == self.find.current {
                    found.current = Some(found.ranges.len());
                }
                found.ranges.push(m.range.clone());
            }
            self.find.by_text = Arc::new(by_text);
            self.find.marked_current = Some(self.find.current);
        }
        mark_found(&needle, &self.find.by_text, cx);
        self.find.marked = true;
    }
}

impl Workspace {
    /// Opens the find field over the open chat, or focuses it when open.
    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_view
            .clone()
            .update(cx, |v, cx| v.open_find(window, cx));
    }

    /// Once the transcript has drawn, scrolls the current match into view. A row out of sight
    /// is scrolled to first, and the match in it on the next pass.
    pub(crate) fn reveal_find(
        &mut self,
        v: &mut ChatView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !v.find.reveal || !v.find.open {
            return;
        }
        v.find.reveal = false;
        let Some(m) = v.find.found.get(v.find.current).cloned() else {
            return;
        };
        // Unfold collapsed user messages, plans, or reply folds that hold the current match so
        // scrolling reveals the highlighted text instead of stopping on a collapsed header.
        let mut opened = false;
        if let Some(msg) = self
            .chat
            .as_ref()
            .and_then(|t| t.messages.iter().filter(|msg| !msg.queued).nth(m.row))
            .cloned()
        {
            if msg.role == MessageRole::User {
                if msg.text.len() > 20_000 && self.transcript.user.expanded.insert(msg.id.clone()) {
                    opened = true;
                }
            } else {
                let compact = patchwork_client::AppState::get(cx).settings.compact_tools;
                if !crate::chat::transcript::reply::pieces::is_open(self, &msg, compact) {
                    if compact {
                        self.transcript.open_folds.insert(msg.id.clone());
                    } else if self.transcript.streamed.contains(&msg.id) {
                        self.transcript.open_folds.remove(&msg.id);
                    } else {
                        self.transcript.open_folds.insert(msg.id.clone());
                    }
                    opened = true;
                }
                if let Some(plan_key) = m.key.strip_suffix("-body")
                    && plan_key.contains("-plan-")
                    && self
                        .proposed
                        .expanded
                        .put(plan_key.to_owned(), ())
                        .is_none()
                {
                    opened = true;
                }
            }
        }
        if opened {
            v.find.reveal = true;
            cx.notify();
            return;
        }
        let item = self.item_of_text(m.row, &m.key);
        cx.on_next_frame(window, move |this, _, cx| {
            let list = this.transcript.list.clone();
            // Rows out of sight are not laid out, so the row goes to the top first.
            if list.bounds_for_item(item).is_none() && list.logical_scroll_top().item_ix != item {
                list.scroll_to(ListOffset {
                    item_ix: item,
                    offset_in_item: px(0.),
                });
                this.chat_view
                    .clone()
                    .update(cx, |v, _| v.find.reveal = true);
            } else {
                reveal(&m.key, m.range.clone(), cx);
            }
            cx.notify();
        });
    }

    /// Moves `delta` matches on in the open chat.
    pub(crate) fn step_find(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.chat_view
            .clone()
            .update(cx, |v, cx| v.step_find(delta, cx));
    }

    pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_view
            .clone()
            .update(cx, |v, cx| v.close_find(window, cx));
    }
}

fn small_button(
    id: &'static str,
    label: &'static str,
    name: IconName,
    enabled: bool,
    t: &Theme,
    cx: &App,
) -> Button {
    // Muted at rest; the hover fill and full text on hover, faded while it can't act.
    let look = ButtonCustomVariant::new(cx)
        .foreground(t.text)
        .hover(t.bg_hover)
        .active(t.bg_hover);
    patchwork_ui::button(id)
        .custom(look)
        .accessibility_label(label)
        .disabled(!enabled)
        .when(!enabled, |b| b.opacity(0.4))
        .size_5()
        .px_0()
        .rounded(px(radius_sm()))
        .text_color(t.text_muted)
        .child(icon(name, 13.))
}

/// The search button over the chat, widened into the field while open.
pub fn find_field(v: &ChatView, t: &Theme, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let open = v.find.open;
    let fg = t.text;
    let toggle = patchwork_ui::button("find-toggle")
        .custom(ButtonCustomVariant::new(cx).foreground(fg))
        .accessibility_label(if open {
            "Focus find field"
        } else {
            "Find in chat"
        })
        .aria_expanded(open)
        .h_full()
        .w(px(26.))
        .px_0()
        // The frame's `overflow_hidden` clips to a rectangle, so the button's hover fill rounds
        // its own outer corners to match the frame's: all four while it is the whole frame.
        .map(|b| {
            if open {
                b.rounded_l(px(radius()))
            } else {
                b.rounded(px(radius()))
            }
        })
        .text_color(t.text_muted)
        .child(icon(IconName::MagnifyingGlass, 14.))
        .on_click(cx.listener(|w, _, window, cx| w.open_find(window, cx)));
    let frame = div()
        .id("find")
        .role(Role::Search)
        .aria_label("Find in chat")
        .flex()
        .h_7()
        .map(|d| {
            if open {
                d.w(px(288.)).max_w_full().min_w_0().flex_shrink(1.)
            } else {
                d.w(px(28.)).flex_none()
            }
        })
        .items_center()
        .overflow_hidden()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .shadow(vec![gpui::BoxShadow {
            color: t.shadow_soft(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(toggle);
    let Some(field) = v.find.field.clone().filter(|_| open) else {
        return frame;
    };
    let empty = field.read(cx).value().is_empty();
    let count = v.find.found.len();
    let at = v.find.current.min(count.saturating_sub(1));
    let status = if empty {
        String::new()
    } else if count == 0 {
        "No results".into()
    } else {
        format!("{} of {count}", at + 1)
    };
    let any = count > 0;
    frame
        // Esc closes only the field, not what is behind it.
        .on_key_down(cx.listener(|w, e: &KeyDownEvent, window, cx| {
            if e.keystroke.key == "escape" {
                cx.stop_propagation();
                w.close_find(window, cx);
            }
        }))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_0p5()
                .pr_1()
                .child(
                    div().flex_1().min_w_0().text_size(px(fs_sm())).child(
                        Input::new(&field)
                            .appearance(false)
                            .aria_label("Find in chat"),
                    ),
                )
                .child(
                    div()
                        .id("find-status")
                        .role(Role::Status)
                        .aria_label(status.clone())
                        .flex_none()
                        .px_1()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(status),
                )
                .child({
                    let b = small_button(
                        "find-previous",
                        "Previous match",
                        IconName::CaretUp,
                        any,
                        t,
                        cx,
                    );
                    if any {
                        b.on_click(cx.listener(|w, _, _, cx| w.step_find(-1, cx)))
                    } else {
                        b
                    }
                })
                .child({
                    let b =
                        small_button("find-next", "Next match", IconName::CaretDown, any, t, cx);
                    if any {
                        b.on_click(cx.listener(|w, _, _, cx| w.step_find(1, cx)))
                    } else {
                        b
                    }
                })
                .child(
                    small_button("find-close", "Close find", IconName::X, true, t, cx)
                        .on_click(cx.listener(|w, _, window, cx| w.close_find(window, cx))),
                ),
        )
}
