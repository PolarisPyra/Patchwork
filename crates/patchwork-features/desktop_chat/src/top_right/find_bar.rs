//! Find in chat: a search button over the chat that widens into a find field.
//!
//! It counts the matches in the chat's texts as the kit's text view renders them and steps
//! through them with Enter, Shift+Enter or its arrows; the texts mark them and scroll to the
//! current one. Ctrl+F opens it, and Esc closes it.

// Rust guideline compliant 2026-11-29

use crate::prelude::*;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui::{
    App, Div, Entity, FocusHandle, Focusable, KeyDownEvent, ListOffset, Role, SharedString,
    Stateful, Window, div, point, prelude::*, px,
};
use patchwork_client::local::core::chats::{Chat, Message, Role as MessageRole};
use std::sync::Arc;
use patchwork_client::local::core::orchestration::{Upkeep, upkeep};

use crate::ChatView;
use crate::transcript::message_list::text_key;
use crate::transcript::reply::pieces::{TEXT_PER_PIECE, clears_goal};
use crate::transcript::user_message::{shown_text, user_text_key};
use gpui::component::Disableable as _;
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::input::{Input, InputEvent, InputState};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::icons::icon;
use patchwork_design_theme::text::markdown::{
    Found, found_in, is_parsing, mark_found, parts_of, reveal,
};
use patchwork_design_theme::{Theme, fs_sm, fs_xs, radius, radius_sm};
use patchwork_design_theme::chat::{turn_contents::Step, turn_contents::steps_of};

/// What `current` holds after the query changes: the newest match, since a chat is read from its
/// end.
const NEWEST: usize = usize::MAX;

#[derive(Default)]
pub struct FindState {
    field: Option<Entity<InputState>>,
    open: bool,
    /// What had the keys when the field opened, which gets them back when it closes.
    came_from: Option<FocusHandle>,
    current: usize,
    /// The current match changed and has not been scrolled to yet.
    reveal: bool,
    /// The matches as of the last frame drawn.
    found: Vec<Match>,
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
    notes: bool,
    rows: Vec<RowFound>,
}

/// What one shown message matched. One settled and unchanged since is not searched again; one
/// still streaming, or with a text still parsing, keeps no message and is searched every frame.
struct RowFound {
    of: Option<Arc<Message>>,
    expanded: bool,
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

/// Every match of `needle` in the chat's texts as the transcript draws them, in order: a user's
/// message as it shows, and each part of a reply's text steps.
fn matches(
    searched: &mut Searched,
    chat: &Chat,
    notes: bool,
    expanded: &HashSet<String>,
    needle: &str,
    cx: &mut App,
) -> Vec<Match> {
    if searched.needle != needle || searched.chat != chat.id || searched.notes != notes {
        searched.needle.clear();
        searched.needle.push_str(needle);
        searched.chat.clone_from(&chat.id);
        searched.notes = notes;
        searched.rows.clear();
    }
    let mut shown = 0;
    for (row, m) in chat.messages.iter().filter(|m| !m.queued).enumerate() {
        shown = row + 1;
        let open = expanded.contains(&m.id);
        let kept = searched.rows.get(row).is_some_and(|r| {
            r.expanded == open && r.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, m))
        });
        if kept {
            continue;
        }
        let found = matches_in(row, m, notes, open, needle, cx);
        let settled = !m.is_streaming() && !found.1;
        let next = RowFound {
            of: settled.then(|| Arc::clone(m)),
            expanded: open,
            found: found.0,
        };
        match searched.rows.get_mut(row) {
            Some(r) => *r = next,
            None => searched.rows.push(next),
        }
    }
    searched.rows.truncate(shown);
    searched
        .rows
        .iter()
        .flat_map(|r| r.found.iter().cloned())
        .collect()
}

