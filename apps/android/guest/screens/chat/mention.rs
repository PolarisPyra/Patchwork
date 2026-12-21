//! Other chats mentioned in the composer with the chats sigil: the chats offered for the word
//! being typed, and the handoff brief each mentioned chat is sent as.
//!
//! Picking a chat asks the Patchwork on the computer for its brief at once. A row above the
//! composer shows it being written, then the brief, or why it could not be written, with Retry.
//! A send waits until every brief is written and then goes out by itself.

use std::cmp::Reverse;

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, HandoffState, Session};
use patchwork_domain::composer::chat_context_filename;
use patchwork_ui::chat::sigils::{
    SigilKind, Sigils, chat_token, inserted, named_chats, referenced_chats,
};
use patchwork_ui::text::display_title;
use patchwork_ui::{fs_md, fs_sm, radius_lg, theme};
use crate::shared::{Haptic, TOUCH, compat, haptic};
use patchwork_protocol::chats::{Chat, ChatMention};

use crate::screens::chat::{State, gate};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, color, icon, row, scroll, text};

/// The most chats offered at once.
const SHOWN: usize = 30;
/// How many rows the offer shows before it scrolls.
const ROWS_IN_VIEW: f32 = 4.5;
/// The widest a chat's project name runs in the offer, in dp.
const PROJECT_MAX: f32 = 120.0;
/// How many lines of a brief show until it is opened.
const BRIEF_LINES: i64 = 4;
/// The tallest an opened brief grows before it scrolls, in dp.
const BRIEF_MOST: f32 = 320.0;

/// A chat offered for the word being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Offered {
    id: String,
    title: String,
    project: String,
}

/// The sigil that mentions a chat.
fn sigil(cx: &App) -> char {
    cx.try_global::<Sigils>()
        .map_or('#', |s| s.of(SigilKind::Chats))
}

/// Where the mention being typed at the end of `text` starts, and the chats it could be.
fn offered(text: &str, cx: &App) -> Option<(usize, Vec<Offered>)> {
    let (start, query) = chat_token(text, sigil(cx))?;
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let mut chats: Vec<&Chat> = session
        .chats
        .list
        .iter()
        .filter(|c| c.archived_at.is_none() && Some(c.id.as_str()) != open)
        .filter(|c| c.title.to_lowercase().contains(&query))
        .collect();
    chats.sort_by_key(|c| Reverse(c.updated_at));
    let chats: Vec<Offered> = chats
        .into_iter()
        .take(SHOWN)
        .map(|c| Offered {
            id: c.id.clone(),
            title: display_title(c.title.trim()),
            project: c
                .project_id
                .as_deref()
                .and_then(|id| session.projects.find(id))
                .map_or_else(|| "No project".to_string(), |p| p.name.clone()),
        })
        .collect();
    (!chats.is_empty()).then_some((start, chats))
}

/// The chats the mention being typed could be, over the composer; `None` when no mention is
/// being typed.
pub(super) fn menu(shell: &Shell, cx: &App) -> Option<Element> {
    let t = theme(cx);
    let (start, chats) = offered(&shell.screens.chat.draft, cx)?;
    let mut rows = col().pad(4.0);
    for (ix, chat) in chats.into_iter().enumerate() {
        let Offered { id, title, project } = chat;
        let name = title.clone();
        let label = format!("Mention {title}, {project}");
        rows = rows.with_child(
            row()
                .with_key(format!("mention-{ix}"))
                .h(TOUCH)
                .pad_h(12.0)
                .gap(8.0)
                .radius(radius_lg())
                .press(t.bg_hover)
                .label(&label)
                .with_child(
                    text(format!("# {title}"))
                        .size(fs_md())
                        .fg(t.text)
                        .lines(1)
                        .grow(1.0),
                )
                .with_child(
                    text(project)
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .max_w(PROJECT_MAX),
                )
                .tap(move |shell, cx| {
                    haptic(Haptic::VirtualKey, cx);
                    pick_chat(shell, start, id.clone(), &name, cx);
                }),
        );
    }
    Some(
        scroll()
            .with_key("mentions")
            .prop("grow", 0.0_f32)
            .max_h(TOUCH * ROWS_IN_VIEW)
            .bg(t.bg_panel)
            .radius(radius_lg())
            .clip()
            .with_child(rows),
    )
}

