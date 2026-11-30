//! One chat: its messages, and a box that sends to it or stops its turn.
//!
//! Messages sit under day stamps, and a run of tool calls folds into one quiet quote, so the
//! agent's replies are what the eye lands on. The chat opens at its newest message and follows new
//! ones while it is scrolled to the bottom. Only the messages near the screen are laid out, so a
//! long chat opens as fast as a short one.

// Rust guideline compliant 2026-10-09

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::time::Duration;

use gpui::base::slider::SliderEvent;
use gpui::component::bubble::{Bubble, BubbleContent, BubbleVariant};
use gpui::component::input::{InputEvent, Textarea, TextareaState};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::message::MessageAlignment;
use gpui::component::{Disableable as _, h_flex, v_flex};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    FollowMode, FontWeight, Hsla, InteractiveElement as _, IntoElement, ListAlignment, ListOffset,
    ListState, MouseDownEvent, ParentElement as _, Render, SharedString, Subscription, Styled as _,
    Task, TextInputAction, Window, div, list, prelude::FluentBuilder as _, px,
};
use patchwork_client::Session;
use patchwork_design_icons::IconName;
use patchwork_design_text::markdown::markdown;
use patchwork_design_icons::icon;
use patchwork_design_text::effort_label;
use patchwork_design_theme::{Theme, fs_lg, fs_md, fs_sm, fs_xs, font_mono, theme};
use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};
use patchwork_protocol::messages::{Message, Part, Role};
use patchwork_views_chat::image_markdown::without_image_markdown;

use crate::rail::{Rail, turns_of};
use crate::time::{needs_stamp, now_ms, stamp_ms};
use crate::{TOUCH, back_button, count, live_dot};

/// What the empty composer says, as the desktop's does.
const PLACEHOLDER: &str = "Ask anything";
/// The height of a line of the draft, as the desktop composer's.
const LINE: f32 = 22.;
/// The most lines the draft grows to before it scrolls.
const DRAFT_LINES: usize = 8;
/// The size of the send and stop discs, as the desktop composer's.
const DISC: f32 = 32.;
/// How far above and below the screen the list lays out messages ahead of a scroll, in pixels.
const OVERDRAW: f32 = 800.;
/// The fingerprint of the "Working…" row after the messages.
const WORKING: u64 = u64::MAX;
/// How long the turn rail stays out after the finger leaves it.
const LINGER: Duration = Duration::from_millis(2500);

/// What the chat asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatEvent {
    /// Go back to the chat list.
    Back,
}

/// The open chat, drawn from [`Session`].
pub struct ChatScreen {
    /// The composer's text, a gpui-kit text area that sends on Enter.
    draft: Entity<TextareaState>,
    /// The messages, laid out only near the screen. It keeps each row's height until the row
    /// changes.
    list: ListState,
    /// The chat the list shows, and each row's fingerprint as it was last laid out.
    shown: (Option<String>, Vec<u64>),
    /// The turn rail at the transcript's right edge.
    rail: Rail,
    /// Puts the rail away once it has been left alone for [`LINGER`].
    hide: Option<Task<()>>,
    /// Redraws the screen whenever the session changes and as the draft is typed in, and scrolls
    /// to the turn the rail is moved to.
    _subscriptions: [Subscription; 3],
}

impl std::fmt::Debug for ChatScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatScreen")
            .field("shown", &self.shown.0)
            .finish_non_exhaustive()
    }
}

