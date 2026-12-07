use super::links::append_autolinks;
use super::{
    BOLD, DocAcc, GAP_SCALE, H1_SCALE, H2_SCALE, LINK, LIST_STEP_DP, MARGIN, MUTED, OpenPara,
    ParaKind, QUOTE, RichText, SCALE, StyledRun,
};

impl DocAcc {
    pub(super) fn new() -> Self {
        Self {
            text: String::new(),
            len: 0,
            block_runs: Vec::new(),
            inline_runs: Vec::new(),
            last_was_item: false,
            last_quote_depth: 0,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(super) fn push_str(&mut self, s: &str) {
        self.text.push_str(s);
        self.len += s.encode_utf16().count();
    }

    pub(super) fn push_para(&mut self, mut para: OpenPara) {
        let trimmed = para.text.trim_end();
        if trimmed.trim_start().is_empty() {
            return;
        }
        let kept = trimmed.encode_utf16().count();
        para.text.truncate(trimmed.len());
        para.runs.retain_mut(|run| {
            run.end = run.end.min(kept);
            run.start < run.end
        });

        let is_item = matches!(para.kind, ParaKind::Item { .. });
        if !self.text.is_empty() {
            if self.last_was_item && is_item && self.last_quote_depth == para.quote_depth {
                self.push_str("\n");
            } else {
                self.push_str("\n");
                let gap_start = self.len;
                self.push_str("\n");
                let gap_end = self.len;
                let shared_quote = self.last_quote_depth.min(para.quote_depth).min(3);
                for _ in 0..shared_quote {
                    self.block_runs.push(StyledRun {
                        start: gap_start,
                        end: gap_end,
                        style: QUOTE,
                        arg1: 0,
                        arg2: 0,
                        url: None,
                    });
                }
                self.block_runs.push(StyledRun {
                    start: gap_start,
                    end: gap_end,
                    style: SCALE,
                    arg1: GAP_SCALE,
                    arg2: 0,
                    url: None,
                });
            }
        }

        let para_start = self.len;
        if let ParaKind::Item { marker, .. } = &para.kind {
            self.push_str(marker);
            self.push_str(" ");
            let marker_end = self.len;
            self.block_runs.push(StyledRun {
                start: para_start,
                end: marker_end,
                style: MUTED,
                arg1: 0,
                arg2: 0,
                url: None,
            });
        }

        let body_offset = self.len;
        self.push_str(&para.text);
        let para_end = self.len;

        let quote_levels = para.quote_depth.min(3);
        for _ in 0..quote_levels {
            self.block_runs.push(StyledRun {
                start: para_start,
                end: para_end,
                style: QUOTE,
                arg1: 0,
                arg2: 0,
                url: None,
            });
        }
        if quote_levels > 0 {
            self.block_runs.push(StyledRun {
                start: para_start,
                end: para_end,
                style: MUTED,
                arg1: 0,
                arg2: 0,
                url: None,
            });
        }

        match &para.kind {
            ParaKind::Heading(level) => {
                self.block_runs.push(StyledRun {
                    start: para_start,
                    end: para_end,
                    style: BOLD,
                    arg1: 0,
                    arg2: 0,
                    url: None,
                });
                let scale = match level {
                    1 => Some(H1_SCALE),
                    2 => Some(H2_SCALE),
                    _ => None,
                };
                if let Some(scale) = scale {
                    self.block_runs.push(StyledRun {
                        start: para_start,
                        end: para_end,
                        style: SCALE,
                        arg1: scale,
                        arg2: 0,
                        url: None,
                    });
                }
            }
            ParaKind::Item { marker, depth } => {
                let first_dp = u32::try_from((*depth).min(5)).unwrap_or(5) * LIST_STEP_DP;
                let marker_chars = u32::try_from(marker.chars().count()).unwrap_or(8);
                let marker_dp = ((marker_chars + 1) * 7).clamp(16, 36);
                self.block_runs.push(StyledRun {
                    start: para_start,
                    end: para_end,
                    style: MARGIN,
                    arg1: first_dp,
                    arg2: first_dp + marker_dp,
                    url: None,
                });
            }
            ParaKind::Paragraph => {}
        }

        let mut merged_inline = para.runs;
        append_autolinks(&para.text, &mut merged_inline);
        for mut run in merged_inline {
            run.start += body_offset;
            run.end += body_offset;
            self.inline_runs.push(run);
        }

        self.last_was_item = is_item;
        self.last_quote_depth = para.quote_depth;
    }

    pub(super) fn finish(self) -> RichText {
        let mut all = self.block_runs;
        all.extend(self.inline_runs);
        encode_rich(self.text, all)
    }
}

pub(super) fn encode_rich(text: String, runs: Vec<StyledRun>) -> RichText {
    let plain_chars = text.chars().count();
    let mut encoded = Vec::with_capacity(runs.len());
    let mut links = Vec::new();
    for run in runs {
        if run.start >= run.end {
            continue;
        }
        if run.style == SCALE {
            encoded.push(format!("{},{},{},{}", run.start, run.end, SCALE, run.arg1));
        } else if run.style == MARGIN {
            encoded.push(format!(
                "{},{},{},{},{}",
                run.start, run.end, MARGIN, run.arg1, run.arg2
            ));
        } else {
            encoded.push(format!("{},{},{}", run.start, run.end, run.style));
        }
        if run.style & LINK != 0 {
            links.push(run.url.unwrap_or_default());
        }
    }
    RichText {
        text,
        runs_prop: encoded.join(";"),
        links_prop: links.join("\n"),
        plain_chars,
    }
}