/// `text` with the mention from byte `start` on put in place by chat title `title`.
fn mentioned(text: &str, start: usize, title: &str) -> (String, String) {
    let before = text.get(..start).unwrap_or(text);
    let name = format!("# {title}");
    (format!("{before}{name} "), name)
}

/// Puts chat `id`, titled `title`, in place of the mention typed from byte `start` on, and asks
/// for its brief.
fn pick_chat(shell: &mut Shell, start: usize, id: String, title: &str, cx: &mut Cx<'_>) {
    if !gate(shell, "bring chats into a message", Features::HANDOFFS, cx) {
        return;
    }
    let state = &mut shell.screens.chat;
    let (next, name) = mentioned(&state.draft, start, title);
    state.draft = next;
    state.seq += 1;
    state.picked_chats.retain(|(n, _)| *n != name);
    state.picked_chats.push((name, id.clone()));
    super::share_draft(state, cx);
    Session::load_handoff(id, cx);
    shell.refresh();
}

/// Takes in the chats an edit of the draft from `before` put in whole, such as a pasted
/// `# Title`, as if each had been picked, and asks for their briefs.
///
/// A computer whose Patchwork writes no briefs leaves the text as it is, with no notice: the
/// person did not ask to bring the chat in, only pasted its name.
pub(super) fn adopt_inserted(state: &mut State, before: &str, cx: &mut Cx<'_>) {
    let within = inserted(before, &state.draft);
    if !state.draft[within.clone()].contains('#')
        || compat::check("bring chats into a message", Features::HANDOFFS, cx).is_some()
    {
        return;
    }
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let chats: Vec<(String, String)> = session
        .chats
        .list
        .iter()
        .filter(|c| c.archived_at.is_none() && Some(c.id.as_str()) != open)
        .map(|c| (c.id.clone(), display_title(c.title.trim())))
        .collect();
    let mut asked = Vec::new();
    for (name, id) in named_chats(&state.draft, &within, &chats) {
        if state
            .picked_chats
            .iter()
            .any(|(n, i)| *n == name && *i == id)
        {
            continue;
        }
        state.picked_chats.retain(|(n, _)| *n != name);
        state.picked_chats.push((name, id.clone()));
        asked.push(id);
    }
    for id in asked {
        Session::load_handoff(id, cx);
    }
}

/// The chats the draft brings in, by the name written for each, as the computer keeps them.
pub(super) fn draft_mentions(state: &State) -> Vec<ChatMention> {
    state
        .picked_chats
        .iter()
        .filter(|picked| !referenced_chats(&state.draft, std::slice::from_ref(*picked)).is_empty())
        .map(|(name, chat_id)| ChatMention {
            name: name.clone(),
            chat_id: chat_id.clone(),
        })
        .collect()
}

/// Takes in the chats a draft from the computer brings in, and asks for each brief not yet
/// asked for, so the rows above the composer show them.
pub(super) fn adopt_mentions(state: &mut State, mentions: &[ChatMention], cx: &mut App) {
    for mention in mentions {
        state.picked_chats.retain(|(name, _)| *name != mention.name);
        state
            .picked_chats
            .push((mention.name.clone(), mention.chat_id.clone()));
    }
    for id in referenced_chats(&state.draft, &state.picked_chats) {
        if Session::get(cx).handoffs.get(&id).is_none() {
            Session::load_handoff(id, cx);
        }
    }
}

/// The ids and titles of the chats the draft brings in.
fn brought(shell: &Shell) -> Vec<(String, String)> {
    let state = &shell.screens.chat;
    referenced_chats(&state.draft, &state.picked_chats)
        .into_iter()
        .filter_map(|id| {
            let (name, _) = state.picked_chats.iter().find(|(_, i)| *i == id)?;
            Some((id, name.trim_start_matches('#').trim().to_string()))
        })
        .collect()
}