impl ChatScreen {
    /// Makes the screen, which draws again whenever the session changes.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(PLACEHOLDER)
                .auto_grow(1, DRAFT_LINES)
                .submit_on_enter(true)
                .input_action(TextInputAction::Send)
                .autocorrect(true)
        });
        let typed = cx.subscribe_in(&draft, window, |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.send(window, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let rail = Rail::new(cx);
        let scrubbed = cx.subscribe_in(rail.slider(), window, |this, _, event, _, cx| {
            if let Some(row) = this.rail.moved(event) {
                this.list.scroll_to(ListOffset {
                    item_ix: row,
                    offset_in_item: px(0.),
                });
            }
            // A finger on the rail keeps it out; it goes a moment after the finger leaves.
            if matches!(event, SliderEvent::Release(_)) {
                this.hide_rail_later(cx);
            } else {
                this.hide = None;
            }
            cx.notify();
        });
        Self {
            draft,
            list: following(ListState::new(0, ListAlignment::Bottom, px(OVERDRAW))),
            shown: (None, Vec::new()),
            rail,
            hide: None,
            _subscriptions: [
                cx.observe_global::<Session>(|_, cx| cx.notify()),
                typed,
                scrubbed,
            ],
        }
    }

    /// Brings the turn rail out, to go again after [`LINGER`] unless a finger takes it.
    fn show_rail(&mut self, cx: &mut Context<'_, Self>) {
        self.rail.show();
        self.hide_rail_later(cx);
        cx.notify();
    }

    /// Puts the turn rail away after [`LINGER`], unless a finger holds it then.
    fn hide_rail_later(&mut self, cx: &mut Context<'_, Self>) {
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            // The screen may have closed meanwhile; then there is no rail to put away.
            let _ = this.update(cx, |this, cx| {
                if this.rail.hide() {
                    cx.notify();
                }
            });
        }));
    }

    /// Sends the draft, when there is one, and shows the newest message.
    fn send(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let text = self.draft.read(cx).value();
        if !text.trim().is_empty() {
            self.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
            Session::send(text.to_string(), cx);
            self.list.set_follow_mode(FollowMode::Tail);
        }
        cx.notify();
    }

    /// Tells the list which rows changed since the last frame, by their fingerprints `rows`, so it
    /// lays those out again. Another chat starts the list over at its newest message.
    fn sync(&mut self, chat: Option<String>, rows: Vec<u64>) {
        if chat == self.shown.0 {
            if let Some((old, count)) = changed(&self.shown.1, &rows) {
                self.list.splice(old, count);
            }
        } else {
            self.list.reset(rows.len());
            self.list.set_follow_mode(FollowMode::Tail);
            self.rail.clear();
        }
        self.shown = (chat, rows);
    }
}

/// The first and last of the `count` message rows that reach into `list`'s view, from its last
/// layout.
fn rows_in_view(list: &ListState, count: usize) -> Option<(usize, usize)> {
    let view = list.viewport_bounds();
    let mut seen: Option<(usize, usize)> = None;
    for row in list.logical_scroll_top().item_ix..count {
        let Some(bounds) = list.bounds_for_item(row) else {
            break;
        };
        if bounds.top() >= view.bottom() {
            break;
        }
        if bounds.bottom().max(bounds.top() + px(1.)) > view.top() {
            seen = Some((seen.map_or(row, |(first, _)| first), row));
        }
    }
    seen
}

/// `list` set to follow its newest row while scrolled to the bottom.
fn following(list: ListState) -> ListState {
    list.set_follow_mode(FollowMode::Tail);
    list
}

/// The rows that changed between fingerprints `old` and `new`: the range of old rows to drop, and
/// how many new rows take their place. `None` when nothing changed.
fn changed(old: &[u64], new: &[u64]) -> Option<(Range<usize>, usize)> {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    (same < old.len() || same < new.len()).then(|| (same..old.len(), new.len() - same))
}

/// What decides message `m`'s height: its parts and whether a day stamp sits above it. Text is
/// counted by length, so a reply streaming in changes it with each piece.
fn fingerprint(m: &Message, stamped: bool) -> u64 {
    let mut hash = DefaultHasher::new();
    m.id.hash(&mut hash);
    stamped.hash(&mut hash);
    for part in &m.parts {
        std::mem::discriminant(part).hash(&mut hash);
        match part {
            Part::Text { text } => text.len().hash(&mut hash),
            Part::Tool { summary, .. } => summary.hash(&mut hash),
            Part::Approval { title, .. } => title.hash(&mut hash),
            Part::Error { text } => text.hash(&mut hash),
            Part::Reasoning { .. } | Part::Plan { .. } => {}
        }
    }
    hash.finish()
}

