//! Markdown as the text it reads as, without the marks it is written in.

// Rust guideline compliant 2026-11-30

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// `source` as the chat draws it, in plain text: what a copy of all of it takes.
///
/// Each paragraph, heading, list item, quoted line and table row is its own line, and a code
/// block keeps its lines, as gpui-kit's plain copy lays a selection out. Emphasis, code spans,
/// link targets, list markers, quote marks and fences are left out; a link reads as its text and
/// an image as its description. A table's cells are separated by tabs.
#[must_use]
pub fn plain_text(source: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out = String::new();
    for event in Parser::new_ext(source, options) {
        match event {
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

#[cfg(test)]
mod tests {
    use super::plain_text;

    #[test]
    fn inline_marks_are_left_out() {
        assert_eq!(
            plain_text("A **bold**, _slanted_, ~~struck~~ word and `code`."),
            "A bold, slanted, struck word and code."
        );
        assert_eq!(
            plain_text("See [the docs](https://example.com) and ![a cat](cat.png)."),
            "See the docs and a cat."
        );
    }

    #[test]
    fn each_block_is_its_own_line() {
        let source = "# Title\n\nFirst line\nwraps on.\n\n- one\n- two\n  - nested\n\n1. first\n\n> quoted\n\n---\n\nEnd  \nbroken";
        assert_eq!(
            plain_text(source),
            "Title\nFirst line wraps on.\none\ntwo\nnested\nfirst\nquoted\nEnd\nbroken"
        );
    }

    #[test]
    fn code_keeps_its_lines_without_fences() {
        assert_eq!(
            plain_text("Run:\n\n```sh\ncargo test\ncargo fmt\n```\n"),
            "Run:\ncargo test\ncargo fmt"
        );
    }

    #[test]
    fn a_table_is_rows_of_tab_separated_cells() {
        assert_eq!(
            plain_text("| a | b |\n|---|---|\n| 1 | **2** |"),
            "a\tb\n1\t2"
        );
    }

    #[test]
    fn task_boxes_and_html_draw_nothing() {
        assert_eq!(plain_text("- [x] done\n- [ ] todo"), "done\ntodo");
        assert_eq!(plain_text("a <b>tag</b>"), "a tag");
        assert_eq!(plain_text(""), "");
    }
}
