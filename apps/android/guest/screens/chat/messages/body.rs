use gpui::{App};
use loom_core::{Element, ElementKind};
use patchwork_client::{Session};
use patchwork_ui::chat::image_markdown::{without_image_markdown};
use patchwork_ui::media::{is_gif, is_video};
use patchwork_ui::text::full_elapsed;
use patchwork_ui::{fs_lg, fs_sm, fs_xs, radius, radius_lg, theme};
use crate::shared::TOUCH;
use crate::shared::time::{needs_stamp, stamp_ms};
use patchwork_protocol::messages::{Message, MessageStatus, Role, ToolImage};
use crate::screens::chat::chips::{sent_chats, with_chips};
use crate::screens::chat::{AttachmentImage, ImageSource, mention, running, talk};
use crate::shell::{Shell};
use crate::ui::{markdown, Ui as _, col, icon, row, text};

use super::text::{
    message_text, is_compact_message, next_non_queued, prev_non_queued, compaction_state,
    is_hidden_compaction_reply, context_before, compaction_text, is_image_name,
};
use super::blocks::{Rich, rich_blocks, formatted, work};
use super::approval::{ApprovalView, approval};
use super::BUBBLE_INSET;

const TILE_MAX_W: f32 = 220.0;
const TILE_MAX_H: f32 = 180.0;
const TILE_MIN_SIDE: f32 = TOUCH;
const TILE_DEFAULT_W: f32 = 180.0;
const TILE_DEFAULT_H: f32 = 140.0;

fn tile_size(width: Option<u32>, height: Option<u32>) -> (f32, f32) {
    match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            #[expect(clippy::cast_precision_loss, reason = "image dimensions scaled to dp")]
            let (wf, hf) = (w as f32, h as f32);
            let scale = (TILE_MAX_W / wf).min(TILE_MAX_H / hf).min(1.0);
            (
                (wf * scale).round().clamp(TILE_MIN_SIDE, TILE_MAX_W),
                (hf * scale).round().clamp(TILE_MIN_SIDE, TILE_MAX_H),
            )
        }
        _ => (TILE_DEFAULT_W, TILE_DEFAULT_H),
    }
}

fn sent_media(shell: &Shell, m: &Message, align_end: bool, cx: &App) -> Option<Element> {
    let t = theme(cx);
    let mut media = if align_end {
        col().align("end").gap(6.0)
    } else {
        col().gap(6.0)
    };
    let mut any = false;
    for (ix, name) in m.attachments.iter().enumerate() {
        if name.ends_with(" chat.md") {
            continue;
        }
        if is_image_name(name) {
            any = true;
            let gif = is_gif(name);
            let key = (m.chat_id.clone(), m.id.clone(), ImageSource::Attachment(ix));
            if let Some(AttachmentImage::Ready {
                key: preview_key,
                width,
                height,
                ..
            }) = shell.screens.chat.attachment_images.get(&key)
            {
                let (tile_w, tile_h) = tile_size(*width, *height);
                let mut tile = Element::new(ElementKind::Image)
                    .with_key(format!("file-img-{ix}"))
                    .with_prop("src", format!("data:{preview_key}"))
                    .with_prop("fit", "cover")
                    .w(tile_w)
                    .h(tile_h)
                    .bg(t.bg_panel)
                    .radius(radius())
                    .clip();
                if !gif {
                    let chat_id = m.chat_id.clone();
                    let message_id = m.id.clone();
                    let preview_name = name.clone();
                    tile = tile
                        .press(t.bg_hover)
                        .label(&format!("Preview {name}"))
                        .tap(move |shell, cx| {
                            super::super::open_attachment_image(
                                shell,
                                chat_id.clone(),
                                message_id.clone(),
                                ix,
                                preview_name.clone(),
                                cx,
                            );
                        });
                }
                media = media.with_child(tile);
                continue;
            }
            let item = row()
                .with_key(format!("file-{ix}"))
                .gap(8.0)
                .min_h(TOUCH)
                .radius(radius())
                .with_child(icon("image", 14.0, t.text_muted))
                .with_child(
                    text(name.clone())
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .grow(1.0),
                );
            if gif {
                media = media.with_child(item);
            } else {
                let chat_id = m.chat_id.clone();
                let message_id = m.id.clone();
                let preview_name = name.clone();
                media = media.with_child(
                    item.press(t.bg_hover)
                        .label(&format!("Preview {name}"))
                        .tap(move |shell, cx| {
                            super::super::open_attachment_image(
                                shell,
                                chat_id.clone(),
                                message_id.clone(),
                                ix,
                                preview_name.clone(),
                                cx,
                            );
                        }),
                );
            }
            continue;
        }
        if is_video(name) {
            any = true;
            media = media.with_child(
                row()
                    .with_key(format!("file-video-{ix}"))
                    .gap(8.0)
                    .pad(10.0)
                    .bg(t.bg_panel)
                    .radius(radius())
                    .with_child(icon("film-strip", 16.0, t.text_muted))
                    .with_child(
                        text(name.clone())
                            .size(fs_sm())
                            .fg(t.text)
                            .lines(1)
                            .grow(1.0),
                    ),
            );
        }
    }
    any.then_some(media)
}

