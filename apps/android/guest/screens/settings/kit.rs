//! The pieces Settings' pages are built from: Material 3 Expressive segmented groups,
//! tonal icon badges, switches, and small buttons.

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_ui::{Theme, fs_lg, fs_md, fs_sm, radius_lg, radius_sm, radius_xl};
use crate::shared::TOUCH;

use super::Page;
use super::status::Tone;
use crate::ui::{Ui as _, col, icon, icon_button, row, text};

/// The bar on a sub-page: back to the list, then `title`.
pub(super) fn sub_bar(title: &str, t: &Theme, cx: &App) -> Element {
    row()
        .h(56.0)
        .pad_h(4.0)
        .gap(4.0)
        .with_child(icon_button(
            "arrow-left",
            "Back",
            t.text,
            cx,
            |shell, cx| {
                super::open(shell, Page::Root, cx);
            },
        ))
        .with_child(
            text(title)
                .size(fs_lg())
                .bold()
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        )
}

/// `rows` as a Material 3 Expressive segmented list under `label`: large outer corners
/// (`radius_xl`), tight 2 dp gaps, and subtle inner corners (`radius_sm`) per item.
pub(super) fn group(label: &str, rows: Vec<Element>, t: &Theme) -> Element {
    let cards: Vec<Element> = rows
        .into_iter()
        .map(|entry| {
            col()
                .bg(t.bg_panel)
                .radius(radius_sm())
                .clip()
                .with_child(entry)
        })
        .collect();
    col()
        .gap(8.0)
        .with_child(
            row()
                .pad_h(8.0)
                .with_child(text(label).size(fs_sm()).bold().fg(t.accent_text)),
        )
        .with_child(
            col()
                .radius(radius_xl())
                .clip()
                .gap(2.0)
                .with_children(cards),
        )
}

/// A circular tonal container holding a leading icon.
pub(super) fn icon_badge(glyph: &str, ink: Hsla, fill: Hsla) -> Element {
    row()
        .w(40.0)
        .h(40.0)
        .justify("center")
        .align("center")
        .radius(20.0)
        .bg(fill)
        .with_child(icon(glyph, 20.0, ink))
}

/// A row: its tonal icon badge, its `title`, the `detail` lines under it, then `trailing`.
pub(super) fn item(
    glyph: &str,
    title: &str,
    detail: Vec<(String, Hsla)>,
    trailing: Vec<Element>,
    t: &Theme,
) -> Element {
    row()
        .min_h(60.0)
        .pad_h(16.0)
        .pad_v(12.0)
        .gap(14.0)
        .align("center")
        .label(title)
        .with_child(icon_badge(glyph, t.text_muted, t.bg_hover))
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .with_child(text(title).size(fs_md()).fg(t.text).lines(2))
                .with_children(
                    detail
                        .into_iter()
                        .map(|(line, ink)| text(line).size(fs_sm()).fg(ink).lines(3)),
                ),
        )
        .with_children(trailing)
}

/// A row that opens a sub-page: its leading icon badge, title, optional value, and chevron.
pub(super) fn link(
    glyph: &str,
    title: &str,
    value: Option<&str>,
    value_ink: Hsla,
    t: &Theme,
) -> Element {
    let mut trailing = Vec::with_capacity(2);
    if let Some(value) = value {
        trailing.push(text(value).size(fs_sm()).fg(value_ink).lines(1));
    }
    trailing.push(icon("caret-right", 16.0, t.text_muted));
    let label = match value {
        Some(value) => format!("{title}, {value}"),
        None => title.to_string(),
    };
    item(glyph, title, Vec::new(), trailing, t)
        .label(&label)
        .press(t.bg_hover)
}

/// A muted line of text inside a group, such as a list's empty state.
pub(super) fn note(words: impl Into<String>, ink: Hsla) -> Element {
    col()
        .pad_h(16.0)
        .pad_v(16.0)
        .with_child(text(words).size(fs_sm()).fg(ink))
}

/// The theme's foreground color for `tone`.
pub(super) fn ink(tone: Tone, t: &Theme) -> Hsla {
    match tone {
        Tone::Muted => t.text_muted,
        Tone::Success => t.success,
        Tone::Accent => t.accent_text,
        Tone::Warning => t.warning,
        Tone::Danger => t.danger,
    }
}

/// The theme's tonal surface fill for `tone`.
pub(super) fn soft_fill(tone: Tone, t: &Theme) -> Hsla {
    match tone {
        Tone::Muted => t.bg_hover,
        Tone::Success => t.success_soft(),
        Tone::Accent => t.bg_accent_soft,
        Tone::Warning => t.warning_soft,
        Tone::Danger => t.danger_soft,
    }
}

/// A Material 3 Expressive switch showing `on`.
pub(super) fn switch(on: bool, t: &Theme) -> Element {
    if on {
        row()
            .w(52.0)
            .h(32.0)
            .pad_h(4.0)
            .radius(16.0)
            .bg(t.accent)
            .justify("end")
            .align("center")
            .with_child(
                row()
                    .w(24.0)
                    .h(24.0)
                    .radius(12.0)
                    .bg(t.text_on_accent)
                    .justify("center")
                    .align("center")
                    .with_child(icon("check", 14.0, t.accent)),
            )
    } else {
        row()
            .w(52.0)
            .h(32.0)
            .pad_h(6.0)
            .radius(16.0)
            .bg(t.bg_hover)
            .border(1.5, t.border_strong)
            .justify("start")
            .align("center")
            .with_child(row().w(16.0).h(16.0).radius(8.0).bg(t.text_muted))
    }
}

/// A row titled `title` with a leading icon badge, an optional `version` on its own line, any
/// `details` lines beneath it, an optional `progress` bar under those, and an optional
/// `trailing` control at the end.
pub(super) fn version_item(
    glyph: &str,
    title: &str,
    version: Option<&str>,
    details: Vec<(String, Hsla)>,
    progress: Option<Element>,
    trailing: Option<Element>,
    t: &Theme,
) -> Element {
    let words = version
        .into_iter()
        .chain(details.iter().map(|(line, _)| line.as_str()))
        .collect::<Vec<_>>()
        .join(", ");
    let label = format!("{title}, {words}");
    row()
        .min_h(60.0)
        .pad_h(16.0)
        .pad_v(12.0)
        .gap(14.0)
        .align("center")
        .label(&label)
        .with_child(icon_badge(glyph, t.text_muted, t.bg_hover))
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .with_child(text(title).size(fs_md()).fg(t.text).lines(2))
                .with_children(
                    version
                        .map(|version| text(version).size(fs_sm()).fg(t.text_muted).lines(1))
                        .into_iter()
                        .chain(
                            details
                                .into_iter()
                                .map(|(line, ink)| text(line).size(fs_sm()).fg(ink).lines(2)),
                        ),
                )
                .with_children(progress),
        )
        .with_children(trailing)
}

/// A button of words alone, in `ink`.
pub(super) fn text_button(words: &str, ink: Hsla, t: &Theme) -> Element {
    row()
        .h(TOUCH)
        .pad_h(12.0)
        .justify("center")
        .align("center")
        .radius(radius_lg())
        .press(t.bg_hover)
        .label(words)
        .with_child(text(words).size(fs_sm()).bold().fg(ink))
}
