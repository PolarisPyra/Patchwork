use super::{CODE, LINK, StyledRun};

pub(crate) fn is_openable_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")
}

pub(crate) fn web_url_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut word_start: Option<usize> = None;
    for (ix, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (ch.is_whitespace(), word_start) {
            (false, None) => word_start = Some(ix),
            (true, Some(start)) => {
                word_start = None;
                let mut raw = &text[start..ix];
                while let Some(last) = raw.chars().next_back() {
                    if ".,!?;:".contains(last) {
                        raw = &raw[..raw.len() - last.len_utf8()];
                    } else if last == ')' && raw.matches(')').count() > raw.matches('(').count() {
                        raw = &raw[..raw.len() - 1];
                    } else {
                        break;
                    }
                }
                if (raw.starts_with("https://") || raw.starts_with("http://"))
                    && raw.len() > "http://a".len()
                    && !raw.contains(['<', '>'])
                {
                    out.push((start, start + raw.len()));
                }
            }
            _ => {}
        }
    }
    out
}

pub(super) fn append_autolinks(text: &str, runs: &mut Vec<StyledRun>) {
    for (byte_start, byte_end) in web_url_ranges(text) {
        let start = text[..byte_start].encode_utf16().count();
        let end = start + text[byte_start..byte_end].encode_utf16().count();
        let overlaps = runs
            .iter()
            .any(|r| (r.style & (CODE | LINK)) != 0 && r.start < end && r.end > start);
        if !overlaps {
            runs.push(StyledRun {
                start,
                end,
                style: LINK,
                arg1: 0,
                arg2: 0,
                url: Some(text[byte_start..byte_end].to_owned()),
            });
        }
    }
}
