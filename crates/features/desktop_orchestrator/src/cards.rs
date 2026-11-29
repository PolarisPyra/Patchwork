//! The cards under the pill: one for each request, with the chat that has it, how that chat
//! stands, and the line its agent last wrote. A request split across projects has a row for each
//! of its chats.

// Rust guideline compliant 2026-11-28

use gpui::component::Sizable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::component::tooltip::Tooltip;
use patchwork_design_icons::Spinner;
use std::sync::Arc;

use gpui::{AnyElement, Div, Hsla, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::projects::Project;
use patchwork_model::chats::{Standing, Chat};

use super::layout::{alarm, glass, ink, warm};
use super::requests::{Orchestrator, Outcome, Request};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, fs_xs, radius, radius_lg};
use patchwork_design_text::display_title;
use patchwork_design_icons::icon;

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
    [Standing::Waiting, Standing::Working, Standing::Failed]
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
                    .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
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
                    patchwork_design_theme::button(row_id)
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
                    patchwork_design_theme::button(("orchestrator-child", request.id * 64 + index))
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
}
