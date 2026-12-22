//! "Export to…" in the task tree's menu: asks where to save a chat,
//! then writes its transcript there as Markdown; and the transcript as plain text, which Ctrl+A in
//! the chat copies.

use patchwork_client::AppState;
use patchwork_ui::logos::agent_label;
use std::sync::Arc;
use gpui::{prelude::*};
use patchwork_services::core::chats::{Message, Part, Role, Chat};

use patchwork_ui::text::markdown::{plain_text, with_chips};
use patchwork_ui::text::{display_title, slug_file_name};
use crate::window::Workspace;

/// A reply as Markdown: its text and plans, with each tool call as a list line.
fn reply_markdown(msg: &Message) -> String {
    if msg.parts.is_empty() {
        return msg.text.trim().to_string();
    }
    let mut blocks: Vec<String> = Vec::new();
    for part in &msg.parts {
        match part {
            Part::Text { text } | Part::Plan { text } if !text.trim().is_empty() => {
                blocks.push(text.trim().to_string());
            }
            Part::Tool { id } => {
                let Some(tool) = msg.tools.iter().find(|t| &t.id == id) else {
                    continue;
                };
                let summary = if tool.summary.is_empty() {
                    String::new()
                } else {
                    format!(" {}", tool.summary)
                };
                let line = format!("- `{}`{summary}", tool.name);
                // Consecutive tool calls form one list.
                match blocks.last_mut() {
                    Some(last) if last.starts_with("- `") => {
                        last.push('\n');
                        last.push_str(&line);
                    }
                    _ => blocks.push(line),
                }
            }
            _ => {}
        }
    }
    blocks.join("\n\n")
}

/// The chat's turns that said something: whether the person spoke, the message as Markdown, and
/// the error it ended with, if any.
fn turns(messages: &[Arc<Message>]) -> impl Iterator<Item = (bool, String, &str)> {
    messages.iter().filter_map(|msg| {
        let user = msg.role == Role::User;
        let body = if user {
            msg.text.trim().to_string()
        } else {
            reply_markdown(msg)
        };
        let error = msg.error.as_deref().map_or("", str::trim);
        (!body.is_empty() || !error.is_empty()).then_some((user, body, error))
    })
}

/// The chat's transcript as Markdown, as it is exported and copied by Ctrl+A by default.
pub fn chat_markdown(chat: &Chat) -> String {
    let agent = agent_label(chat.agent);
    let mut out = vec![format!("# {}", display_title(&chat.title))];
    let meta = match chat
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        Some(model) => format!("Agent: {agent} · Model: `{model}`"),
        None => format!("Agent: {agent}"),
    };
    out.push(meta);
    for msg in &chat.messages {
        let user = msg.role == Role::User;
        let body = if user {
            msg.text.trim().to_string()
        } else {
            reply_markdown(msg)
        };
        let error = msg.error.as_deref().map_or("", str::trim);
        if body.is_empty() && error.is_empty() && msg.attachments.is_empty() && msg.files.is_empty()
        {
            continue;
        }
        out.push(format!("## {}", if user { "You" } else { agent }));
        if !msg.attachments.is_empty() {
            let list = msg
                .attachments
                .iter()
                .map(|a| format!("- `{}`", a.name))
                .collect::<Vec<_>>()
                .join("\n");
            out.push(format!("Attachments:\n\n{list}"));
        }
        if !body.is_empty() {
            out.push(body);
        }
        if !msg.files.is_empty() {
            let files = msg
                .files
                .iter()
                .map(|f| format!("- `{f}`"))
                .collect::<Vec<_>>()
                .join("\n");
            out.push(format!("Modified files:\n\n{files}"));
        }
        if !error.is_empty() {
            out.push(format!("> {}", error.replace('\n', "\n> ")));
        }
    }
    format!("{}\n", out.join("\n\n"))
}

/// The chat's transcript as the text it reads as, as Ctrl+A in the chat copies it.
pub fn chat_text(chat: &Chat) -> String {
    transcript_text(&chat.title, agent_label(chat.agent), &chat.messages)
}

/// The transcript of `messages` in plain text: the title, then each turn under who spoke, its
/// Markdown drawn as text without the marks it is written in.
fn transcript_text(title: &str, agent: &str, messages: &[Arc<Message>]) -> String {
    let mut out = vec![display_title(title)];
    for (user, body, error) in turns(messages) {
        out.push(if user { "You" } else { agent }.to_owned());
        // A user message is drawn with its chips as code, so it reads as the view shows it.
        let body = plain_text(&if user { with_chips(&body) } else { body });
        out.extend(
            [body, error.to_owned()]
                .into_iter()
                .filter(|b| !b.is_empty()),
        );
    }
    format!("{}\n", out.join("\n\n"))
}

impl Workspace {
    pub(crate) fn copy_chat_markdown(&mut self, id: &str, cx: &mut Context<Self>) {
        let chat = match self.core.chat(id) {
            Ok(chat) => chat,
            Err(e) => {
                log::warn!(error:% = e; "could not read the chat to copy it: {{error}}");
                AppState::set_error(cx, Some(format!("Couldn't copy the chat. {e}")));
                cx.notify();
                return;
            }
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(chat_markdown(&chat)));
    }

    pub(crate) fn export_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        let chat = match self.core.chat(id) {
            Ok(chat) => chat,
            Err(e) => {
                return log::warn!(error:% = e; "could not read the chat to export it: {{error}}");
            }
        };
        let home = patchwork_services::platform::files::paths::home_dir().unwrap_or_default();
        let name = slug_file_name(&display_title(&chat.title), "chat");
        let picked = cx.prompt_for_new_path(&home, Some(&name));
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(e)) => {
                    log::warn!(error:% = e; "could not open the save dialog: {{error}}");
                    let _ = this.update(cx, |_, cx| {
                        AppState::set_error(
                            cx,
                            Some(format!("Couldn't open the save dialog. {e}")),
                        );
                        cx.notify();
                    });
                    return;
                }
            };
            let path = path.to_string_lossy().into_owned();
            let saved = cx
                .background_spawn(async move { core.save_text_file(&path, &chat_markdown(&chat)) })
                .await;
            if let Err(e) = saved {
                log::warn!(error:% = e; "could not export the chat: {{error}}");
                let _ = this.update(cx, |_, cx| {
                    AppState::set_error(
                        cx,
                        Some(format!("Couldn't save the chat. Try another folder. {e}")),
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
