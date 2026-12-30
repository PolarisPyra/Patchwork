//! How a shell's screen is drawn: its rows of styled cells, the selection over them and the
//! cursor, in the colours xterm gives them.

use std::collections::HashMap;
use std::ops::Range;

use gpui::{FontStyle, HighlightStyle, Hsla, StyledText, UnderlineStyle, div, prelude::*, px, rgb};
use patchwork_client::local::core::settings::{CursorStyle, TerminalSettings};

use super::input::ensure_contrast;
use crate::dock::terminal::Metrics;
use patchwork_ui::Theme;

/// The ANSI colors for the dark and light themes.
const ANSI_DARK: [u32; 16] = [
    0x0000_0000,
    0x00cd_3131,
    0x000d_bc79,
    0x00e5_e510,
    0x0024_72c8,
    0x00bc_3fbc,
    0x0011_a8cd,
    0x00e5_e5e5,
    0x0066_6666,
    0x00f1_4c4c,
    0x0023_d18b,
    0x00f5_f543,
    0x003b_8eea,
    0x00d6_70d6,
    0x0029_b8db,
    0x00e5_e5e5,
];
const ANSI_LIGHT: [u32; 16] = [
    0x0000_0000,
    0x00cd_3131,
    0x0010_7c10,
    0x0094_9800,
    0x0004_51a5,
    0x00bc_05bc,
    0x0005_98bc,
    0x0055_5555,
    0x0066_6666,
    0x00f1_4c4c,
    0x0014_ce14,
    0x00b5_ba00,
    0x003b_8eea,
    0x00d6_70d6,
    0x0029_b8db,
    0x00a5_a5a5,
];

/// How strongly the selection tints the cells under it, over the accent colour, as xterm's
/// `selectionBackground` is set in the web terminal.
const SELECTION_ALPHA: f32 = 0.35;

/// The amber a find match is marked in, and how strongly: the current match more than the rest.
const MATCH_RGB: u32 = 0x00f0_be3c;
const MATCH_ALPHA: f32 = 0.35;
const CURRENT_MATCH_ALPHA: f32 = 0.7;

/// What a double click stops a word at, xterm's `wordSeparator`.
const WORD_SEPARATORS: &str = " ()[]{}',\"`";

/// The selection, first cell first.
pub(crate) fn ordered<T: Ord>((a, b): (T, T)) -> (T, T) {
    if a <= b { (a, b) } else { (b, a) }
}

/// The word, or run of separators, around `cell`, as a selection.
pub(crate) fn word_at(screen: &vt100::Screen, (row, col): (u16, u16)) -> ((u16, u16), (u16, u16)) {
    let cols = screen.size().1;
    let separator = |c: u16| {
        screen.cell(row, c).is_none_or(|cell| {
            let s = cell.contents();
            s.is_empty() || s.chars().all(|ch| WORD_SEPARATORS.contains(ch))
        })
    };
    let kind = separator(col);
    let mut from = col;
    while from > 0 && separator(from - 1) == kind {
        from -= 1;
    }
    let mut to = col + 1;
    while to < cols && separator(to) == kind {
        to += 1;
    }
    ((row, from), (row, to))
}

/// The whole of `row`, as a selection.
pub(crate) fn line_at(screen: &vt100::Screen, row: u16) -> ((u16, u16), (u16, u16)) {
    ((row, 0), (row, screen.size().1))
}

/// Maximum distinct cell attribute styles kept cached across frames before clearing.
const MAX_CACHED_STYLES: usize = 512;

fn pack_color(color: vt100::Color) -> u64 {
    match color {
        vt100::Color::Default => 0,
        vt100::Color::Idx(i) => (1 << 24) | u64::from(i),
        vt100::Color::Rgb(r, g, b) => {
            (2 << 24) | (u64::from(r) << 16) | (u64::from(g) << 8) | u64::from(b)
        }
    }
}

