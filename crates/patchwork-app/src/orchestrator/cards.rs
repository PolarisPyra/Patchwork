//! The cards under the pill: one for each request, with the chat that has it, how that chat
//! stands, and the line its agent last wrote. A request split across projects has a row for each
//! of its chats.

use patchwork_ui::text_tooltip;
use gpui::component::Sizable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::icons::Spinner;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Arc;

use gpui::{AnyElement, Div, Hsla, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::projects::Project;
use patchwork_domain::chats::{Standing, Chat};

use super::layout::{alarm, glass, ink, warm};
use super::requests::{Orchestrator, Outcome, Request};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, fs_xs, radius, radius_lg};
use patchwork_ui::text::display_title;
use patchwork_ui::icons::icon;

/// A chat as a card shows it.
struct Row {
    id: String,
    /// Its title, then its project when it has one.
    name: String,
    standing: Standing,
    line: Option<String>,
}

impl Row {
    fn read(chat: &Chat, projects: &[Project]) -> Self {
        let project = chat
            .project_id
            .as_ref()
            .and_then(|id| projects.iter().find(|p| &p.id == id));
        let title = display_title(&chat.title);
        Self {
            id: chat.id.clone(),
            name: project.map_or_else(|| title.clone(), |p| format!("{title} · {}", p.name)),
            standing: chat.standing(),
            line: chat.latest_line(),
        }
    }
}

/// How a chat stands, in words.
fn word(standing: Standing) -> &'static str {
    match standing {
        Standing::Working => "working",
        Standing::Waiting => "waiting on you",
        Standing::Done => "done",
        Standing::Failed => "failed",
    }
}

/// How a chat stands, as a mark at the start of its row.
fn mark(standing: Standing) -> AnyElement {
    let glyph = |name: IconName, color: Hsla| {
        div()
            .flex_none()
            .text_color(color)
            .child(icon(name, 14.))
            .into_any_element()
    };
    match standing {
        Standing::Working => Spinner::new()
            .with_size(gpui::px(14.))
            .color(ink(0.8))
            .into_any_element(),
        Standing::Waiting => glyph(IconName::CircleFill, warm()),
        Standing::Done => glyph(IconName::Check, ink(0.5)),
        Standing::Failed => glyph(IconName::Warning, alarm()),
    }
}

/// How the chats of one request stand together: waiting on the person before anything else.
fn together(chats: &[Row]) -> Standing {
    [Standing::Waiting, Standing::Failed, Standing::Working]
        .into_iter()
        .find(|standing| chats.iter().any(|chat| chat.standing == *standing))
        .unwrap_or(Standing::Done)
}

/// The look every card shares.
fn plate<E: Styled>(card: E) -> E {
    card.min_h_9()
        .flex_none()
        .flex()
        .flex_col()
        // A button centers what it holds; a card's lines fill it from the left.
        .items_start()
        .justify_center()
        .w_full()
        .overflow_hidden()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(px(radius_lg()))
        .border_1()
        .border_color(ink(0.06))
        .bg(glass(0.5))
        .text_size(px(fs_sm()))
}

/// A card's first line: a mark (unless the card holds it beside its lines), what was asked, and a
/// note at its end.
fn line(mark: Option<AnyElement>, text: SharedString, note: Option<(SharedString, Hsla)>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2p5()
        .children(mark)
        .child(div().flex_1().min_w_0().truncate().child(text))
        .children(note.map(|(note, color)| {
            div()
                .flex_none()
                .max_w(px(260.))
                .truncate()
                .text_color(color)
                .child(note)
        }))
}

/// The line an agent last wrote, under what it was asked and beside the card's mark. An agent at
/// work has a line that comes and goes between its steps, so its room is `held` while there is
/// none: the card keeps its height.
fn latest(text: Option<String>, held: bool) -> Option<Div> {
    // A no-break space is one line high, where an empty line would have no height.
    let text = text.or_else(|| held.then(|| "\u{a0}".to_string()));
    text.map(|text| {
        div()
            .w_full()
            .min_w_0()
            .truncate()
            .text_size(px(fs_xs()))
            .text_color(ink(0.65))
            .child(text)
    })
}

