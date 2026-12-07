use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::doc::encode_rich;
use super::links::{append_autolinks, is_openable_url};
use super::{BOLD, CODE, ITALIC, LINK, RichText, STRIKE, StyledRun};

pub(super) fn parse_inline(source: &str) -> RichText {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut text = String::new();
    let mut len = 0usize;
    let mut runs: Vec<StyledRun> = Vec::new();
    let mut bold = 0usize;
    let mut italic = 0usize;
    let mut strike = 0usize;
    let mut links: Vec<(usize, String)> = Vec::new();
    let mut need_break = false;

    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => {
                links.push((len, dest_url.to_string()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((start, url)) = links.pop()
                    && is_openable_url(&url)
                    && len > start
                {
                    runs.push(StyledRun {
                        start,
                        end: len,
                        style: LINK,
                        arg1: 0,
                        arg2: 0,
                        url: Some(url),
                    });
                }
            }
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::Item) => {
                if need_break && !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                    len += 1;
                }
                need_break = false;
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => {
                need_break = true;
            }
            Event::Code(piece) => {
                let mut style = CODE;
                if bold > 0 {
                    style |= BOLD;
                }
                if italic > 0 {
                    style |= ITALIC;
                }
                if strike > 0 {
                    style |= STRIKE;
                }
                let start = len;
                text.push_str(&piece);
                len += piece.encode_utf16().count();
                if len > start {
                    runs.push(StyledRun {
                        start,
                        end: len,
                        style,
                        arg1: 0,
                        arg2: 0,
                        url: None,
                    });
                }
            }
            Event::Text(piece) | Event::Html(piece) | Event::InlineHtml(piece) => {
                let mut style = 0;
                if bold > 0 {
                    style |= BOLD;
                }
                if italic > 0 {
                    style |= ITALIC;
                }
                if strike > 0 {
                    style |= STRIKE;
                }
                let start = len;
                text.push_str(&piece);
                len += piece.encode_utf16().count();
                if style != 0 && len > start {
                    match runs.last_mut() {
                        Some(last)
                            if last.end == start && last.style == style && last.url.is_none() =>
                        {
                            last.end = len;
                        }
                        _ => runs.push(StyledRun {
                            start,
                            end: len,
                            style,
                            arg1: 0,
                            arg2: 0,
                            url: None,
                        }),
                    }
                }
            }
            Event::SoftBreak => {
                text.push(' ');
                len += 1;
            }
            Event::HardBreak => {
                text.push('\n');
                len += 1;
            }
            _ => {}
        }
    }

    let trimmed = text.trim_end();
    let kept = trimmed.encode_utf16().count();
    text.truncate(trimmed.len());
    runs.retain_mut(|run| {
        run.end = run.end.min(kept);
        run.start < run.end
    });
    append_autolinks(&text, &mut runs);
    encode_rich(text, runs)
}