/// Every match of `needle` in the shown message `m` at `row`, and whether any of its texts is
/// still parsing.
fn matches_in(
    row: usize,
    m: &Message,
    notes: bool,
    expanded: bool,
    needle: &str,
    cx: &mut App,
) -> (Vec<Match>, bool) {
    let mut found = Vec::new();
    let mut parsing = false;
    let mut add = |key: SharedString, ranges: Vec<Range<usize>>, cx: &App| {
        parsing |= is_parsing(&key, cx);
        found.extend(ranges.into_iter().map(|range| Match {
            row,
            key: key.clone(),
            range,
        }));
    };
    if m.role == MessageRole::User {
        // A goal continuation and a /compact draw no text of their own.
        if patchwork_design_theme::chat::turns::is_goal_upkeep(&m.text)
            || upkeep(&m.text) == Some(Upkeep::Compact)
        {
            return (found, false);
        }
        let key = user_text_key(&m.id);
        let text = shown_text(m, expanded, cx);
        let ranges = found_in(&key, &text, true, needle, cx);
        add(key, ranges, cx);
        return (found, parsing);
    }
    let steps = steps_of(m, notes);
    if clears_goal(&steps) {
        return (found, false);
    }
    for (i, step) in steps.iter().enumerate() {
        let Step::Text(text) = step else {
            continue;
        };
        for part in parts_of(text, TEXT_PER_PIECE) {
            let key = text_key(&m.id, i, part.start);
            let ranges = found_in(&key, &text[part], false, needle, cx);
            add(key, ranges, cx);
        }
    }
    (found, parsing)
}

impl<W: ChatWindow> ChatView<W> {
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
            let field = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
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
                _ => {}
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
        field.update(cx, |f, cx| f.select_all(window, cx));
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
        notes: bool,
        expanded: &HashSet<String>,
        cx: &mut App,
    ) {
        let needle = self.find_query(cx);
        self.find.found = match chat {
            Some(chat) if self.find.open && !needle.trim().is_empty() => {
                matches(&mut self.find.searched, chat, notes, expanded, &needle, cx)
            }
            _ => Vec::new(),
        };
        if self.find.found.is_empty() {
            if self.find.marked {
                mark_found(&HashMap::new(), cx);
                self.find.marked = false;
            }
            return;
        }
        self.find.current = self.find.current.min(self.find.found.len() - 1);
        let mut by_text: HashMap<SharedString, Found> = HashMap::new();
        for (i, m) in self.find.found.iter().enumerate() {
            let found = by_text.entry(m.key.clone()).or_default();
            if i == self.find.current {
                found.current = Some(found.ranges.len());
            }
            found.ranges.push(m.range.clone());
        }
        mark_found(&by_text, cx);
        self.find.marked = true;
    }
}

/// The window's find bar methods, for any [`ChatWindow`].
pub trait FindBarExt: ChatWindow {
    /// Opens the find field over the open chat, or focuses it when open.
    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_view()
            .clone()
            .update(cx, |v, cx| v.open_find(window, cx));
    }

    /// Once the transcript has drawn, scrolls the current match into view. A row out of sight
    /// is scrolled to first, and the match in it on the next pass.
    fn reveal_find(&mut self, v: &mut ChatView<Self>, window: &mut Window, cx: &mut Context<Self>) {
        if !v.find.reveal || !v.find.open {
            return;
        }
        v.find.reveal = false;
        let Some(m) = v.find.found.get(v.find.current).cloned() else {
            return;
        };
        let item = self.item_of_text(m.row, &m.key);
        cx.on_next_frame(window, move |this, _, cx| {
            let list = this.transcript.list.clone();
            // Rows out of sight are not laid out, so the row goes to the top first.
            if list.bounds_for_item(item).is_none() && list.logical_scroll_top().item_ix != item {
                list.scroll_to(ListOffset {
                    item_ix: item,
                    offset_in_item: px(0.),
                });
                this.chat_view()
                    .clone()
                    .update(cx, |v, _| v.find.reveal = true);
            } else {
                reveal(&m.key, m.range.clone(), cx);
            }
            cx.notify();
        });
    }

    /// Moves `delta` matches on in the open chat.
    fn step_find(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.chat_view()
            .clone()
            .update(cx, |v, cx| v.step_find(delta, cx));
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_view()
            .clone()
            .update(cx, |v, cx| v.close_find(window, cx));
    }
}