/// Row `ix` of the open chat: message `ix` with its day stamp when it starts a new day, or the
/// "Working…" line after the last message while the agent runs.
fn row(ix: usize, cx: &App) -> AnyElement {
    let t = *theme(cx);
    let session = Session::get(cx);
    let messages = &session.messages.list;
    let body = if let Some(m) = messages.get(ix) {
        let before = ix
            .checked_sub(1)
            .and_then(|i| messages.get(i))
            .map(|b| b.created_at);
        v_flex()
            .gap_3()
            .when(needs_stamp(before, m.created_at), |row| {
                row.child(day_stamp(stamp_ms(m.created_at, now_ms()), &t))
            })
            .child(message(m, &t))
            .into_any_element()
    } else {
        h_flex()
            .gap_2()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(live_dot(&t))
            .child("Working…")
            .into_any_element()
    };
    div().px_4().pt_3().child(body).into_any_element()
}

impl EventEmitter<ChatEvent> for ChatScreen {}

impl Focusable for ChatScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.draft.focus_handle(cx)
    }
}

impl Render for ChatScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let session = Session::get(cx);
        let chat = session.chats.open_chat();
        let owned = chat.cloned();
        let title = chat.map_or_else(String::new, |c| c.title.clone());
        let project = chat
            .and_then(|c| c.project_id.as_deref())
            .and_then(|id| session.projects.find(id))
            .map(|p| p.name.clone());
        let running = chat.is_some_and(|c| c.status == ChatStatus::Running);
        let messages = &session.messages.list;
        let mut before = None;
        let mut rows = Vec::with_capacity(messages.len() + 1);
        for m in messages {
            rows.push(fingerprint(m, needs_stamp(before, m.created_at)));
            before = Some(m.created_at);
        }
        if running {
            rows.push(WORKING);
        }
        let open = session.chats.open.clone();
        self.sync(open, rows);
        let view = f32::from(self.list.viewport_bounds().size.height);
        let seen = rows_in_view(&self.list, messages.len());
        let dismiss = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            if this.rail.hide() {
                this.hide = None;
                cx.notify();
            }
        });
        let (rail, card) = self
            .rail
            .render(&turns_of(messages), seen, view, dismiss, &t, cx)
            .map_or((None, None), |(rail, card)| (Some(rail), card));
        // A sideways swipe anywhere on the transcript brings the rail out, and the same finger then
        // scrubs it.
        let me = cx.entity().downgrade();
        let swipe = rail.is_some().then(|| {
            self.rail.sweep(move |_, cx| {
                let _ = me.update(cx, ChatScreen::show_rail);
            })
        });
        self.rail.sync(cx);
        let back = back_button("chat.back", &t, cx).on_click(cx.listener(|_, _, _, cx| {
            Session::close(cx);
            cx.emit(ChatEvent::Back);
        }));
        v_flex()
            .size_full()
            .child(header(back, &title, &t))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(self.list.clone(), |ix, _, cx| row(ix, cx))
                            .size_full()
                            .pb_4(),
                    )
                    .children(swipe)
                    .children(rail)
                    .children(card),
            )
            .child(self.composer(owned.as_ref(), project.as_deref(), running, &t, window, cx))
    }
}

/// The chat's top bar: a round back button, and the chat's avatar and title in the middle.
fn header(back: Button, title: &str, t: &Theme) -> impl IntoElement {
    let slot = || div().flex_none().w(px(TOUCH));
    h_flex()
        .flex_none()
        .h(px(TOUCH + 16.))
        .px_4()
        .pt_2()
        .gap_2()
        .child(slot().child(back))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .justify_center()
                .gap_2()
                .child(icon(IconName::ChatCircle, 20.).text_color(t.text_muted))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(title.to_string()),
                ),
        )
        .child(slot())
}

/// The time above a group of messages, centered and quiet.
fn day_stamp(text: String, t: &Theme) -> Div {
    div()
        .w_full()
        .pt_2()
        .flex()
        .justify_center()
        .text_size(px(fs_xs()))
        .text_color(t.text_subtle)
        .child(text)
}