fn sent_files(shell: &Shell, m: &Message, align_end: bool, cx: &App) -> Option<Element> {
    let _ = shell;
    let t = theme(cx);
    let mut files = if align_end {
        col().align("end").gap(6.0)
    } else {
        col().gap(6.0)
    };
    let mut any = false;
    for (ix, name) in m.attachments.iter().enumerate() {
        if let Some(title) = name.strip_suffix(" chat.md") {
            any = true;
            let name = name.clone();
            files = files.with_child(
                text(format!("# {title}"))
                    .with_key(format!("file-{ix}"))
                    .size(fs_lg())
                    .fg(t.accent_text)
                    .lines(1)
                    .min_h(TOUCH)
                    .press(t.bg_hover)
                    .label(&format!("Open chat {title}"))
                    .tap(move |shell, cx| {
                        let id = Session::get(cx)
                            .chats
                            .list
                            .iter()
                            .find(|c| mention::context_name(c) == name)
                            .map(|c| c.id.clone());
                        if let Some(id) = id {
                            super::super::switch_to(shell, id, cx);
                        } else {
                            shell.toast("That chat is no longer available", None, cx);
                        }
                    }),
            );
            continue;
        }
        if is_image_name(name) || is_video(name) {
            continue;
        }
        any = true;
        files = files.with_child(
            row()
                .with_key(format!("file-{ix}"))
                .gap(8.0)
                .with_child(icon("paperclip", 14.0, t.text_muted))
                .with_child(text(name.clone()).size(fs_sm()).fg(t.text_muted).lines(1)),
        );
    }
    any.then_some(files)
}

/// "Antigravity · Working for 12s" over a running reply, as the desktop's head line shows it.
fn working_line(m: &Message, now: u64, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let elapsed = full_elapsed(now.saturating_sub(m.created_at));
    let author = session
        .chats
        .list
        .iter()
        .find(|chat| chat.id == m.chat_id)
        .and_then(|chat| {
            session
                .agents
                .list
                .iter()
                .find(|agent| agent.id == chat.agent)
                .map(|agent| agent.name.clone())
                .or_else(|| (!chat.agent.is_empty()).then(|| chat.agent.clone()))
        });
    let words = match author {
        Some(author) => format!("{author} · Working for {elapsed}"),
        None => format!("Working for {elapsed}"),
    };
    text(words).size(fs_sm()).fg(t.text_muted).lines(1)
}