/// A cell's attributes, which runs of equal ones share.
#[derive(Clone, Copy, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate attribute of a terminal cell"
)]
struct Attrs {
    fg: vt100::Color,
    bg: vt100::Color,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Attrs {
    fn of(cell: &vt100::Cell) -> Self {
        Self {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }

    fn key(self) -> u64 {
        let flags = u64::from(self.bold)
            | (u64::from(self.dim) << 1)
            | (u64::from(self.italic) << 2)
            | (u64::from(self.underline) << 3)
            | (u64::from(self.inverse) << 4);
        pack_color(self.fg) | (pack_color(self.bg) << 26) | (flags << 52)
    }

    fn plain(&self) -> bool {
        *self
            == Self {
                fg: vt100::Color::Default,
                bg: vt100::Color::Default,
                bold: false,
                dim: false,
                italic: false,
                underline: false,
                inverse: false,
            }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StyleCacheKey {
    fg: [u32; 4],
    bg: [u32; 4],
    contrast: u32,
    bright_bold: bool,
    bold_weight: u32,
}

impl StyleCacheKey {
    fn new(t: &Theme, settings: &TerminalSettings, metrics: &Metrics) -> Self {
        let bits = |c: Hsla| [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()];
        Self {
            fg: bits(t.text),
            bg: bits(t.bg_editor),
            contrast: settings.minimum_contrast_ratio.to_bits(),
            bright_bold: settings.draw_bold_text_in_bright_colors,
            bold_weight: metrics.bold.0.to_bits(),
        }
    }
}

/// Resolved terminal cell styles cached across runs and frames for the active theme and settings.
#[derive(Default)]
pub(crate) struct StyleCache {
    key: Option<StyleCacheKey>,
    palette: Option<Palette>,
    styles: HashMap<u64, HighlightStyle>,
}

impl StyleCache {
    fn prepare(&mut self, t: &Theme, settings: &TerminalSettings, metrics: &Metrics) -> Hsla {
        let key = StyleCacheKey::new(t, settings, metrics);
        if self.key != Some(key) {
            self.key = Some(key);
            self.palette = Some(Palette::new(t, settings.minimum_contrast_ratio));
            self.styles.clear();
        }
        self.palette.as_ref().expect("palette initialized above").fg
    }

    fn style(&mut self, attrs: Attrs, bright_bold: bool, metrics: &Metrics) -> HighlightStyle {
        let key = attrs.key();
        if let Some(style) = self.styles.get(&key) {
            return *style;
        }
        let style = self
            .palette
            .as_ref()
            .expect("StyleCache::prepare called before style")
            .style(attrs, bright_bold, metrics);
        if self.styles.len() >= MAX_CACHED_STYLES {
            self.styles.clear();
        }
        self.styles.insert(key, style);
        style
    }
}

struct Palette {
    ansi: [Hsla; 16],
    fg: Hsla,
    bg: Hsla,
    /// `minimumContrastRatio`: coloured text is lightened or darkened until it reads this well.
    contrast: f32,
}

impl Palette {
    fn new(t: &Theme, contrast: f32) -> Self {
        let dark = t.bg_editor.l < 0.5;
        let ansi = if dark { ANSI_DARK } else { ANSI_LIGHT }.map(|c| rgb(c).into());
        Self {
            ansi,
            fg: t.text,
            bg: t.bg_editor,
            contrast,
        }
    }

    fn color(&self, color: vt100::Color, default: Hsla) -> Hsla {
        match color {
            vt100::Color::Default => default,
            vt100::Color::Idx(i) if i < 16 => self.ansi[i as usize],
            vt100::Color::Idx(i) if i < 232 => {
                let n = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * u32::from(v) };
                rgb(level(n / 36) << 16 | level((n / 6) % 6) << 8 | level(n % 6)).into()
            }
            vt100::Color::Idx(i) => {
                let v = 8 + 10 * (u32::from(i) - 232);
                rgb(v << 16 | v << 8 | v).into()
            }
            vt100::Color::Rgb(r, g, b) => {
                rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)).into()
            }
        }
    }

    fn style(&self, a: Attrs, bright_bold: bool, metrics: &Metrics) -> HighlightStyle {
        let fg_index = match a.fg {
            vt100::Color::Idx(i) if a.bold && bright_bold && i < 8 => vt100::Color::Idx(i + 8),
            fg => fg,
        };
        let (mut fg, mut bg) = (self.color(fg_index, self.fg), self.color(a.bg, self.bg));
        if a.inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        if self.contrast > 1. {
            fg = ensure_contrast(fg, bg, self.contrast);
        }
        if a.dim {
            fg.a *= 0.5;
        }
        HighlightStyle {
            color: Some(fg),
            background_color: (a.inverse || a.bg != vt100::Color::Default).then_some(bg),
            font_weight: a.bold.then_some(metrics.bold),
            font_style: a.italic.then_some(FontStyle::Italic),
            underline: a.underline.then_some(UnderlineStyle {
                thickness: px(1.),
                color: Some(fg),
                wavy: false,
            }),
            ..Default::default()
        }
    }
}

/// One row of the screen as text, with its styled runs.
fn row_text(
    screen: &vt100::Screen,
    row: u16,
    cols: u16,
    cache: &mut StyleCache,
    bright_bold: bool,
    metrics: &Metrics,
) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut text = String::new();
    let mut runs: Vec<(Range<usize>, Attrs)> = Vec::new();
    for col in 0..cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let start = text.len();
        if cell.has_contents() {
            text.push_str(cell.contents());
        } else {
            text.push(' ');
        }
        let attrs = Attrs::of(cell);
        if attrs.plain() {
            continue;
        }
        match runs.last_mut() {
            Some((range, last)) if range.end == start && *last == attrs => range.end = text.len(),
            _ => runs.push((start..text.len(), attrs)),
        }
    }
    // Trailing blanks with nothing to show are left off.
    let kept = runs.last().map_or(0, |(r, _)| r.end);
    let trimmed = text.trim_end_matches(' ').len().max(kept);
    text.truncate(trimmed);
    let runs = runs
        .into_iter()
        .map(|(range, attrs)| (range, cache.style(attrs, bright_bold, metrics)))
        .collect();
    (text, runs)
}