impl ChatScreen {
    /// The box a reply is typed into, drawn as the desktop composer: an outer frame naming the
    /// project, and inside it a lighter card with the draft and a footer showing the model and
    /// access, with Stop while the agent runs and the round send button.
    fn composer(
        &self,
        chat: Option<&Chat>,
        project: Option<&str>,
        running: bool,
        t: &Theme,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let focused = self.draft.focus_handle(cx).is_focused(window);
        let field = div().w_full().min_h_11().px_3().pt_2p5().pb_0p5().child(
            Textarea::new(&self.draft)
                .appearance(false)
                .p_0()
                .text_size(px(fs_lg()))
                .line_height(px(LINE))
                .text_color(t.text),
        );
        let card = v_flex()
            .rounded(px(16.))
            .border_1()
            .border_color(if focused {
                t.border_strong
            } else {
                t.border_tint()
            })
            .bg(t.bg_tint())
            .child(field)
            .child(self.footer(chat, running, t, cx));
        let project = div()
            .h_10()
            .flex()
            .items_center()
            .px_2()
            .min_w_0()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(project.unwrap_or("No project").to_string()),
            );
        div().flex_none().px_3().pt_2().pb_3().child(
            v_flex()
                .rounded(px(20.))
                .border_1()
                .border_color(t.text.opacity(0.055))
                .bg(t.bg_editor.opacity(0.82))
                .px(px(3.))
                .pb(px(3.))
                .child(project)
                .child(card),
        )
    }

    /// The row under the draft: the model and its effort at the left; the access mode, Stop while
    /// the agent runs, and the round send button at the right.
    fn footer(
        &self,
        chat: Option<&Chat>,
        running: bool,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let model = chat
            .and_then(|c| c.model.clone())
            .unwrap_or_else(|| "Default".into());
        let effort = chat.and_then(|c| c.effort.as_deref()).map(effort_label);
        let (access, access_icon) = access_of(chat.map(|c| c.access_mode).unwrap_or_default());
        let model = h_flex()
            .flex_1()
            .min_w_0()
            .h(px(DISC))
            .px_2()
            .gap_1p5()
            .text_size(px(fs_md()))
            .child(div().min_w_0().truncate().text_color(t.text).child(model))
            .children(effort.map(|e| div().flex_none().text_color(t.text_muted).child(e)));
        let access = h_flex()
            .flex_none()
            .h(px(DISC))
            .px_2()
            .gap_1p5()
            .text_size(px(fs_md()))
            .text_color(t.text_muted)
            .child(icon(access_icon, 14.))
            .child(access);
        let stop = running.then(|| {
            let hover = t.bg_hover;
            Button::new("composer.stop")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(t.text)
                        .hover(hover)
                        .active(hover),
                )
                .size(px(DISC))
                .rounded_full()
                .bg(t.bg_selected_muted)
                .icon(IconName::StopFill)
                .accessibility_label("Stop the reply")
                .on_click(cx.listener(|_, _, _, cx| Session::stop(cx)))
        });
        let send = (!running).then(|| {
            let blocked = self.draft.read(cx).value().trim().is_empty();
            let (fill, glyph) = (t.text, t.bg_editor);
            Button::new("composer.send")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(glyph)
                        .hover(fill.opacity(0.9))
                        .active(fill.opacity(0.9)),
                )
                .size(px(DISC))
                .rounded_full()
                .icon(IconName::ArrowUpBold)
                .disabled(blocked)
                .map(|b| {
                    if blocked {
                        b.bg(t.bg_selected_muted).text_color(t.text_subtle)
                    } else {
                        b.bg(fill).text_color(glyph)
                    }
                })
                .accessibility_label("Send message")
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        });
        h_flex()
            .w_full()
            .gap_1()
            .px_2()
            .pt_1()
            .pb_2()
            .child(model)
            .child(
                h_flex()
                    .flex_none()
                    .gap_0p5()
                    .child(access)
                    .children(stop)
                    .children(send),
            )
    }
}

/// An access mode's name and icon, as the desktop composer shows it.
fn access_of(mode: AccessMode) -> (&'static str, IconName) {
    match mode {
        AccessMode::Supervised => ("Supervised", IconName::LockSimple),
        AccessMode::AutoAcceptEdits => ("Auto-accept edits", IconName::NotePencil),
        AccessMode::Auto => ("Auto", IconName::Robot),
        AccessMode::FullAccess => ("Full access", IconName::LockOpen),
    }
}

