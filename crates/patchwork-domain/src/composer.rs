use std::borrow::Cow;
use std::fmt::Write as _;

pub const CHAT_CONTEXT_LIMIT: usize = 60_000;

#[derive(Debug, Clone, Copy)]
pub struct ChatContextHeader<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub agent_label: &'a str,
    pub project: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct ChatContextMessage<'a> {
    pub from_user: bool,
    pub text: Cow<'a, str>,
    pub files: &'a [String],
}

/// The file a chat brought into a message is attached as.
///
/// It leaves out the characters an upload's name drops (`:`, `*`, `?`, `"`, `<`, `>`, `|`
/// and control characters), so the name stays the one the attached file is saved under and a
/// sent message can find the chat by it.
#[must_use]
pub fn chat_context_filename(display_title: &str) -> String {
    let title: String = display_title
        .replace(['/', '\\'], "-")
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let title = title.trim().trim_start_matches('.');
    format!(
        "{} chat.md",
        if title.is_empty() { "Untitled" } else { title }
    )
}

/// The `@name` a file, or `@name/` a folder, is written as in a message's text; `None`
/// for a picture, which is shown above the text instead.
#[must_use]
pub fn attachment_mention(a: &crate::chats::Attachment) -> Option<String> {
    match a.kind {
        crate::chats::AttachmentKind::File => Some(format!("@{}", a.name)),
        crate::chats::AttachmentKind::Folder => Some(format!("@{}/", a.name)),
        crate::chats::AttachmentKind::Image => None,
    }
}

/// Whether `text` holds `mention` as words of their own.
///
/// It stands after the start of a line or a space, and before the end, a space or
/// punctuation.
#[must_use]
pub fn mentions(text: &str, mention: &str) -> bool {
    !mention.is_empty()
        && text.match_indices(mention).any(|(start, _)| {
            let end = start + mention.len();
            text[..start]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace)
                && text[end..]
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || ".,!?;:)".contains(c))
        })
}

#[must_use]
pub fn format_chat_context(
    header: &ChatContextHeader<'_>,
    messages: Option<&[ChatContextMessage<'_>]>,
) -> String {
    let mut head = format!(
        "# Context from the chat \"{}\"\n\nChat id: {}\nAgent: {}\n",
        header.title, header.id, header.agent_label
    );
    if let Some(project) = header.project {
        let _ = writeln!(head, "Project: {project}");
    }
    let Some(messages) = messages else {
        head.push_str(
            "\nIts messages were not loaded yet; read_chat with this chat id reads them.\n",
        );
        return head;
    };
    let blocks: Vec<String> = messages
        .iter()
        .filter_map(|m| {
            let trimmed = m.text.trim();
            if trimmed.is_empty() {
                return None;
            }
            let from = if m.from_user { "Person" } else { "Agent" };
            let mut block = format!("\n## {from}\n\n{trimmed}\n");
            if !m.files.is_empty() {
                let _ = writeln!(block, "\nFiles changed: {}", m.files.join(", "));
            }
            Some(block)
        })
        .collect();
    let mut budget = CHAT_CONTEXT_LIMIT.saturating_sub(head.len());
    let first = blocks.first();
    if let Some(first) = first {
        budget = budget.saturating_sub(first.len());
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut skipped = false;
    for block in blocks.iter().skip(1).rev() {
        if block.len() > budget {
            skipped = true;
            break;
        }
        budget -= block.len();
        kept.push(block);
    }
    let mut out = head;
    if let Some(first) = first {
        out.push_str(first);
    }
    if skipped {
        out.push_str("\n(Earlier messages left out.)\n");
    }
    for block in kept.into_iter().rev() {
        out.push_str(block);
    }
    out
}

#[must_use]
pub fn join_draft_paragraphs(first: &str, second: &str) -> String {
    let first = first.trim_end();
    let second = second.trim();
    if first.trim().is_empty() {
        second.to_string()
    } else if second.is_empty() {
        first.to_string()
    } else {
        format!("{first}\n\n{second}")
    }
}