/// Whether the send must wait. It asks for each brief the draft needs that was not asked for,
/// and waits while one is being written; a failed brief keeps the message back and says why.
pub(super) fn hold(shell: &mut Shell, cx: &mut Cx<'_>) -> bool {
    let chats = brought(shell);
    if chats.is_empty() {
        shell.screens.chat.handoff_held = false;
        return false;
    }
    if !gate(shell, "bring chats into a message", Features::HANDOFFS, cx) {
        shell.screens.chat.handoff_held = false;
        return true;
    }
    // A send the user starts checks its briefs afresh; one going out after waiting keeps the
    // checks made while it waited.
    if !shell.screens.chat.handoff_held {
        Session::forget_handoff_checks(cx);
    }
    for (id, _) in &chats {
        if Session::get(cx).handoffs.get(id).is_none() {
            Session::load_handoff(id.clone(), cx);
        }
    }
    let mut waiting = false;
    let mut check = Vec::new();
    for (id, title) in &chats {
        let handoffs = &Session::get(cx).handoffs;
        match handoffs.get(id) {
            Some(HandoffState::Failed(cause)) => {
                let cause = cause.clone();
                shell.screens.chat.handoff_held = false;
                Session::forget_handoff_checks(cx);
                shell.toast(format!("No handoff from {title}: {cause}"), None, cx);
                shell.refresh();
                return true;
            }
            Some(HandoffState::Writing { .. }) | None => waiting = true,
            // A brief written a while ago may no longer hold, so it is checked before it goes.
            Some(HandoffState::Ready(_)) if !handoffs.is_checked(id) => {
                check.push(id.clone());
                waiting = true;
            }
            Some(HandoffState::Ready(_)) => {}
        }
    }
    for id in check {
        Session::check_handoff(id, cx);
    }
    shell.screens.chat.handoff_held = waiting;
    if waiting {
        shell.refresh();
    }
    waiting
}

/// Sends a message that waited once every brief it brings in is written, or gives it back
/// when one failed.
pub(super) fn resume_held(shell: &mut Shell, cx: &mut Cx<'_>) {
    if !shell.screens.chat.handoff_held {
        return;
    }
    let chats = brought(shell);
    let session = Session::get(cx);
    let failed = chats
        .iter()
        .any(|(id, _)| matches!(session.handoffs.get(id), Some(HandoffState::Failed(_))));
    let pending = chats.iter().any(|(id, _)| {
        session.handoffs.is_checking(id)
            || matches!(
                session.handoffs.get(id),
                Some(HandoffState::Writing { .. }) | None
            )
    });
    if pending && !failed {
        return;
    }
    // A failed brief is told by its row and by the toast the next send gives.
    if failed {
        shell.screens.chat.handoff_held = false;
        shell.refresh();
        return;
    }
    // Still held, so the send keeps the checks made while it waited.
    super::composer::send::send(shell, cx);
}