/// What a message shows, in order, with each run of tool calls folded into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Block<'a> {
    /// Text, as markdown.
    Text(&'a str),
    /// Tool calls one after another: how many, and the last one's summary.
    Tools { count: usize, last: &'a str },
    /// An approval the agent asked for.
    Approval(&'a str),
    /// An error the turn ended with.
    Error(&'a str),
}

/// The blocks `parts` show. Tool calls in a row fold into one block; reasoning and plans are not
/// shown, so a tool call on each side of one still folds into the same block.
fn blocks(parts: &[Part]) -> Vec<Block<'_>> {
    let mut out: Vec<Block<'_>> = Vec::new();
    for part in parts {
        let block = match part {
            Part::Text { text } => Block::Text(text),
            Part::Tool { summary, .. } => {
                if let Some(Block::Tools { count, last }) = out.last_mut() {
                    *count += 1;
                    *last = summary;
                    continue;
                }
                Block::Tools {
                    count: 1,
                    last: summary,
                }
            }
            Part::Approval { title, .. } => Block::Approval(title),
            Part::Error { text } => Block::Error(text),
            Part::Reasoning { .. } | Part::Plan { .. } => continue,
        };
        out.push(block);
    }
    out
}

/// A quote: a thin bar in `bar` down the left, a quiet heading, and a line under it.
fn quote(heading: String, body: impl IntoElement, bar: Hsla, t: &Theme) -> Div {
    h_flex()
        .items_stretch()
        .min_w_0()
        .gap_3()
        .child(div().flex_none().w(px(2.)).rounded_full().bg(bar))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .py_0p5()
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(heading),
                )
                .child(body),
        )
}

/// A run of tool calls: a quote with the count and the last call in mono.
fn tools(n: usize, last: &str, t: &Theme) -> Div {
    quote(
        format!("Ran {}", count(n, "tool", "tools")),
        div()
            .truncate()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(last.to_string()),
        t.border_strong,
        t,
    )
}

/// One message: its text as markdown, a quote for each run of tool calls, and any approval or
/// error.
fn message(message: &Message, t: &Theme) -> impl IntoElement + use<> {
    let lines = blocks(&message.parts)
        .into_iter()
        .enumerate()
        .map(|(i, block)| match block {
            Block::Text(text) => div().text_color(t.text).child(markdown(
                without_image_markdown(text),
                format!("message.text:{}:{i}", message.id),
            )),
            Block::Tools { count, last } => tools(count, last, t),
            Block::Approval(title) => quote(
                "Waiting for approval".to_string(),
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text)
                    .child(title.to_string()),
                t.warning,
                t,
            ),
            Block::Error(text) => quote(
                "Error".to_string(),
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(text.to_string()),
                t.danger,
                t,
            ),
        })
        .collect::<Vec<_>>();
    // The person's messages sit in a pill at the right; the agent's fill the row, unboxed.
    let (alignment, variant) = match message.role {
        Role::User => (MessageAlignment::End, BubbleVariant::Muted),
        Role::Assistant => (MessageAlignment::Start, BubbleVariant::Ghost),
    };
    let content = BubbleContent::new()
        .flex()
        .flex_col()
        .gap_3()
        .when(variant == BubbleVariant::Muted, |c| {
            c.px_4().py_2p5().rounded(px(20.)).bg(t.bubble)
        })
        .when(variant == BubbleVariant::Ghost, |c| c.px_0().py_0())
        .border_0()
        // The window's own text size, which the kit's surface would make smaller.
        .text_base();
    div()
        .id(SharedString::from(format!(
            "message.content:{}",
            message.id
        )))
        .flex()
        .child(
            Bubble::new()
                .alignment(alignment)
                .with_variant(variant)
                .content(content)
                .children(lines),
        )
}

