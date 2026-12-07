//! The composer at the foot of the chat: what the agent is doing and its plan, the messages
//! waiting their turn, the files picked, the field, and its buttons.

// Rust guideline compliant 2026-10-09

use gpui::{App, Hsla};
use loom_core::{Element, ElementKind};
use patchwork_client::{Features, Session};
use patchwork_design_theme::text::full_elapsed;
use patchwork_design_theme::{fs_lg, fs_sm, fs_xs, radius_sm, theme};
use patchwork_mobile::shared::time::now_ms;
use patchwork_mobile::shared::{Haptic, TOUCH, count, haptic, model_name};
use patchwork_model::provider::Logo;
use patchwork_protocol::messages::{
    ApprovalState, Message, MessageStatus, Part, PlanStep, PlanStepStatus, Role, ToolStatus,
};

use super::messages::{is_image_name, single_line, tool_label};
use super::chips::with_chips;
use super::{Picked, Sheet, State, commands, gate, mention, models, projects, running};
use crate::shell::Shell;
use crate::ui::markdown;
use crate::ui::{Cx, Ui as _, col, color, icon, input, row, spacer, text};

/// What the field shows while it is empty.
const PLACEHOLDER: &str = "Ask anything";
/// The most bytes the files of one message may hold.
const MOST_UPLOAD: usize = 10 * 1024 * 1024;
/// The width and height of the send button.
const DISC: f32 = TOUCH;
/// How tall the row of buttons is: a touch target and a little room around it.
const ROW: f32 = TOUCH + 2.0 * INSET;
/// The room between the box's edge and a button's touch target.
const INSET: f32 = 5.0;
/// The room between the box's side and the first and last buttons.
const SIDE: f32 = INSET + (TOUCH - DISC) / 2.0;
/// How round the composer's box is: half a row.
const COMPOSER_RADIUS: f32 = ROW / 2.0;
const FRAME_INSET: f32 = 3.0;
const FRAME_RADIUS: f32 = COMPOSER_RADIUS + FRAME_INSET;
const STRIP_PAD: f32 = 18.0;
/// The room at the sides of a draft on its own line.
const FIELD_PAD: f32 = 16.0;
/// The room between the add button and the draft in the idle pill.
const TEXT_GAP: f32 = 16.0;
/// How tall one line of the draft is.
const LINE: f32 = 24.0;
/// The least height of the field while it is open: a line and the room around it.
const OPEN_FIELD: f32 = LINE + 30.0;
/// How big the add button's and the model chip's glyphs are.
const QUIET_GLYPH: f32 = 20.0;
/// How big the send arrow is.
const SEND_GLYPH: f32 = 22.0;
/// How big the stop square is.
const STOP_SQUARE: f32 = 10.0;
/// The tallest the field grows before it scrolls, in dp.
const FIELD_MOST: f32 = 200.0;
/// The size of a picked picture's preview.
const PREVIEW: f32 = 36.0;
/// The size of a small button in the dock.
const SMALL: f32 = TOUCH;
/// The tallest the plan grows before it scrolls, in dp.
const PLAN_MOST: f32 = 240.0;

/// Whether what the agent is doing moves on or waits for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Working,
    Waiting,
}

/// What the agent is doing, in a word, and for how long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Activity {
    pub(super) label: String,
    pub(super) tone: Tone,
    pub(super) elapsed: Option<String>,
}

/// A tool running now, or a task left running in the background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WorkItem {
    pub(super) label: String,
    pub(super) detail: Option<String>,
    pub(super) tone: Tone,
    pub(super) elapsed: Option<String>,
}

fn latest(messages: &[Message]) -> Option<&Message> {
    messages
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
}

fn live_reply(messages: &[Message]) -> Option<&Message> {
    messages
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant && m.status == MessageStatus::Streaming)
}

fn pending_approval_label(m: &Message) -> Option<&'static str> {
    let (has_questions, is_secret) = m.parts.iter().rev().find_map(|p| match p {
        Part::Approval {
            state: ApprovalState::Pending,
            questions,
            secret,
            ..
        } => Some((!questions.is_empty(), *secret)),
        _ => None,
    })?;
    Some(if is_secret {
        "Waiting for secret\u{2026}"
    } else if has_questions {
        "Waiting for answer\u{2026}"
    } else {
        "Waiting for approval\u{2026}"
    })
}

fn waiting_activity(messages: &[Message]) -> Option<Activity> {
    let m = latest(messages).filter(|m| m.role == Role::Assistant)?;
    let label = pending_approval_label(m)?;
    Some(Activity {
        label: label.to_string(),
        tone: Tone::Waiting,
        elapsed: None,
    })
}