impl<W: ChatWindow> FindBarExt for W {}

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
    patchwork_design_theme::button(id)
        .custom(look)
        .accessibility_label(label)
        .disabled(!enabled)
        .tooltip(label)
        .when(!enabled, |b| b.opacity(0.4))
        .size_5()
        .px_0()
        .rounded(px(radius_sm()))
        .text_color(t.text_muted)
        .child(icon(name, 13.))
}

/// The search button over the chat, widened into the field while open.
pub fn find_field<W: ChatWindow>(v: &ChatView<W>, t: &Theme, cx: &mut Context<W>) -> Stateful<Div> {
    let open = v.find.open;
    let fg = t.text;
    let toggle = patchwork_design_theme::button("find-toggle")
        .custom(ButtonCustomVariant::new(cx).foreground(fg))
        .accessibility_label(if open {
            "Focus find field"
        } else {
            "Find in chat"
        })
        .aria_expanded(open)
        .tooltip_with_action(
            if open {
                "Focus find field"
            } else {
                "Find in chat"
            },
            &patchwork_design_theme::actions::FindInChat,
            None,
        )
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
        .w(px(if open { 288. } else { 28. }))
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
    let query = v.find_query(cx);
    let count = v.find.found.len();
    let at = v.find.current.min(count.saturating_sub(1));
    let status = if query.is_empty() {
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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use gpui::TestAppContext;
    use patchwork_client::local::core::chats::{Chat, Message};

    use super::{Searched, matches};

    fn message(id: &str, role: &str, status: &str, text: &str) -> Arc<Message> {
        Arc::new(
            serde_json::from_str(&format!(
                r#"{{"id":"{id}","role":"{role}","text":"{text}","createdAt":0,"status":"{status}","parts":[{{"type":"text","text":"{text}"}}]}}"#
            ))
            .expect("a message"),
        )
    }

    fn chat(messages: Vec<Arc<Message>>) -> Chat {
        let mut chat: Chat = serde_json::from_str(
            r#"{"id":"c","title":"t","agent":"claude","createdAt":0,"messages":[]}"#,
        )
        .expect("a chat");
        chat.messages = messages;
        chat
    }

    #[gpui::test]
    fn a_settled_message_is_searched_once_and_a_changed_one_again(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(patchwork_design_theme::Theme::dark());
        });
        let mut searched = Searched::default();
        let open = HashSet::new();
        let find = |chat: &Chat, needle: &str, searched: &mut Searched, cx: &mut TestAppContext| {
            cx.run_until_parked();
            let rows = cx.update(|cx| matches(searched, chat, false, &open, needle, cx));
            cx.run_until_parked();
            rows.iter().map(|m| m.row).collect::<Vec<_>>()
        };
        let mut c = chat(vec![
            message("u", "user", "complete", "find me"),
            message("r", "assistant", "complete", "nothing here"),
            message("s", "assistant", "streaming", "find more"),
        ]);
        find(&c, "find", &mut searched, cx);
        assert_eq!(find(&c, "find", &mut searched, cx), vec![0, 2]);
        assert!(searched.rows[0].of.is_some(), "a settled message is kept");
        assert!(
            searched.rows[2].of.is_none(),
            "a streaming one is searched again"
        );

        c.messages[1] = message("r", "assistant", "complete", "find this now");
        find(&c, "find", &mut searched, cx);
        assert_eq!(find(&c, "find", &mut searched, cx), vec![0, 1, 2]);
        assert_eq!(find(&c, "more", &mut searched, cx), vec![2]);
        c.messages.truncate(1);
        assert_eq!(find(&c, "find", &mut searched, cx), vec![0]);
        assert_eq!(searched.rows.len(), 1);
    }
}
