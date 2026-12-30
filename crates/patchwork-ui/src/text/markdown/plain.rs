//! Markdown as the text it reads as, without the marks it is written in.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// `source` as the chat draws it, in plain text: what a copy of all of it takes.
///
/// Each paragraph, heading, list item, quoted line and table row is its own line, and a code
/// block keeps its lines, as quilt-base's plain copy lays a selection out. Emphasis, code spans,
/// link targets, list markers, quote marks and fences are left out; a link reads as its text and
/// an image as its description. A table's cells are separated by tabs.
#[must_use]
pub fn plain_text(source: &str) -> String {
    extract_text(source, false)
}

/// Plain text as rendered for off-screen find-in-chat, omitting hidden `choices` blocks.
pub(super) fn searchable_text(source: &str) -> String {
    extract_text(source, true)
}

fn extract_text(source: &str, skip_choices: bool) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out = String::new();
    let mut in_choices = false;
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang)))
                if skip_choices && lang.trim() == "choices" =>
            {
                in_choices = true;
            }
            Event::End(TagEnd::CodeBlock) if in_choices => {
                in_choices = false;
            }
            _ if in_choices => {}
            Event::Text(text) | Event::Code(text) | Event::InlineMath(text) => {
                out.push_str(&text);
            }
            Event::DisplayMath(text) => {
                end_line(&mut out);
                out.push_str(&text);
                end_line(&mut out);
            }
            Event::SoftBreak => out.push(' '),
            Event::HardBreak => out.push('\n'),
            Event::Start(Tag::TableCell) if !out.ends_with('\n') && !out.is_empty() => {
                out.push('\t');
            }
            // A block starts and ends on a line of its own.
            Event::Start(
                Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::CodeBlock(_)
                | Tag::Item
                | Tag::TableHead
                | Tag::TableRow,
            )
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::CodeBlock
                | TagEnd::Item
                | TagEnd::TableHead
                | TagEnd::TableRow,
            )
            | Event::Rule => end_line(&mut out),
            // Raw HTML, footnote marks and the rest draw no text of their own.
            _ => {}
        }
    }
    out.trim_end().to_owned()
}

/// Ends the line being written, unless it is empty.
fn end_line(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}
