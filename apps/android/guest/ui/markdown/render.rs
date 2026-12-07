use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_ui::{fs_sm, radius_sm, theme};
use pulldown_cmark::Alignment;

use super::{RichText, TableData};
use crate::ui::{Ui as _, col, color, row, scroll, text};

pub(super) fn rich_text_element(
    rich: &RichText,
    size: f32,
    fg: Hsla,
    bold: bool,
    selectable: bool,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let mut el = text(rich.text.clone()).size(size).fg(fg);
    if bold {
        el = el.bold();
    }
    if selectable {
        el = el.prop("selectable", true);
    }
    if !rich.runs_prop.is_empty() {
        el = el
            .prop("runs", rich.runs_prop.clone())
            .prop("links", rich.links_prop.clone())
            .prop("link_color", color(t.accent_text))
            .prop("code_background", color(crate::shared::lit(t)))
            .prop("muted_color", color(t.text_muted))
            .prop("quote_color", color(t.border_strong));
    }
    el
}

pub(super) fn align_prop(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Center => "center",
        Alignment::Right => "end",
        Alignment::None | Alignment::Left => "start",
    }
}

pub(super) fn render_table(table: &TableData, selectable: bool, cx: &App) -> Element {
    let t = theme(cx);
    let cols = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
    if cols == 0 {
        return col();
    }
    let mut widths = vec![68.0_f32; cols];
    for (c, cell) in table.headers.iter().enumerate() {
        if let Some(w) = widths.get_mut(c) {
            let chars = f32::from(u16::try_from(cell.plain_chars.min(200)).unwrap_or(200));
            *w = w.max((chars * 8.5 + 24.0).clamp(68.0, 220.0));
        }
    }
    for row_cells in &table.rows {
        for (c, cell) in row_cells.iter().enumerate() {
            if let Some(w) = widths.get_mut(c) {
                let chars = f32::from(u16::try_from(cell.plain_chars.min(200)).unwrap_or(200));
                *w = w.max((chars * 8.5 + 24.0).clamp(68.0, 220.0));
            }
        }
    }
    let mut grid = col().bg(t.bg_editor).radius(radius_sm()).clip();
    if !table.headers.is_empty() {
        let mut head = row().bg(t.bg_panel).align("start");
        for (c, &w) in widths.iter().enumerate() {
            let align = table.alignments.get(c).copied().unwrap_or(Alignment::None);
            let cell_el = match table.headers.get(c) {
                Some(cell) => rich_text_element(cell, fs_sm(), t.text, true, selectable, cx)
                    .prop("text_align", align_prop(align)),
                None => text("").size(fs_sm()),
            };
            head = head.with_child(col().w(w).pad_h(10.0).pad_v(8.0).with_child(cell_el));
        }
        grid = grid.with_child(head);
    }
    for (r, row_cells) in table.rows.iter().enumerate() {
        let mut line = row().align("start");
        if r % 2 == 1 {
            line = line.bg(t.bg_hover);
        }
        for (c, &w) in widths.iter().enumerate() {
            let align = table.alignments.get(c).copied().unwrap_or(Alignment::None);
            let cell_el = match row_cells.get(c) {
                Some(cell) => rich_text_element(cell, fs_sm(), t.text, false, selectable, cx)
                    .prop("text_align", align_prop(align)),
                None => text("").size(fs_sm()),
            };
            line = line.with_child(col().w(w).pad_h(10.0).pad_v(8.0).with_child(cell_el));
        }
        grid = grid.with_child(line);
    }
    scroll()
        .prop("axis", "horizontal")
        .prop("grow", 0.0_f32)
        .with_child(grid)
}