#[cfg(test)]
mod tests {
    use super::{Block, access_of, blocks, changed, message};
    use patchwork_protocol::chats::AccessMode;
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{
        AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _,
        Pixels, Point, Render, Styled as _, TestAppContext, Window, WindowBounds, WindowOptions,
        div, px, size,
    };
    use patchwork_design_theme::Theme;
    use patchwork_protocol::messages::{Message, MessageStatus, Part, Role, ToolStatus};

    fn tool(summary: &str) -> Part {
        Part::Tool {
            id: summary.into(),
            name: "Bash".into(),
            summary: summary.into(),
            status: ToolStatus::Done,
            output: String::new(),
        }
    }

    fn text(text: &str) -> Part {
        Part::Text { text: text.into() }
    }

    #[test]
    fn tool_calls_in_a_row_fold_into_one_with_the_last_call() {
        let parts = [text("a"), tool("ls"), tool("cargo test"), text("b")];
        assert_eq!(
            blocks(&parts),
            [
                Block::Text("a"),
                Block::Tools {
                    count: 2,
                    last: "cargo test"
                },
                Block::Text("b"),
            ]
        );
    }

    #[test]
    fn text_between_tool_calls_keeps_them_apart() {
        let parts = [tool("ls"), text("found it"), tool("cat x")];
        assert_eq!(
            blocks(&parts),
            [
                Block::Tools {
                    count: 1,
                    last: "ls"
                },
                Block::Text("found it"),
                Block::Tools {
                    count: 1,
                    last: "cat x"
                },
            ]
        );
    }

    #[test]
    fn reasoning_between_tool_calls_is_hidden_and_does_not_split_them() {
        let parts = [
            tool("ls"),
            Part::Reasoning { text: "hmm".into() },
            tool("cat x"),
        ];
        assert_eq!(
            blocks(&parts),
            [Block::Tools {
                count: 2,
                last: "cat x"
            }]
        );
    }

    fn sent(role: Role, text: &str) -> Message {
        Message {
            id: "m".into(),
            chat_id: "c".into(),
            role,
            parts: vec![Part::Text { text: text.into() }],
            status: MessageStatus::Complete,
            files: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
        }
    }

    /// One message in a row 400px wide.
    struct Row(Message);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(400.)).flex().flex_col().child(
                div()
                    .id("row")
                    .test_support()
                    .child(message(&self.0, &Theme::dark())),
            )
        }
    }

    /// The row's bounds and the bounds of the text drawn in it, for a message from `role`.
    fn drawn(cx: &mut TestAppContext, role: Role) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let window = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(300.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, move |_, cx| cx.new(|_| Row(sent(role, "hi"))))
                .expect("a test window")
                .0
        });
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let text = gpui::base::test_support::texts(window)
                .iter()
                .map(gpui::base::test_support::TextSnapshot::bounds)
                .reduce(|a, b| a.union(&b))
                .expect("the message's text is drawn");
            (window.find("row").bounds(), text)
        })
        .expect("the window draws")
    }

    #[gpui::test]
    fn the_persons_message_sits_at_the_right(cx: &mut TestAppContext) {
        let (row, text) = drawn(cx, Role::User);
        assert!(text.left() > row.center().x, "text at {text:?} in {row:?}");
    }

    #[gpui::test]
    fn the_agents_message_starts_at_the_left(cx: &mut TestAppContext) {
        let (row, text) = drawn(cx, Role::Assistant);
        assert!(text.left() < row.center().x, "text at {text:?} in {row:?}");
    }

    #[test]
    fn only_rows_from_the_first_change_are_laid_out_again() {
        assert_eq!(changed(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(changed(&[1, 2, 3], &[1, 2, 4]), Some((2..3, 1)));
        assert_eq!(changed(&[1, 2], &[1, 2, 3, 4]), Some((2..2, 2)));
        assert_eq!(changed(&[1, 2, 3], &[1, 2]), Some((2..3, 0)));
        assert_eq!(changed(&[], &[1]), Some((0..0, 1)));
    }

    #[test]
    fn the_access_mode_reads_as_the_desktop_names_it() {
        assert_eq!(access_of(AccessMode::Supervised).0, "Supervised");
        assert_eq!(access_of(AccessMode::FullAccess).0, "Full access");
    }
}
