//! The briefs a sent message brought chats in with, shown above it as the composer showed them.
//!
//! Each `# Title` chat in a message went out as a brief file attached to it. The file is read
//! off the main thread once per path, and drawn folded to its first lines until opened.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;

use gpui::{AnyElement, Role, SharedString, div, prelude::*, px};
use patchwork_client::AppState;
use patchwork_client::local::core::chats::{Attachment, AttachmentKind, Message};
use patchwork_domain::handoff::{SentBrief, read_sent};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::text::display_title;
use patchwork_ui::text::markdown::markdown;
use patchwork_ui::{Theme, fs_sm, fs_xs, line_height, radius, tabular_figures};

use crate::chat::composer::handoff::COLLAPSED_LINES;
use crate::chat::composer::sigil_menu::chats::context_name;
use crate::window::Workspace;

/// A brief read back, with its size in tokens as the composer counted it.
#[derive(Clone)]
pub(crate) struct Loaded {
    brief: SentBrief,
    tokens: usize,
}

/// Whether `a` is the file a chat brought into a message was sent as.
pub(crate) fn is_brief_file(a: &Attachment) -> bool {
    a.kind == AttachmentKind::File && a.name.ends_with(" chat.md")
}

/// The key a message's `i`th attachment is opened under.
fn open_key(m: &Message, i: usize) -> String {
    format!("{}:{i}", m.id)
}

impl Workspace {
    /// Reads each brief sent in the open chat off the main thread, once per path. A message
    /// whose brief arrives is measured again.
    pub(crate) fn load_briefs(&mut self, cx: &mut Context<Self>) {
        let ui: &mut crate::chat::ChatUi = self;
        let Some(chat) = ui.chat.as_ref() else {
            return;
        };
        let mut paths = Vec::new();
        for a in chat.messages.iter().flat_map(|m| &m.attachments) {
            if is_brief_file(a) && !ui.transcript.user.briefs.contains(&a.path) {
                ui.transcript.user.briefs.put(a.path.clone(), None);
                paths.push(a.path.clone());
            }
        }
        if paths.is_empty() {
            return;
        }
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                paths
                    .into_iter()
                    .map(|path| {
                        let loaded = std::fs::read_to_string(&path)
                            .inspect_err(|e| {
                                log::warn!(
                                    error:% = e;
                                    "could not read a sent handoff brief: {{error}}"
                                );
                            })
                            .ok()
                            .map(|text| Loaded {
                                tokens: text.len().div_ceil(4),
                                brief: read_sent(&text),
                            });
                        (path, loaded)
                    })
                    .collect::<Vec<_>>()
            },
            move |this, loaded, cx| {
                let paths: HashSet<&str> = loaded.iter().map(|(p, _)| p.as_str()).collect();
                let changed: Vec<String> = this
                    .chat
                    .as_ref()
                    .map(|chat| {
                        chat.messages
                            .iter()
                            .filter(|m| {
                                m.attachments
                                    .iter()
                                    .any(|a| paths.contains(a.path.as_str()))
                            })
                            .map(|m| m.id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                for (path, brief) in loaded {
                    this.transcript.user.briefs.put(path, brief);
                }
                for id in &changed {
                    this.remeasure_message(id);
                }
                cx.notify();
            },
        );
    }

    /// Lays the transcript row of message `id` out again, after its height changed.
    fn remeasure_message(&mut self, id: &str) {
        if let Some(i) = self.transcript.rows.1.iter().position(|row| row.id == id) {
            self.transcript.list.remeasure_items(i..i + 1);
        }
    }

    /// Opens a sent brief in full, or folds it again.
    fn toggle_brief(&mut self, key: String, message_id: &str, cx: &mut Context<Self>) {
        let open = &mut self.transcript.user.briefs_open;
        if !open.remove(&key) {
            open.insert(key);
        }
        self.remeasure_message(message_id);
        cx.notify();
    }
}

/// The panels of the briefs `m` was sent with, which have been read. A brief whose chat is
/// gone, and whose file has no header, stays a file chip.
pub(crate) fn brief_panels(
    w: &Workspace,
    m: &Message,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let chats = &AppState::get(cx).chats;
    let found: Vec<(usize, String, &Loaded)> = m
        .attachments
        .iter()
        .enumerate()
        .filter(|(_, a)| is_brief_file(a))
        .filter_map(|(i, a)| {
            let loaded = w.transcript.user.briefs.peek(&a.path)?.as_ref()?;
            let chat = chats.iter().find(|c| context_name(c) == a.name);
            if chat.is_none() && loaded.brief.writer.is_empty() {
                return None;
            }
            let title = chat.map_or_else(
                || a.name.trim_end_matches(" chat.md").to_string(),
                |c| display_title(c.title.trim()),
            );
            Some((i, title, loaded))
        })
        .collect();
    found
        .into_iter()
        .map(|(i, title, loaded)| panel(w, m, i, &title, loaded, t, cx))
        .collect()
}

/// Whether the panel of `a` is drawn for `m`, in place of its file chip.
pub(crate) fn shown_as_panel(w: &Workspace, a: &Attachment, known_chat: bool) -> bool {
    is_brief_file(a)
        && w.transcript
            .user
            .briefs
            .peek(&a.path)
            .and_then(Option::as_ref)
            .is_some_and(|l| known_chat || !l.brief.writer.is_empty())
}

fn panel(
    w: &Workspace,
    m: &Message,
    i: usize,
    title: &str,
    loaded: &Loaded,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let key = open_key(m, i);
    let id = |what: &str| SharedString::from(format!("sent-brief-{what}-{key}"));
    let expanded = w.transcript.user.briefs_open.contains(&key);
    let meta = if loaded.brief.writer.is_empty() {
        format!("~{} tokens", loaded.tokens)
    } else {
        format!("{} · ~{} tokens", loaded.brief.writer, loaded.tokens)
    };
    let fold = {
        let message_id = m.id.clone();
        let key = key.clone();
        patchwork_ui::button(id("fold"))
            .label(if expanded { "Show less" } else { "Show all" })
            .aria_expanded(expanded)
            .on_click(cx.listener(move |w, _, _, cx| {
                w.toggle_brief(key.clone(), &message_id, cx);
            }))
    };
    let lines = px(line_height(fs_sm()) * COLLAPSED_LINES);
    div()
        .id(id("panel"))
        .role(Role::Group)
        .aria_label(format!("Handoff from {title}"))
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(px(radius()))
        .bg(t.bg_panel)
        .text_size(px(fs_sm()))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(
                    icon(IconName::ChatCircle, 14.)
                        .flex_none()
                        .text_color(t.text_muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text)
                        .child(format!("Handoff from {title}")),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .font_features(tabular_figures())
                        .child(meta),
                ),
        )
        .child(
            div()
                .id(id("body"))
                .when(!expanded, |d| d.max_h(lines).overflow_hidden())
                .text_color(t.text)
                .child(markdown(loaded.brief.body.clone(), id("markdown"))),
        )
        .child(div().flex().child(fold))
        .into_any_element()
}