fn tool_image_block(
    shell: &Shell,
    m: &Message,
    tool_id: &str,
    image: &ToolImage,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let display_title = if image.title.is_empty() {
        image.name.clone()
    } else {
        image.title.clone()
    };
    let caption = (!image.caption.is_empty()).then(|| image.caption.clone());
    let key = (
        m.chat_id.clone(),
        m.id.clone(),
        ImageSource::Tool(tool_id.to_string()),
    );
    let chat_id = m.chat_id.clone();
    let message_id = m.id.clone();
    let tool_id_owned = tool_id.to_string();
    let preview_name = display_title.clone();
    let preview_caption = caption.clone();

    let mut stack = col().gap(6.0);
    match shell.screens.chat.attachment_images.get(&key) {
        Some(AttachmentImage::Ready {
            key: preview_key,
            width,
            height,
            ..
        }) => {
            let (tile_w, tile_h) = tile_size(*width, *height);
            let tile = Element::new(ElementKind::Image)
                .with_key(format!("tool-img-{tool_id}"))
                .with_prop("src", format!("data:{preview_key}"))
                .with_prop("fit", "cover")
                .w(tile_w)
                .h(tile_h)
                .bg(t.bg_panel)
                .radius(radius_lg())
                .clip()
                .press(t.bg_hover)
                .label(&format!("Preview {display_title}"))
                .tap(move |shell, cx| {
                    super::super::open_tool_image(
                        shell,
                        chat_id.clone(),
                        message_id.clone(),
                        tool_id_owned.clone(),
                        preview_name.clone(),
                        preview_caption.clone(),
                        cx,
                    );
                });
            stack = stack.with_child(tile);
            if let Some(caption) = caption {
                stack = stack.with_child(text(caption).size(fs_sm()).fg(t.text_muted));
            } else if !display_title.is_empty() {
                stack =
                    stack.with_child(text(display_title).size(fs_xs()).fg(t.text_muted).lines(1));
            }
        }
        Some(AttachmentImage::Failed) => {
            let retry = row()
                .with_key(format!("tool-img-failed-{tool_id}"))
                .gap(8.0)
                .min_h(TOUCH)
                .pad_h(12.0)
                .pad_v(8.0)
                .bg(t.bg_panel)
                .radius(radius_lg())
                .align("center")
                .press(t.bg_hover)
                .label(&format!("Retry loading {display_title}"))
                .with_child(icon("image", 16.0, t.text_muted))
                .with_child(
                    text(display_title)
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .grow(1.0),
                )
                .with_child(text("Retry").size(fs_xs()).fg(t.accent_text))
                .tap(move |shell, cx| {
                    super::super::open_tool_image(
                        shell,
                        chat_id.clone(),
                        message_id.clone(),
                        tool_id_owned.clone(),
                        preview_name.clone(),
                        preview_caption.clone(),
                        cx,
                    );
                });
            stack = stack.with_child(retry);
            if let Some(caption) = caption {
                stack = stack.with_child(text(caption).size(fs_sm()).fg(t.text_muted));
            }
        }
        Some(AttachmentImage::Loading) | None => {
            let placeholder = col()
                .with_key(format!("tool-img-loading-{tool_id}"))
                .w(TILE_DEFAULT_W)
                .h(TILE_DEFAULT_H)
                .bg(t.bg_panel)
                .radius(radius_lg())
                .align("center")
                .justify("center")
                .gap(6.0)
                .pad(12.0)
                .press(t.bg_hover)
                .label(&format!("Preview {display_title}"))
                .with_child(icon("image", 20.0, t.text_muted))
                .with_child(text(display_title).size(fs_xs()).fg(t.text_muted).lines(1))
                .tap(move |shell, cx| {
                    super::super::open_tool_image(
                        shell,
                        chat_id.clone(),
                        message_id.clone(),
                        tool_id_owned.clone(),
                        preview_name.clone(),
                        preview_caption.clone(),
                        cx,
                    );
                });
            stack = stack.with_child(placeholder);
            if let Some(caption) = caption {
                stack = stack.with_child(text(caption).size(fs_sm()).fg(t.text_muted));
            }
        }
    }
    stack
}

