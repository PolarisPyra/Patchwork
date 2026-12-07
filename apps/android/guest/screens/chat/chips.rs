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

use crate::ui::markdown::web_url_ranges;
use crate::ui::{Ui as _, argb, color};

const LINK: u8 = 8;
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

fn runs_and_links(text: &str, chats: &[String], cx: &App) -> (String, String) {
    let t = theme(cx);
    let mut runs = Vec::new();
    let mut links = Vec::new();
    let mut base = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let mut spans = chat_spans(line, chats);
        for (range, sigil) in chip_spans(line, n == 0) {
            if free(&spans, &range) {
                spans.push((range, sigil));
            }
        }
        let mut items: Vec<(Range<usize>, Option<char>)> =
            spans.iter().map(|(r, s)| (r.clone(), Some(*s))).collect();
        for (start, end) in web_url_ranges(line) {
            let range = start..end;
            if free(&spans, &range) {
                items.push((range, None));
            }
        }
        items.sort_by_key(|(r, _)| r.start);
        for (range, sigil) in items {
            let start = base + line[..range.start].encode_utf16().count();
            let end = start + line[range.clone()].encode_utf16().count();
            if let Some(sigil) = sigil {
                let (ink, background) = t.chip(sigil);
                runs.push(format!(
                    "{start},{end},{CHIP},{},{}",
                    argb(ink),
                    argb(background)
                ));
            } else {
                runs.push(format!("{start},{end},{LINK}"));
                links.push(line[range].to_owned());
            }
        }
        base += line.encode_utf16().count();
    }
    (runs.join(";"), links.join("\n"))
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

pub(super) fn with_chips(element: Element, text: &str, chats: &[String], cx: &App) -> Element {
    let t = theme(cx);
    let (runs, links) = runs_and_links(text, chats, cx);
    let mut el = element.prop("runs", runs).prop("chip_radius", radius_sm());
    if !links.is_empty() {
        el = el
            .prop("links", links)
            .prop("link_color", color(t.accent_text));
    }
    el
}