pub(super) fn working_activity(messages: &[Message], busy: bool, now: u64) -> Activity {
    if !busy {
        let mut waiting = false;
        let mut oldest: Option<u64> = None;
        for task in messages
            .iter()
            .filter(|m| m.status != MessageStatus::Queued)
            .flat_map(|m| &m.background)
        {
            waiting |= task.waiting;
            if task.started_at > 0 {
                oldest = Some(oldest.map_or(task.started_at, |ts| ts.min(task.started_at)));
            }
        }
        let elapsed = oldest
            .filter(|&ts| now >= ts)
            .map(|ts| full_elapsed(now - ts));
        let (label, tone) = if waiting {
            ("Waiting\u{2026}", Tone::Waiting)
        } else {
            ("Background tasks", Tone::Working)
        };
        return Activity {
            label: label.to_string(),
            tone,
            elapsed,
        };
    }
    if let Some(reply) = live_reply(messages) {
        let elapsed = (reply.created_at > 0 && now >= reply.created_at)
            .then(|| full_elapsed(now - reply.created_at));
        let (label, tone) = if let Some(label) = pending_approval_label(reply) {
            (label, Tone::Waiting)
        } else if reply.parts.iter().any(|p| {
            matches!(
                p,
                Part::Tool {
                    status: ToolStatus::Running,
                    ..
                }
            )
        }) {
            ("Working\u{2026}", Tone::Working)
        } else {
            let label = match reply.parts.last() {
                Some(Part::Reasoning { .. }) => "Thinking\u{2026}",
                Some(Part::Text { text }) if !text.trim().is_empty() => "Responding\u{2026}",
                _ => "Working\u{2026}",
            };
            (label, Tone::Working)
        };
        return Activity {
            label: label.to_string(),
            tone,
            elapsed,
        };
    }
    let started_at = latest(messages)
        .filter(|m| m.role == Role::User)
        .map(|m| m.created_at)
        .filter(|&ts| ts > 0);
    let elapsed = started_at
        .filter(|&ts| now >= ts)
        .map(|ts| full_elapsed(now - ts));
    Activity {
        label: "Working\u{2026}".to_string(),
        tone: Tone::Working,
        elapsed,
    }
}

