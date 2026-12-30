//! The pieces Settings' pages are built from: groups of rows, switches and small buttons.

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_ui::{Theme, fs_lg, fs_md, fs_sm, radius_lg};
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

/// `rows` on one surface under the group's `label`.
pub(super) fn group(label: &str, rows: Vec<Element>, t: &Theme) -> Element {
    let glyph = match label {
        "Connection" | "Devices on this Patchwork" => "devices",
        "Appearance and interaction" | "This phone" => "palette",
        "Versions and updates" => "info",
        "Protocol" => "desktop",
        "Features" => "sparkle",
        _ => "info",
    };
    col()
        .gap(8.0)
        .with_child(
            row()
                .gap(8.0)
                .with_child(icon(glyph, 16.0, t.text_muted))
                .with_child(text(label).size(fs_sm()).bold().fg(t.text_muted)),
        )
        .with_child(
            col()
                .bg(t.bg_panel)
                .radius(radius_lg())
                .clip()
                .with_children(rows),
        )
}

/// A row: its icon, its `title`, the `detail` lines under it, then `trailing`.
pub(super) fn item(
    glyph: &str,
    title: &str,
    detail: Vec<(String, Hsla)>,
    trailing: Vec<Element>,
    t: &Theme,
) -> Element {
    item_with_action(Some(glyph), title, detail, None, trailing, t)
}

/// A row like `item` without an icon.
pub(super) fn plain(
    title: &str,
    detail: Vec<(String, Hsla)>,
    trailing: Vec<Element>,
    t: &Theme,
) -> Element {
    item_with_action(None, title, detail, None, trailing, t)
}

/// A row like `plain` that opens a page: its `value`, then a chevron.
pub(super) fn link(title: &str, value: &str, value_ink: Hsla, t: &Theme) -> Element {
    plain(
        title,
        Vec::new(),
        vec![
            text(value).size(fs_sm()).fg(value_ink).lines(1),
            icon("caret-right", 16.0, t.text_muted),
        ],
        t,
    )
    .label(&format!("{title}, {value}"))
    .press(t.bg_hover)
}

/// A row like `item`, with `action` under the detail lines, aligned with the title.
pub(super) fn item_with_action(
    glyph: Option<&str>,
    title: &str,
    detail: Vec<(String, Hsla)>,
    action: Option<Element>,
    trailing: Vec<Element>,
    t: &Theme,
) -> Element {
    let action = action.map(|action| row().pad_top(8.0).with_child(action));
    row()
        .min_h(56.0)
        .pad_h(14.0)
        .pad_v(10.0)
        .gap(12.0)
        .align("center")
        .label(title)
        .with_children(glyph.map(|glyph| icon(glyph, 20.0, t.text_muted)))
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .with_child(text(title).size(fs_md()).fg(t.text).lines(2))
                .with_children(
                    detail
                        .into_iter()
                        .map(|(line, ink)| text(line).size(fs_sm()).fg(ink).lines(3)),
                )
                .with_children(action),
        )
        .with_children(trailing)
}

/// A muted line of text inside a group, such as a list's empty state.
pub(super) fn note(words: impl Into<String>, ink: Hsla) -> Element {
    col()
        .pad_h(14.0)
        .pad_v(14.0)
        .with_child(text(words).size(fs_sm()).fg(ink))
}

/// The theme's color for `tone`.
pub(super) fn ink(tone: Tone, t: &Theme) -> Hsla {
    match tone {
        Tone::Muted => t.text_muted,
        Tone::Success => t.success,
        Tone::Accent => t.accent_text,
        Tone::Warning => t.warning,
        Tone::Danger => t.danger,
    }
}

/// A switch showing `on`.
pub(super) fn switch(on: bool, t: &Theme) -> Element {
    let (track, knob, side) = if on {
        (t.accent, t.text_on_accent, "end")
    } else {
        (t.bg_hover, t.text_muted, "start")
    };
    row()
        .w(44.0)
        .h(26.0)
        .pad_h(3.0)
        .radius(13.0)
        .bg(track)
        .justify(side)
        .align("center")
        .with_child(row().w(20.0).h(20.0).radius(10.0).bg(knob))
}

/// A row titled `title` over one line: `version`, then `detail` in `detail_ink`.
pub(super) fn version_item(
    title: &str,
    version: &str,
    detail: &str,
    detail_ink: Hsla,
    t: &Theme,
) -> Element {
    row()
        .min_h(56.0)
        .pad_h(14.0)
        .pad_v(10.0)
        .align("center")
        .label(&format!("{title}, {version}, {detail}"))
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .with_child(text(title).size(fs_md()).fg(t.text).lines(2))
                .with_child(
                    row()
                        .with_child(
                            text(format!("{version} \u{b7} "))
                                .size(fs_sm())
                                .fg(t.text_muted)
                                .lines(1),
                        )
                        .with_child(text(detail).size(fs_sm()).fg(detail_ink).lines(2).grow(1.0)),
                ),
        )
}

/// A button of words alone, in `ink`.
pub(super) fn text_button(words: &str, ink: Hsla, t: &Theme) -> Element {
    row()
        .h(TOUCH)
        .pad_h(10.0)
        .justify("center")
        .align("center")
        .radius(radius_lg())
        .press(t.bg_hover)
        .label(words)
        .with_child(text(words).size(fs_sm()).bold().fg(ink))
}
