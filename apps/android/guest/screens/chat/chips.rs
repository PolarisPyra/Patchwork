//! The chips of what the person types and sends: `/goal` as the first word, `$skill`, `&agent`,
//! `@path` and a chat named with `#`, each in the colors Patchwork for PC draws it in.

// Rust guideline compliant 2026-10-09

use std::ops::Range;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::text::display_title;
use patchwork_design_theme::text::markdown::chip_spans;
use patchwork_design_theme::{radius_sm, theme};
use patchwork_protocol::messages::Message;

use super::mention::context_name;

use crate::ui::{Ui as _, argb};

/// The style Java reads as a chip, with its ink and background after it.
const CHIP: u8 = 32;

/// Where each of `chats`, a chat's `# Title`, stands in `line` as a word of its own.
fn chat_spans(line: &str, chats: &[String]) -> Vec<(Range<usize>, char)> {
    let mut spans: Vec<(Range<usize>, char)> = Vec::new();
    for name in chats.iter().filter(|n| !n.is_empty()) {
        for (start, _) in line.match_indices(name.as_str()) {
            let end = start + name.len();
            let before = line[..start]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            let after = line[end..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || ".,!?;:)".contains(c));
            if before && after && free(&spans, &(start..end)) {
                spans.push((start..end, '#'));
            }
        }
    }
    spans
}

/// Whether `range` overlaps none of `spans`.
fn free(spans: &[(Range<usize>, char)], range: &Range<usize>) -> bool {
    spans
        .iter()
        .all(|(s, _)| s.end <= range.start || s.start >= range.end)
}

/// The chips of `text`, naming `chats`, as runs Java reads: `start,end,style,ink,background` in
/// UTF-16 units, joined by `;`.
fn runs(text: &str, chats: &[String], cx: &App) -> String {
    let t = theme(cx);
    let mut runs = Vec::new();
    let mut base = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let mut spans = chat_spans(line, chats);
        for (range, sigil) in chip_spans(line, n == 0) {
            if free(&spans, &range) {
                spans.push((range, sigil));
            }
        }
        spans.sort_by_key(|(r, _)| r.start);
        for (range, sigil) in spans {
            let start = base + line[..range.start].encode_utf16().count();
            let end = start + line[range].encode_utf16().count();
            let (ink, background) = t.chip(sigil);
            runs.push(format!(
                "{start},{end},{CHIP},{},{}",
                argb(ink),
                argb(background)
            ));
        }
        base += line.encode_utf16().count();
    }
    runs.join(";")
}

/// The chats message `m` sent along, each as the `# Title` it was mentioned by.
pub(super) fn sent_chats(m: &Message, cx: &App) -> Vec<String> {
    let session = Session::get(cx);
    m.attachments
        .iter()
        .map(String::as_str)
        .filter(|name| name.ends_with(" chat.md"))
        .map(
            |name| match session.chats.list.iter().find(|c| context_name(c) == name) {
                Some(chat) => format!("# {}", display_title(chat.title.trim())),
                None => format!("# {}", name.trim_end_matches(" chat.md")),
            },
        )
        .collect()
}

/// `element`, a text or a field showing `text`, with its chips drawn, `chats` among them.
pub(super) fn with_chips(element: Element, text: &str, chats: &[String], cx: &App) -> Element {
    element
        .prop("runs", runs(text, chats, cx))
        .prop("chip_radius", radius_sm())
}