pub(super) fn working_items(messages: &[Message], busy: bool, now: u64) -> Vec<WorkItem> {
    let mut items: Vec<WorkItem> = if busy {
        live_reply(messages)
            .map(|m| {
                m.parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::Tool {
                            status: ToolStatus::Running,
                            name,
                            summary,
                            ..
                        } => Some(WorkItem {
                            label: tool_label(name, summary),
                            detail: None,
                            tone: Tone::Working,
                            elapsed: None,
                        }),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    items.extend(
        messages
            .iter()
            .filter(|m| m.status != MessageStatus::Queued)
            .flat_map(|m| &m.background)
            .map(|task| {
                let label = single_line(&task.description);
                WorkItem {
                    label: if label.is_empty() {
                        "Background task".to_string()
                    } else {
                        label
                    },
                    detail: task
                        .summary
                        .as_deref()
                        .map(single_line)
                        .filter(|s| !s.is_empty()),
                    tone: if task.waiting {
                        Tone::Waiting
                    } else {
                        Tone::Working
                    },
                    elapsed: (task.started_at > 0 && now >= task.started_at)
                        .then(|| full_elapsed(now - task.started_at)),
                }
            }),
    );
    items
}

/// The text of queued message `m`, and how many files it holds.
pub(super) fn queued_display(m: &Message) -> (String, usize) {
    let text = m
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.trim()).filter(|t| !t.is_empty()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    (text, m.attachments.len())
}

pub(super) fn plan_of(messages: &[Message], busy: bool) -> Option<&[PlanStep]> {
    if !busy || live_reply(messages).is_none() {
        return None;
    }
    messages
        .iter()
        .rev()
        .filter(|m| m.status != MessageStatus::Queued)
        .take_while(|m| m.role != Role::User)
        .filter(|m| m.role == Role::Assistant)
        .find_map(|m| {
            m.parts.iter().rev().find_map(|p| match p {
                Part::Plan { steps } if !steps.is_empty() => Some(steps.as_slice()),
                _ => None,
            })
        })
}

/// How many of `steps` are done.
pub(super) fn plan_done(steps: &[PlanStep]) -> usize {
    steps
        .iter()
        .filter(|s| s.status == PlanStepStatus::Completed)
        .count()
}

/// `bytes` as a short size, such as `2.4 MB` or `812 KB`.
pub(super) fn size_of(bytes: usize) -> String {
    const KB: f64 = 1024.;
    #[expect(clippy::cast_precision_loss, reason = "a file's size, shown rounded")]
    let bytes = bytes as f64;
    if bytes >= KB * KB {
        format!("{:.1} MB", bytes / KB / KB)
    } else {
        format!("{:.0} KB", (bytes / KB).ceil())
    }
}

/// Whether `bytes` start as a picture Android draws.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()))
}

/// Adds a file the person picked to the next message. `data` is `None` when the phone could
/// not read it whole.
pub(super) fn attach(state: &mut State, name: String, data: Option<Vec<u8>>) {
    let held: usize = state
        .files
        .iter()
        .filter_map(|file| file.data.as_ref().ok())
        .map(Vec::len)
        .sum();
    let data = match data {
        None => Err("Couldn't read it"),
        Some(data) if held + data.len() > MOST_UPLOAD => Err("Over 10 MB"),
        Some(data) => Ok(data),
    };
    state.next_file = state.next_file.wrapping_add(1);
    let id = state.next_file;
    let preview = data
        .as_ref()
        .ok()
        .filter(|bytes| is_image_name(&name) && is_picture(bytes))
        .map(|bytes| {
            let key = format!("chat-file-{id}");
            loom_android::image(&key, bytes);
            key
        });
    state.files.push(Picked {
        id,
        name,
        data,
        preview,
    });
}

/// Sends the draft and the files that can be sent, queued when a turn runs, and shows the
/// newest message. Files that can't be sent stay behind, so their rows say why.
fn send(shell: &mut Shell, cx: &mut Cx<'_>) {
    let state = &shell.screens.chat;
    let text = state.draft.trim().to_string();
    let context = mention::chat_context(&state.draft, &state.picked_chats, cx);
    let ready = state.files.iter().any(|file| file.data.is_ok()) || !context.is_empty();
    if text.is_empty() && !ready {
        return;
    }
    if !ready {
        match text.to_ascii_lowercase().as_str() {
            "/new" | "/clear" => {
                haptic(Haptic::VirtualKey, cx);
                let session = Session::get(cx);
                let (project, folder) = if let Some(chat) = session.chats.open_chat() {
                    (chat.project_id.clone(), chat.folder_id.clone())
                } else if let Some(draft) = session.chats.draft.as_ref() {
                    (draft.project_id.clone(), draft.folder_id.clone())
                } else {
                    (None, None)
                };
                let state = &mut shell.screens.chat;
                state.draft.clear();
                state.seq += 1;
                shell.new_chat(project, folder, false, cx);
                return;
            }
            "/model" => {
                haptic(Haptic::VirtualKey, cx);
                let state = &mut shell.screens.chat;
                state.draft.clear();
                state.seq += 1;
                models::open(shell, cx);
                return;
            }
            _ => {}
        }
    }
    let queuing = running(cx);
    let mut required = Features::CHATS | Features::STREAMING;
    if ready {
        required |= Features::ATTACHMENTS;
    }
    if queuing {
        required |= Features::TURN_QUEUE;
    }
    let action = if ready {
        "send attachments"
    } else if queuing {
        "queue messages"
    } else {
        "send messages"
    };
    if !Session::get(cx).connection.is_online() {
        shell.toast("Not connected to Patchwork", None, cx);
        return;
    }
    if !gate(shell, action, required, cx) {
        return;
    }
    haptic(Haptic::VirtualKey, cx);
    let state = &mut shell.screens.chat;
    let raw_draft = state.draft.clone();
    let (ready, kept): (Vec<Picked>, Vec<Picked>) = std::mem::take(&mut state.files)
        .into_iter()
        .partition(|file| file.data.is_ok());
    state.files = kept;
    let restore_picked = ready;
    let mut files: Vec<(String, Vec<u8>)> = restore_picked
        .iter()
        .filter_map(|file| {
            file.data
                .as_ref()
                .ok()
                .map(|data| (file.name.clone(), data.clone()))
        })
        .collect();
    files.extend(context);
    let restore_chats = std::mem::take(&mut state.picked_chats);
    let weak = cx.entity().downgrade();
    let sent = Session::send_checked(text, files, queuing, cx, move |err, cx| {
        let _ = weak.update(cx, |shell, cx| {
            let state = &mut shell.screens.chat;
            if state.draft.trim().is_empty() && !raw_draft.trim().is_empty() {
                state.draft = raw_draft;
                state.seq += 1;
            }
            if state.picked_chats.is_empty() {
                state.picked_chats = restore_chats;
            }
            if !restore_picked.is_empty() {
                let mut merged = restore_picked;
                merged.append(&mut state.files);
                state.files = merged;
            }
            shell.toast(format!("Couldn't send: {err}"), None, cx);
            shell.refresh();
        });
    });
    if !sent {
        return;
    }
    let state = &mut shell.screens.chat;
    state.draft.clear();
    state.seq += 1;
    state.show_newest();
    shell.refresh();
}

/// Takes queued message `id` back out of the queue, its text onto the end of the draft.
fn pull_queued_to_draft(shell: &mut Shell, id: String, text: &str, cx: &mut Cx<'_>) {
    if !gate(shell, "unqueue messages", Features::TURN_QUEUE, cx) {
        return;
    }
    haptic(Haptic::VirtualKey, cx);
    Session::unqueue(id, cx);
    let text = text.trim();
    if !text.is_empty() {
        let state = &mut shell.screens.chat;
        state.draft = if state.draft.trim().is_empty() {
            text.to_string()
        } else {
            format!("{}\n\n{text}", state.draft.trim_end())
        };
        state.seq += 1;
    }
    shell.refresh();
}

/// A small round button in the dock.
fn small_button(
    key: String,
    glyph: &str,
    label: &str,
    cx: &App,
    act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
) -> Element {
    let t = theme(cx);
    row()
        .with_key(key)
        .w(SMALL)
        .h(SMALL)
        .justify("center")
        .radius(SMALL / 2.0)
        .press(t.bg_hover)
        .label(label)
        .with_child(icon(glyph, 14.0, t.text_muted))
        .tap(act)
}

fn working_bar(
    shell: &Shell,
    activity: Activity,
    items: Vec<WorkItem>,
    plan: Option<&[PlanStep]>,
    goal: bool,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let open = shell.screens.chat.working_open && !items.is_empty();
    let tint = match activity.tone {
        Tone::Working => t.text_muted,
        Tone::Waiting => t.warning,
    };
    let mut bar = row()
        .with_key("working-bar")
        .min_h(TOUCH)
        .pad_h(STRIP_PAD)
        .gap(8.0)
        .align("center");
    bar = bar.with_child(if activity.tone == Tone::Waiting {
        text(activity.label)
            .with_key("working-label")
            .size(fs_sm())
            .fg(tint)
            .lines(1)
            .grow(1.0)
    } else {
        row().with_key("working-label").grow(1.0)
    });
    if goal || activity.elapsed.is_some() {
        let mut time = row().with_key("working-time").gap(4.0).align("center");
        if goal {
            time = time.with_child(icon("target", 13.0, t.text_muted).with_key("working-goal"));
        }
        if let Some(elapsed) = activity.elapsed {
            time = time.with_child(
                text(elapsed)
                    .with_key("working-elapsed")
                    .size(fs_xs())
                    .fg(if goal { t.text_muted } else { t.text_subtle }),
            );
        }
        bar = bar.with_child(time);
    }
    if let Some(steps) = plan {
        let plan_open = shell.screens.chat.plan_open;
        let plan_tint = if plan_open { t.text } else { t.text_muted };
        bar = bar.with_child(
            row()
                .with_key("plan-toggle")
                .min_h(TOUCH)
                .gap(4.0)
                .align("center")
                .label(if plan_open { "Hide plan" } else { "Show plan" })
                .with_child(icon("list-checks", 13.0, plan_tint))
                .with_child(
                    text(format!("{}/{}", plan_done(steps), steps.len()))
                        .size(fs_xs())
                        .fg(plan_tint),
                )
                .tap(|shell, _| {
                    let state = &mut shell.screens.chat;
                    state.plan_open = !state.plan_open;
                    shell.refresh();
                }),
        );
    }
    if !items.is_empty() {
        bar = bar.with_child(
            row()
                .with_key("tasks-toggle")
                .min_h(TOUCH)
                .gap(4.0)
                .align("center")
                .label(if open { "Hide tasks" } else { "Show tasks" })
                .with_child(
                    text(count(items.len(), "task", "tasks"))
                        .size(fs_xs())
                        .fg(t.text_subtle),
                )
                .with_child(icon(
                    if open { "caret-down" } else { "caret-up" },
                    13.0,
                    t.text_muted,
                ))
                .tap(|shell, _| {
                    let state = &mut shell.screens.chat;
                    state.working_open = !state.working_open;
                    shell.refresh();
                }),
        );
    }
    let mut block = col().with_key("working").with_child(bar);
    if open {
        for (ix, item) in items.into_iter().enumerate() {
            let mut lines = col().with_key("work-text").grow(1.0).with_child(
                text(item.label)
                    .with_key("work-label")
                    .prop("font_family", "mono")
                    .size(fs_xs())
                    .fg(if item.tone == Tone::Waiting {
                        t.warning
                    } else {
                        t.text
                    })
                    .lines(1),
            );
            if let Some(detail) = item.detail {
                lines = lines.with_child(
                    text(detail)
                        .with_key("work-detail")
                        .size(fs_xs())
                        .fg(t.text_muted)
                        .lines(2),
                );
            }
            let mut line = row()
                .with_key(format!("work-{ix}"))
                .pad_h(STRIP_PAD)
                .pad_v(4.0)
                .gap(8.0)
                .with_child(lines);
            if let Some(elapsed) = item.elapsed {
                line = line.with_child(
                    text(elapsed)
                        .with_key("work-elapsed")
                        .size(fs_xs())
                        .fg(t.text_subtle),
                );
            }
            block = block.with_child(line);
        }
    }
    block
}

fn plan_steps_list(steps: &[PlanStep], cx: &App) -> Element {
    let t = theme(cx);
    let mut list = col().pad_h(STRIP_PAD).pad_bottom(8.0).gap(6.0);
    for (ix, step) in steps.iter().enumerate() {
        let (glyph, tint, fg) = match step.status {
            PlanStepStatus::Completed => ("check", t.text_subtle, t.text_muted),
            PlanStepStatus::InProgress => ("circle", t.accent_text, t.text),
            _ => ("circle", t.text_subtle, t.text),
        };
        list = list.with_child(
            row()
                .with_key(format!("step-{ix}"))
                .align("start")
                .gap(8.0)
                .with_child(icon(glyph, 14.0, tint))
                .with_child(
                    markdown::inline(step.text.trim(), fs_sm(), fg, false, false, cx).grow(1.0),
                ),
        );
    }
    crate::ui::scroll()
        .with_key("plan-steps")
        .prop("grow", 0.0_f32)
        .max_h(PLAN_MOST)
        .with_child(list)
}

fn goal_row(cx: &App) -> Element {
    let t = theme(cx);
    row()
        .with_key("goal-status")
        .min_h(34.0)
        .pad_h(STRIP_PAD)
        .gap(4.0)
        .align("center")
        .justify("end")
        .with_child(icon("target", 13.0, t.text_muted))
        .with_child(text("Goal").size(fs_xs()).fg(t.text_muted))
}

/// The messages waiting their turn: each can be steered into the running turn while one runs,
/// edited back into the draft, or dropped.
fn queued_tray(shell: &Shell, waiting: &[&Message], steer: bool, cx: &App) -> Element {
    let t = theme(cx);
    let multi = waiting.len() > 1;
    let collapsed = multi && shell.screens.chat.queue_collapsed;
    let mut tray = col().with_key("queued");
    if multi {
        tray = tray.with_child(
            row()
                .with_key("queued-header")
                .min_h(TOUCH)
                .pad_h(STRIP_PAD)
                .gap(8.0)
                .label(if collapsed {
                    "Show queued"
                } else {
                    "Fold queued"
                })
                .with_child(
                    text(format!("Up next \u{b7} {} queued", waiting.len()))
                        .size(fs_xs())
                        .bold()
                        .fg(t.text_muted)
                        .grow(1.0),
                )
                .with_child(icon(
                    if collapsed { "caret-down" } else { "caret-up" },
                    13.0,
                    t.text_muted,
                ))
                .tap(|shell, _| {
                    let state = &mut shell.screens.chat;
                    state.queue_collapsed = !state.queue_collapsed;
                    shell.refresh();
                }),
        );
    }
    let shown = if collapsed { &waiting[..1] } else { waiting };
    for m in shown {
        let (words, files) = queued_display(m);
        let mut body = col().with_key("queued-body").grow(1.0).gap(2.0);
        if !multi {
            body = body.with_child(
                text("Up next")
                    .with_key("queued-up-next")
                    .size(fs_xs())
                    .fg(t.text_subtle),
            );
        }
        if !words.is_empty() {
            body = body.with_child(
                text(words.clone())
                    .with_key("queued-words")
                    .size(fs_sm())
                    .fg(t.text)
                    .lines(2),
            );
        }
        if files > 0 {
            body = body.with_child(
                row()
                    .with_key("queued-files")
                    .gap(4.0)
                    .with_child(icon("paperclip", 12.0, t.text_subtle))
                    .with_child(
                        text(count(files, "attachment", "attachments"))
                            .size(fs_xs())
                            .fg(t.text_subtle),
                    ),
            );
        }
        if words.is_empty() && files == 0 {
            body = body.with_child(
                text("Queued message")
                    .with_key("queued-empty")
                    .size(fs_sm())
                    .fg(t.text_muted),
            );
        }
        let mut line = row()
            .with_key(format!("q:{}", m.id))
            .pad_h(STRIP_PAD)
            .pad_v(8.0)
            .gap(6.0)
            .with_child(body);
        let (edit_id, edit_text) = (m.id.clone(), words.clone());
        line = line.with_child(small_button(
            format!("edit-{}", m.id),
            "pencil-simple",
            "Edit",
            cx,
            move |shell, cx| pull_queued_to_draft(shell, edit_id.clone(), &edit_text, cx),
        ));
        if steer {
            let id = m.id.clone();
            line = line.with_child(
                row()
                    .with_key(format!("steer-{}", m.id))
                    .h(SMALL)
                    .pad_h(10.0)
                    .gap(4.0)
                    .radius(SMALL / 2.0)
                    .press(t.bg_hover)
                    .with_child(icon("arrow-right", 12.0, t.accent_text))
                    .with_child(text("Steer").size(fs_xs()).bold().fg(t.accent_text))
                    .tap(move |shell, cx| {
                        if gate(shell, "steer queued messages", Features::TURN_QUEUE, cx) {
                            haptic(Haptic::VirtualKey, cx);
                            Session::steer(id.clone(), cx);
                        }
                    }),
            );
        }
        let id = m.id.clone();
        line = line.with_child(small_button(
            format!("drop-{}", m.id),
            "x",
            "Remove from queue",
            cx,
            move |shell, cx| {
                if gate(shell, "unqueue messages", Features::TURN_QUEUE, cx) {
                    haptic(Haptic::VirtualKey, cx);
                    Session::unqueue(id.clone(), cx);
                }
            },
        ));
        tray = tray.with_child(line);
    }
    tray
}

fn frame_head(shell: &Shell, goal: bool, cx: &App) -> Vec<Element> {
    let messages = &Session::get(cx).messages.list;
    let busy = running(cx);
    let now = now_ms();
    let waiting: Vec<&Message> = messages
        .iter()
        .filter(|m| m.status == MessageStatus::Queued)
        .collect();
    let items = working_items(messages, busy, now);
    let plan = plan_of(messages, busy);
    let mut rows = Vec::new();
    let background = messages
        .iter()
        .filter(|m| m.status != MessageStatus::Queued)
        .any(|m| !m.background.is_empty());
    if busy || !items.is_empty() {
        let activity = working_activity(messages, busy, now);
        if goal || plan.is_some() || background || activity.tone == Tone::Waiting {
            rows.push(working_bar(shell, activity, items, plan, goal, cx));
            if let Some(steps) = plan
                && shell.screens.chat.plan_open
            {
                rows.push(plan_steps_list(steps, cx));
            }
        }
    } else if goal {
        if let Some(activity) = waiting_activity(messages) {
            rows.push(working_bar(shell, activity, items, None, true, cx));
        } else {
            rows.push(goal_row(cx));
        }
    }
    if !waiting.is_empty() {
        rows.push(queued_tray(shell, &waiting, busy, cx));
    }
    rows
}

/// The files picked for the next message, each with its size or why it can't go, and a way to
/// take it off.
fn files(state: &State, cx: &App) -> Option<Element> {
    if state.files.is_empty() {
        return None;
    }
    let t = theme(cx);
    let mut list = col().pad_h(8.0).pad_top(8.0).gap(4.0).with_key("files");
    for file in &state.files {
        let lead = match &file.preview {
            Some(key) => {
                let preview_key = key.clone();
                let preview_name = file.name.clone();
                Element::new(ElementKind::Image)
                    .with_prop("src", format!("data:{key}"))
                    .w(PREVIEW)
                    .h(PREVIEW)
                    .radius(radius_sm())
                    .clip()
                    .label("Preview image")
                    .tap(move |shell, _| {
                        loom_android::call("keyboard_hide", "");
                        shell.screens.chat.sheet = Some(Sheet::Image {
                            key: preview_key.clone(),
                            name: preview_name.clone(),
                        });
                        shell.refresh();
                    })
            }
            None => row()
                .w(PREVIEW)
                .h(PREVIEW)
                .justify("center")
                .with_child(icon(
                    if is_image_name(&file.name) {
                        "image"
                    } else {
                        "paperclip"
                    },
                    18.0,
                    t.text_muted,
                )),
        };
        let (note, tint) = match &file.data {
            Ok(data) => (size_of(data.len()), t.text_subtle),
            Err(why) => ((*why).to_string(), t.danger),
        };
        let id = file.id;
        list = list.with_child(
            row()
                .with_key(format!("file-{id}"))
                .gap(8.0)
                .with_child(lead)
                .with_child(
                    col()
                        .grow(1.0)
                        .with_child(text(file.name.clone()).size(fs_sm()).fg(t.text).lines(1))
                        .with_child(text(note).size(fs_xs()).fg(tint)),
                )
                .with_child(small_button(
                    format!("unpick-{id}"),
                    "x",
                    "Remove file",
                    cx,
                    move |shell, _| {
                        shell.screens.chat.files.retain(|file| file.id != id);
                        shell.refresh();
                    },
                )),
        );
    }
    Some(list)
}

/// The button at the composer's right: send, stop while a turn runs with nothing to send, or
/// nothing to do.
fn send_button(state: &State, goal: bool, cx: &App) -> Element {
    let t = theme(cx);
    let has = !state.draft.trim().is_empty() || state.files.iter().any(|f| f.data.is_ok());
    let busy = running(cx);
    let disc = row()
        .with_key("send")
        .w(DISC)
        .h(DISC)
        .justify("center")
        .radius(DISC / 2.0);
    if has {
        disc.bg(t.text)
            .label(if busy { "Queue" } else { "Send message" })
            .with_child(icon("arrow-up-bold", SEND_GLYPH, t.bg_editor).with_key("send-arrow"))
            .tap(send)
    } else if busy || goal {
        disc.bg(t.text)
            .label(if busy { "Stop" } else { "Stop goal" })
            .with_child(
                col()
                    .with_key("stop-square")
                    .w(STOP_SQUARE)
                    .h(STOP_SQUARE)
                    .radius(2.0)
                    .bg(t.bg_editor),
            )
            .tap(|shell, cx| {
                if gate(shell, "stop replies", Features::STREAMING, cx) {
                    haptic(Haptic::VirtualKey, cx);
                    Session::stop(cx);
                }
            })
    } else {
        disc.bg(t.bg_selected_muted)
            .label("Send message")
            .with_child(icon("arrow-up-bold", SEND_GLYPH, t.text_subtle).with_key("send-idle"))
    }
}

/// The add button, which opens the phone's file picker.
fn add_button(cx: &App) -> Element {
    let t = theme(cx);
    row()
        .with_key("add")
        .w(DISC)
        .h(DISC)
        .justify("center")
        .radius(DISC / 2.0)
        .bg(t.bg_selected_muted)
        .press(t.bg_hover)
        .label("Add files")
        .with_child(icon("plus-bold", QUIET_GLYPH, t.text))
        .tap(|shell, cx| {
            if gate(shell, "send attachments", Features::ATTACHMENTS, cx) {
                haptic(Haptic::VirtualKey, cx);
                loom_android::call("keyboard_hide", "");
                loom_android::call("pick_files", "");
            }
        })
}

/// The agent's mark, when the app ships one that draws in its own colors or as an icon.
pub(super) fn agent_mark(agent: &str, side: f32, fg: Hsla) -> Option<Element> {
    let kind = patchwork_mobile::shared::agent_kind(agent)?;
    match kind.identity().logo {
        Logo::Icon(name) => Some(icon(name, side, fg)),
        Logo::File { file, .. } => Some(
            Element::new(ElementKind::Image)
                .with_prop("src", format!("svg:logos/{file}"))
                .with_prop("tint", color(fg))
                .w(side)
                .h(side),
        ),
        Logo::ApiProvider => Some(icon("plugs-connected", side, fg)),
    }
}

fn project_chip(cx: &App) -> Option<Element> {
    let t = theme(cx);
    if Session::get(cx).projects.list.is_empty() {
        return None;
    }
    let name = projects::short_label(cx)?;
    Some(
        row()
            .with_key("project")
            .h(DISC)
            .pad_h(12.0)
            .gap(6.0)
            .radius(DISC / 2.0)
            .bg(t.bg_selected_muted)
            .press(t.bg_hover)
            .label("Choose project")
            .with_child(icon("folder-simple", QUIET_GLYPH, t.text_muted))
            .with_child(text(name).size(fs_sm()).fg(t.text).lines(1))
            .tap(|shell, cx| {
                haptic(Haptic::VirtualKey, cx);
                projects::open(shell, cx);
            }),
    )
}

/// The chip naming the chat's model, which opens the model picker.
fn model_chip(cx: &App) -> Option<Element> {
    let t = theme(cx);
    let (_, agent, model) = models::choice(cx)?;
    let name = model_name(&agent, model.as_deref());
    if name.is_empty() {
        return None;
    }
    let mut chip = row()
        .with_key("model")
        .h(DISC)
        .pad_h(12.0)
        .gap(6.0)
        .radius(DISC / 2.0)
        .bg(t.bg_selected_muted)
        .press(t.bg_hover)
        .label("Choose model");
    if let Some(mark) = agent_mark(&agent, QUIET_GLYPH, t.text) {
        chip = chip.with_child(mark);
    }
    Some(
        chip.with_child(text(name).size(fs_sm()).fg(t.text).lines(1))
            .tap(|shell, cx| {
                haptic(Haptic::VirtualKey, cx);
                models::open(shell, cx);
            }),
    )
}

/// The composer: the mention and command offers and the dock over one rounded box holding the
/// files picked, the field and its buttons. While a goal runs, the box's border moves.
///
/// An idle, empty composer is one pill with the field between the add and send buttons; once it
/// is focused or holds something, the draft takes its own line above a row of buttons. The field
/// stays the same view either way, so the keyboard stays up as it changes.
pub(super) fn bottom(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chat;
    let pill = !state.focused && state.files.is_empty() && state.draft.is_empty();
    let mut out = col()
        .pad_h(12.0)
        .pad_top(8.0)
        .pad_bottom(12.0)
        .gap(8.0)
        .with_key("composer");
    if let Some(menu) = mention::menu(shell, cx) {
        out = out.with_child(menu);
    }
    if let Some(menu) = commands::menu(shell, cx) {
        out = out.with_child(menu);
    }
    let field = input(&state.draft, state.seq)
        .prop("caret_color", color(t.accent))
        .with_key("draft")
        .prop("multiline", true)
        .prop("placeholder", PLACEHOLDER)
        .prop("placeholder_color", color(t.text_subtle))
        .size(fs_lg())
        .prop("line_height", LINE)
        .fg(t.text)
        .max_h(FIELD_MOST)
        .on_text(|shell, words, _| {
            let state = &mut shell.screens.chat;
            if state.draft != words {
                state.draft = words;
                shell.refresh();
            }
        })
        .on_focus(|shell, on, _| {
            let state = &mut shell.screens.chat;
            if state.focused != on {
                state.focused = on;
                shell.refresh();
            }
        });
    let chats: Vec<String> = state
        .picked_chats
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    let field = with_chips(field, &state.draft, &chats, cx);
    let field = if pill {
        let beside = SIDE + DISC * 2.0 + 16.0;
        let above = ((ROW - LINE) / 2.0).max(0.0);
        field
            .min_h(ROW)
            .pad_left(SIDE + DISC + TEXT_GAP)
            .pad_right(beside)
            .pad_top(above)
            .pad_bottom(above)
    } else {
        field
            .min_h(OPEN_FIELD)
            .pad_h(FIELD_PAD)
            .pad_top(10.0)
            .pad_bottom(4.0)
    };
    let session = Session::get(cx);
    let goal = session
        .chats
        .open
        .as_deref()
        .and_then(|id| session.chats.find(id))
        .is_some_and(|chat| chat.goal_running);
    let mut controls = row()
        .with_key("controls")
        .min_h(ROW)
        .align("center")
        .pad_h(SIDE)
        .gap(8.0)
        .with_child(add_button(cx));
    if !pill {
        if let Some(chip) = project_chip(cx) {
            controls = controls.with_child(chip);
        }
        if let Some(chip) = model_chip(cx) {
            controls = controls.with_child(chip);
        }
    }
    controls = controls
        .with_child(spacer().with_key("controls-spacer"))
        .with_child(send_button(state, goal, cx));
    if pill {
        controls = controls
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32);
    }
    let mut card = col()
        .with_key("box")
        .prop("morph", pill)
        .prop("goal_border", goal)
        .bg(t.bg_tint())
        .border(
            1.0,
            if state.focused {
                t.border_strong
            } else {
                t.text.opacity(0.055)
            },
        )
        .radius(COMPOSER_RADIUS)
        .clip();
    if let Some(files) = files(state, cx) {
        card = card.with_child(files);
    }
    let card = card.with_child(field).with_child(controls);
    let head = frame_head(shell, goal, cx);
    let frame = col()
        .with_key("composer-frame")
        .bg(t.text.opacity(0.025))
        .border(1.0, t.border_tint())
        .radius(FRAME_RADIUS)
        .pad_h(FRAME_INSET)
        .pad_top(if head.is_empty() { FRAME_INSET } else { 4.0 })
        .pad_bottom(FRAME_INSET)
        .clip()
        .with_children(head)
        .with_child(card);
    out.with_child(frame)
}