/// Message `m`'s body: visual media, file/folder attachments, then the speech bubble or reply.
fn body(shell: &Shell, m: &Message, now: u64, cx: &App) -> Element {
    let t = theme(cx);
    if m.role == Role::User {
        let shown = without_image_markdown(&message_text(m));
        let shown = shown.trim();
        let mut stack = col().align("end").pad_left(BUBBLE_INSET).gap(6.0);
        if let Some(media) = sent_media(shell, m, true, cx) {
            stack = stack.with_child(media);
        }
        if let Some(files) = sent_files(shell, m, true, cx) {
            stack = stack.with_child(files);
        }
        if !shown.is_empty() {
            let words = text(shown.to_string())
                .size(fs_lg())
                .fg(t.text)
                .prop("selectable", true);
            let chats = sent_chats(m, cx);
            let bubble = col()
                .bg(t.bubble)
                .radius(radius_lg())
                .pad(12.0)
                .with_child(with_chips(words, shown, &chats, cx));
            stack = stack.with_child(bubble);
        }
        return stack;
    }
    let mut blocks = col().gap(12.0);
    if m.status == MessageStatus::Streaming {
        blocks = blocks.with_child(working_line(m, now, cx));
    }
    if let Some(media) = sent_media(shell, m, false, cx) {
        blocks = blocks.with_child(media);
    }
    if let Some(files) = sent_files(shell, m, false, cx) {
        blocks = blocks.with_child(files);
    }
    // While the phone reads this reply aloud, its words show plain and light up as they are read.
    let mut reading = talk::reading(&shell.screens.chat, m).map(Vec::into_iter);
    // An agent that talks in its thoughts shows them as its words, as on the desktop.
    let thoughts = false;
    for (ix, block) in rich_blocks(&m.parts, m.status == MessageStatus::Streaming, thoughts)
        .into_iter()
        .enumerate()
    {
        let element = match block {
            Rich::Text { text: source, live } => match reading.as_mut().and_then(Iterator::next) {
                Some((words, lit)) => talk::spoken_text(&words, lit, cx),
                None => col().gap(8.0).with_children(formatted(source, live, cx)),
            },
            Rich::Thought { text: source, live } => {
                col().gap(8.0).with_children(formatted(source, live, cx))
            }
            Rich::Work(steps) => work(shell, &format!("{}:{ix}", m.id), &steps, cx),
            Rich::Image { tool_id, image } => tool_image_block(shell, m, tool_id, image, cx),
            Rich::Approval {
                id,
                title,
                detail,
                questions,
                answers,
                state,
                secret,
            } => approval(
                shell,
                &m.chat_id,
                &m.id,
                ApprovalView {
                    id,
                    title,
                    detail,
                    questions,
                    recorded_answers: answers,
                    state,
                    secret,
                },
                cx,
            ),
            Rich::Error(message) => col()
                .gap(4.0)
                .with_child(text("Error").size(fs_sm()).bold().fg(t.danger))
                .with_children(markdown::blocks(
                    message,
                    fs_lg(),
                    t.danger,
                    true,
                    false,
                    cx,
                )),
            Rich::Unsupported => text("Unsupported content \u{b7} update Patchwork to view")
                .size(fs_sm())
                .fg(t.text_muted),
        };
        blocks = blocks.with_child(element.with_key(format!("block-{ix}")));
    }
    blocks
}

/// Message `ix`'s row, under a day stamp when the day changed; `None` for a queued message and
/// the reply a compaction marker stands for.
pub(super) fn message_row(
    shell: &Shell,
    messages: &[Message],
    ix: usize,
    now: u64,
    cx: &App,
) -> Option<Element> {
    let t = theme(cx);
    let m = messages.get(ix)?;
    if m.status == MessageStatus::Queued || is_hidden_compaction_reply(messages, ix) {
        return None;
    }
    let mut out = col().gap(12.0).with_key(format!("m:{}", m.id));
    let before = prev_non_queued(messages, ix).map(|b| b.created_at);
    if needs_stamp(before, m.created_at) {
        out = out.with_child(
            text(stamp_ms(m.created_at, now))
                .size(fs_xs())
                .fg(t.text_subtle)
                .prop("text_align", "center")
                .fill_w(),
        );
    }
    if is_compact_message(m) {
        let state = compaction_state(next_non_queued(messages, ix), running(cx));
        return Some(
            out.with_child(
                text(compaction_text(state, context_before(messages, ix)))
                    .size(fs_xs())
                    .fg(t.text_muted)
                    .prop("text_align", "center")
                    .fill_w(),
            ),
        );
    }
    Some(out.with_child(body(shell, m, now, cx)))
}