impl Orchestrator {
    /// One request's card. A card with a chat opens it on the Chats page.
    pub(super) fn card(
        &self,
        request: &Request,
        chats: &[Arc<Chat>],
        projects: &[Project],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row_id = ("orchestrator-request", request.id);
        let text = request.text.clone();
        let chats: Vec<Row> = match &request.outcome {
            Outcome::Routing => {
                return plate(div().id(row_id))
                    .role(Role::Status)
                    .aria_label(format!("Routing: {text}"))
                    .child(line(
                        Some(
                            Spinner::new()
                                .with_size(gpui::px(14.))
                                .color(ink(0.8))
                                .into_any_element(),
                        ),
                        text,
                        None,
                    ))
                    .into_any_element();
            }
            Outcome::Failed(error) => {
                let note = (error.clone(), alarm());
                // The note is cut to fit the card; the whole error reads on hover.
                let full = error.clone();
                return plate(div().id(row_id))
                    .tooltip(text_tooltip(full))
                    .role(Role::Alert)
                    .aria_label(format!("Failed, {error}: {text}"))
                    .child(line(Some(mark(Standing::Failed)), text, Some(note)))
                    .into_any_element();
            }
            Outcome::Routed(to) => to
                .chat_ids
                .iter()
                .filter_map(|id| chats.iter().find(|t| &t.id == id))
                .map(|chat| Row::read(chat, projects))
                .collect(),
        };
        match chats.as_slice() {
            [] => plate(div().id(row_id))
                .role(Role::ListItem)
                .aria_label(format!("Chat deleted: {text}"))
                // Not Done's check: the chat is gone, not finished.
                .child(line(
                    Some(
                        div()
                            .flex_none()
                            .text_color(ink(0.5))
                            .child(icon(IconName::Trash, 14.))
                            .into_any_element(),
                    ),
                    text,
                    None,
                ))
                .into_any_element(),
            [chat] => {
                let state = word(chat.standing);
                let label = format!("{}, {state}: {text}. Open the chat", chat.name);
                let note = (SharedString::from(chat.name.clone()), ink(0.6));
                plate(
                    patchwork_ui::button(row_id)
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(ink(0.9))
                                .hover(glass(0.72))
                                .active(glass(0.72)),
                        )
                        .accessibility_label(label),
                )
                .h_auto()
                .child(
                    div()
                        .size_full()
                        // The mark sits beside both lines, centered on the card.
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .text_size(px(fs_sm()))
                        .child(mark(chat.standing))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(line(None, text, Some(note)))
                                .children(latest(
                                    chat.line.clone(),
                                    matches!(chat.standing, Standing::Working | Standing::Waiting),
                                )),
                        ),
                )
                .on_click(cx.listener({
                    let id = chat.id.clone();
                    move |this, _: &gpui::ClickEvent, _, cx| this.open(&id, cx)
                }))
                .into_any_element()
            }
            chats => {
                let all = together(chats);
                let count = SharedString::from(format!("{} chats", chats.len()));
                let label = format!("{count}, {}: {text}", word(all));
                let rows = chats.iter().enumerate().map(|(index, chat)| {
                    let label = format!("{}, {}. Open the chat", chat.name, word(chat.standing));
                    let said = chat.line.clone().map(|line| (line.into(), ink(0.5)));
                    patchwork_ui::button(("orchestrator-child", request.id * 64 + index))
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(ink(0.75))
                                .hover(ink(0.06))
                                .active(ink(0.06)),
                        )
                        .accessibility_label(label)
                        .w_full()
                        .h_auto()
                        .pl_6()
                        .pr_0()
                        .py_0p5()
                        .rounded(px(radius()))
                        .text_color(ink(0.75))
                        .child(
                            line(Some(mark(chat.standing)), chat.name.clone().into(), said)
                                .text_size(px(fs_xs())),
                        )
                        .on_click(cx.listener({
                            let id = chat.id.clone();
                            move |this, _: &gpui::ClickEvent, _, cx| this.open(&id, cx)
                        }))
                });
                plate(div().id(row_id))
                    .role(Role::Group)
                    .aria_label(label)
                    .child(line(Some(mark(all)), text, Some((count, ink(0.6)))))
                    .children(rows)
                    .into_any_element()
            }
        }
    }

    pub(super) fn command_center_sections(
        &self,
        chats: &[Arc<Chat>],
        projects: &[Project],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut active: Vec<(Reverse<u64>, &Chat)> = chats
            .iter()
            .filter(|c| c.archived_at.is_none() && c.parent.is_none())
            .map(|c| {
                let at = c
                    .messages
                    .last()
                    .map_or(c.created_at, |m| m.finished_at.unwrap_or(m.created_at));
                (Reverse(at), c.as_ref())
            })
            .collect();
        active.sort_by_key(|(at, _)| *at);

        let mut out = Vec::new();
        if self.sections.attention {
            let attention: Vec<&Chat> = active
                .iter()
                .map(|(_, c)| *c)
                .filter(|c| matches!(c.standing(), Standing::Waiting | Standing::Failed))
                .take(4)
                .collect();
            if let Some(el) = self.overview_group(
                "orchestrator-attention",
                "Needs attention",
                &attention,
                projects,
                cx,
            ) {
                out.push(el);
            }
        }
        if self.sections.running {
            let running: Vec<&Chat> = active
                .iter()
                .map(|(_, c)| *c)
                .filter(|c| c.standing() == Standing::Working)
                .take(4)
                .collect();
            if let Some(el) =
                self.overview_group("orchestrator-running", "Running", &running, projects, cx)
            {
                out.push(el);
            }
        }
        if self.sections.recent {
            let recent: Vec<&Chat> = active
                .iter()
                .map(|(_, c)| *c)
                .filter(|c| c.standing() == Standing::Done)
                .take(4)
                .collect();
            if let Some(el) =
                self.overview_group("orchestrator-recent", "Recent", &recent, projects, cx)
            {
                out.push(el);
            }
        }
        out
    }

    fn overview_group(
        &self,
        id: &'static str,
        heading: &'static str,
        chats: &[&Chat],
        projects: &[Project],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if chats.is_empty() {
            return None;
        }
        let rows: Vec<AnyElement> = chats
            .iter()
            .enumerate()
            .map(|(ix, chat)| {
                let row = Row::read(chat, projects);
                let state = word(row.standing);
                let label = format!("{}, {state}. Open the chat", row.name);
                let note = (SharedString::new_static(state), ink(0.6));
                plate(
                    patchwork_ui::button((id, ix))
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(ink(0.9))
                                .hover(glass(0.72))
                                .active(glass(0.72)),
                        )
                        .accessibility_label(label),
                )
                .h_auto()
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .text_size(px(fs_sm()))
                        .child(mark(row.standing))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(line(None, row.name.into(), Some(note)))
                                .children(latest(row.line, false)),
                        ),
                )
                .on_click(cx.listener({
                    let chat_id = row.id;
                    move |this, _: &gpui::ClickEvent, _, cx| this.open(&chat_id, cx)
                }))
                .into_any_element()
            })
            .collect();
        Some(
            div()
                .id(id)
                .role(Role::List)
                .aria_label(heading)
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .pb_2()
                .child(
                    div()
                        .px_1()
                        .pb_0p5()
                        .text_size(px(fs_xs()))
                        .text_color(ink(0.6))
                        .child(format!("{heading} ({})", chats.len())),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    pub(super) fn review_inbox(
        &self,
        chats: &[Arc<Chat>],
        projects: &[Project],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut ready: Vec<(bool, Reverse<u64>, &Chat, usize)> = chats
            .iter()
            .filter(|c| c.archived_at.is_none() && c.parent.is_none())
            .filter(|c| c.standing() == Standing::Done)
            .filter_map(|c| {
                let unique_files: HashSet<&str> = c
                    .messages
                    .iter()
                    .flat_map(|m| m.files.iter().map(String::as_str))
                    .collect();
                if unique_files.is_empty() {
                    return None;
                }
                let latest_at = c
                    .messages
                    .last()
                    .map_or(c.created_at, |m| m.finished_at.unwrap_or(m.created_at));
                Some((
                    !c.unread,
                    Reverse(latest_at),
                    c.as_ref(),
                    unique_files.len(),
                ))
            })
            .collect();
        if ready.is_empty() {
            return None;
        }
        ready.sort_by_key(|(read, at, _, _)| (*read, *at));
        let total = ready.len();
        let cards: Vec<AnyElement> = ready
            .into_iter()
            .take(6)
            .enumerate()
            .map(|(ix, (_, _, chat, file_count))| {
                let row = Row::read(chat, projects);
                let count_text = if file_count == 1 {
                    "1 file changed".to_string()
                } else {
                    format!("{file_count} files changed")
                };
                let label = format!("{}, {count_text}. Open to review", row.name);
                let note = (SharedString::from(count_text), ink(0.6));
                plate(
                    patchwork_ui::button(("orchestrator-review", ix))
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(ink(0.9))
                                .hover(glass(0.72))
                                .active(glass(0.72)),
                        )
                        .accessibility_label(label),
                )
                .h_auto()
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2p5()
                        .text_size(px(fs_sm()))
                        .child(mark(Standing::Done))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(line(None, row.name.into(), Some(note)))
                                .children(latest(row.line, false)),
                        ),
                )
                .on_click(cx.listener({
                    let id = row.id;
                    move |this, _: &gpui::ClickEvent, _, cx| this.open(&id, cx)
                }))
                .into_any_element()
            })
            .collect();
        Some(
            div()
                .id("orchestrator-review-inbox")
                .role(Role::List)
                .aria_label("Ready for review")
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .pb_2()
                .child(
                    div()
                        .px_1()
                        .pb_0p5()
                        .text_size(px(fs_xs()))
                        .text_color(ink(0.6))
                        .child(format!("Ready for review ({total})")),
                )
                .children(cards)
                .into_any_element(),
        )
    }
}