/// Draws `screen`: its rows, the selection's spans and the find matches' spans, each a row and
/// the columns it covers, and the cursor. A match's flag says it is the current one.
#[expect(
    clippy::too_many_arguments,
    reason = "each is a separate input to one drawing, passed straight from the view"
)]
pub(crate) fn draw_screen(
    screen: &vt100::Screen,
    selection: &[(u16, u16, u16)],
    matches: &[(u16, u16, u16, bool)],
    metrics: &Metrics,
    settings: &TerminalSettings,
    cache: &mut StyleCache,
    focused: bool,
    cursor_shown: bool,
    t: &Theme,
) -> impl IntoElement + use<> {
    let (rows, cols) = screen.size();
    let default_fg = cache.prepare(t, settings, metrics);
    let (cell_w, line_h) = (metrics.cell_w, metrics.line_h);
    let lines: Vec<_> = (0..rows)
        .map(|row| {
            let (text, runs) = row_text(
                screen,
                row,
                cols,
                cache,
                settings.draw_bold_text_in_bright_colors,
                metrics,
            );
            div()
                .h(px(line_h))
                .whitespace_nowrap()
                .child(StyledText::new(text).with_highlights(runs))
        })
        .collect();
    let selection = selection.iter().map(|&(row, from, to)| {
        div()
            .absolute()
            .top(px(f32::from(row) * line_h))
            .left(px(f32::from(from) * cell_w))
            .w(px(f32::from(to.saturating_sub(from)) * cell_w))
            .h(px(line_h))
            .bg(t.accent.opacity(SELECTION_ALPHA))
    });
    let matches = matches.iter().map(|&(row, from, to, current)| {
        let mut color: Hsla = rgb(MATCH_RGB).into();
        color.a = if current {
            CURRENT_MATCH_ALPHA
        } else {
            MATCH_ALPHA
        };
        div()
            .absolute()
            .top(px(f32::from(row) * line_h))
            .left(px(f32::from(from) * cell_w))
            .w(px(f32::from(to.saturating_sub(from)) * cell_w))
            .h(px(line_h))
            .bg(color)
    });
    // The cursor is drawn in the accent colour, as the web terminal's is.
    let cursor_color = t.accent;
    let cursor = (cursor_shown && !screen.hide_cursor() && screen.scrollback() == 0).then(|| {
        let (row, col) = screen.cursor_position();
        let under = screen
            .cell(row, col)
            .filter(|c| c.has_contents())
            .map(|c| c.contents().to_string())
            .unwrap_or_default();
        let at = div()
            .absolute()
            .top(px(f32::from(row) * line_h))
            .left(px(f32::from(col) * cell_w))
            .h(px(line_h));
        match settings.cursor_style {
            CursorStyle::Line => at
                .w(px(settings.cursor_width.max(1) as f32))
                .bg(cursor_color),
            CursorStyle::Underline => at.w(px(cell_w)).child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h_0p5()
                    .bg(cursor_color),
            ),
            CursorStyle::Block if focused => at
                .w(px(cell_w))
                .bg(cursor_color)
                .text_color(t.bg_editor)
                .child(under),
            CursorStyle::Block => at.w(px(cell_w)).border_1().border_color(cursor_color),
        }
    });
    div()
        .relative()
        .font_family(metrics.family.clone())
        .text_size(metrics.size)
        .line_height(px(line_h))
        .font_weight(metrics.weight)
        .text_color(default_fg)
        .children(matches)
        .children(selection)
        .child(div().flex().flex_col().children(lines))
        .children(cursor)
}