/// A row per chat the draft brings in, over the composer: its brief being written, written, or
/// why it could not be; `None` when the draft brings in none.
pub(super) fn previews(shell: &Shell, cx: &App) -> Option<Element> {
    let t = theme(cx);
    let chats = brought(shell);
    if chats.is_empty() {
        return None;
    }
    let session = Session::get(cx);
    let mut rows = col().with_key("handoffs").pad(12.0).gap(12.0);
    for (id, title) in chats {
        let Some(state) = session.handoffs.get(&id) else {
            continue;
        };
        let remove = {
            let id = id.clone();
            row()
                .with_key(format!("handoff-remove-{id}"))
                .w(TOUCH)
                .h(TOUCH)
                .justify("center")
                .radius(TOUCH / 2.0)
                .press(t.bg_hover)
                .label("Take this chat out")
                .with_child(icon("x", 16.0, t.text_muted))
                .tap(move |shell, cx| drop_chat(shell, &id, cx))
        };
        let head = |words: String, fg| {
            row()
                .align("center")
                .gap(8.0)
                .with_child(text(words).size(fs_md()).fg(fg).lines(1).grow(1.0))
        };
        let section = match state {
            HandoffState::Writing { since } => col()
                .gap(4.0)
                .label(&format!("Generating handoff from {title}"))
                .with_child(
                    row()
                        .align("center")
                        .gap(8.0)
                        .with_child(
                            text(format!("Generating handoff from {title}"))
                                .size(fs_md())
                                .fg(t.text_muted)
                                .prop("shimmer", true)
                                .prop("shimmer_highlight", color(t.text))
                                .prop("shimmer_fallback", color(t.accent_text))
                                .lines(1)
                                .grow(1.0),
                        )
                        .with_child(
                            text(format!("{}s", since.elapsed().as_secs()))
                                .size(fs_sm())
                                .fg(t.text_subtle),
                        )
                        .with_child(remove),
                ),
            HandoffState::Failed(cause) => {
                let retry = {
                    let id = id.clone();
                    row()
                        .with_key(format!("handoff-retry-{id}"))
                        .h(TOUCH)
                        .pad_h(12.0)
                        .align("center")
                        .radius(radius_lg())
                        .bg(t.bg_selected_muted)
                        .press(t.bg_hover)
                        .label("Retry")
                        .with_child(text("Retry").size(fs_md()).fg(t.text))
                        .tap(move |shell, cx| {
                            haptic(Haptic::VirtualKey, cx);
                            Session::load_handoff(id.clone(), cx);
                            shell.refresh();
                        })
                };
                col()
                    .gap(4.0)
                    .with_child(head(format!("No handoff from {title}"), t.text).with_child(remove))
                    .with_child(text(cause.clone()).size(fs_sm()).fg(t.danger))
                    .with_child(row().justify("end").with_child(retry))
            }
            HandoffState::Ready(handoff) => {
                let key = format!("handoff:{id}");
                let opened = shell.screens.chat.open.contains(&key);
                let tokens = handoff.text(&handoff.body).len().div_ceil(4);
                let body = text(handoff.body.clone()).size(fs_sm()).fg(t.text_muted);
                let body = if opened {
                    scroll()
                        .with_key(format!("handoff-body-{id}"))
                        .prop("grow", 0.0_f32)
                        .max_h(BRIEF_MOST)
                        .with_child(body)
                } else {
                    body.lines(BRIEF_LINES)
                };
                col()
                    .gap(4.0)
                    .with_child(
                        head(format!("Handoff from {title}"), t.text)
                            .with_child(
                                text(format!("{} · ~{tokens} tokens", handoff.writer))
                                    .size(fs_sm())
                                    .fg(t.text_muted)
                                    .lines(1),
                            )
                            .with_child(remove),
                    )
                    .with_child(
                        col()
                            .with_key(format!("handoff-open-{id}"))
                            .label(if opened { "Show less" } else { "Show all" })
                            .tap(move |shell, _| {
                                let open = &mut shell.screens.chat.open;
                                if !open.remove(&key) {
                                    open.insert(key.clone());
                                }
                                shell.refresh();
                            })
                            .with_child(body),
                    )
            }
        };
        rows = rows.with_child(section.with_key(format!("handoff-{id}")));
    }
    Some(rows.bg(t.bg_panel).radius(radius_lg()))
}

/// Takes chat `id` out of the draft.
fn drop_chat(shell: &mut Shell, id: &str, cx: &mut Cx<'_>) {
    let state = &mut shell.screens.chat;
    let names: Vec<String> = state
        .picked_chats
        .iter()
        .filter(|(_, i)| i == id)
        .map(|(n, _)| n.clone())
        .collect();
    state.picked_chats.retain(|(_, i)| i != id);
    for name in &names {
        state.draft = state
            .draft
            .replace(&format!("{name} "), "")
            .replace(name.as_str(), "");
    }
    state.seq += 1;
    super::share_draft(state, cx);
    shell.refresh();
}

/// The brief of each chat `text` mentions, as a file to send along. The send waited for every
/// brief to be written, so each is ready; the row shows what is sent.
pub(super) fn chat_context(
    text: &str,
    picked: &[(String, String)],
    cx: &App,
) -> Vec<(String, Vec<u8>)> {
    let session = Session::get(cx);
    referenced_chats(text, picked)
        .into_iter()
        .filter_map(|id| {
            let chat = session.chats.find(&id)?;
            let Some(HandoffState::Ready(handoff)) = session.handoffs.get(&id) else {
                return None;
            };
            Some((context_name(chat), handoff.text(&handoff.body).into_bytes()))
        })
        .collect()
}

/// The name of the file chat `chat` is sent along as.
pub(super) fn context_name(chat: &Chat) -> String {
    chat_context_filename(&display_title(chat.title.trim()))
}
