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
