//! The pieces Settings' pages are built from: groups of rows, switches and small buttons.

// Rust guideline compliant 2026-10-09

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_design_theme::{Theme, fs_lg, fs_md, fs_sm, radius_lg};
use patchwork_mobile::shared::{CONTROL_RADIUS, TOUCH};

use super::Page;
use super::status::Tone;
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon, icon_button, row, text};

/// How tall a small button stands.
const SMALL_H: f32 = 36.0;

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
    col()
        .gap(8.0)
        .with_child(text(label).size(fs_sm()).bold().fg(t.text_muted).pad_h(4.0))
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
    row()
        .min_h(56.0)
        .pad_h(14.0)
        .pad_v(10.0)
        .gap(12.0)
        .align("center")
        .label(title)
        .with_child(icon(glyph, 20.0, t.text_muted))
        .with_child(
            col()
                .grow(1.0)
                .gap(2.0)
                .with_child(text(title).size(fs_md()).fg(t.text))
                .with_children(
                    detail
                        .into_iter()
                        .map(|(line, ink)| text(line).size(fs_sm()).fg(ink)),
                ),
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

/// The caret a row that opens a page ends with.
pub(super) fn chevron(t: &Theme) -> Element {
    icon("caret-right", 18.0, t.text_subtle)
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

/// One choice of a segmented control: its words, whether it is chosen, and what picking it does.
pub(super) type Segment = (String, bool, Box<dyn Fn(&mut Shell, &mut Cx<'_>)>);

/// A row of choices where the chosen one is filled with the accent.
pub(super) fn segmented(segments: Vec<Segment>, t: &Theme) -> Element {
    row()
        .h(TOUCH)
        .pad(3.0)
        .gap(3.0)
        .radius(CONTROL_RADIUS)
        .bg(t.bg_hover)
        .with_children(segments.into_iter().map(|(words, chosen, act)| {
            let (fill, ink) = if chosen {
                (t.accent, t.text_on_accent)
            } else {
                (t.bg_hover, t.text)
            };
            let words = text(words).size(fs_sm()).fg(ink);
            row()
                .grow(1.0)
                .fill_h()
                .justify("center")
                .align("center")
                .radius(CONTROL_RADIUS - 2.0)
                .bg(fill)
                .with_child(if chosen { words.bold() } else { words })
                .tap(move |shell, cx| act(shell, cx))
        }))
}

/// A small button labeled `words`, filled with the accent when `primary`.
pub(super) fn small_button(words: &str, primary: bool, t: &Theme) -> Element {
    let (fill, pressed, ink) = if primary {
        (t.accent, t.accent_hover, t.text_on_accent)
    } else {
        (t.bg_hover, t.bg_selected, t.text)
    };
    row()
        .h(SMALL_H)
        .pad_h(14.0)
        .justify("center")
        .align("center")
        .radius(CONTROL_RADIUS)
        .bg(fill)
        .press(pressed)
        .label(words)
        .with_child(text(words).size(fs_sm()).bold().fg(ink))
}

/// A button of words alone, in `ink`.
pub(super) fn text_button(words: &str, ink: Hsla, t: &Theme) -> Element {
    row()
        .h(SMALL_H)
        .pad_h(10.0)
        .justify("center")
        .align("center")
        .radius(CONTROL_RADIUS)
        .press(t.bg_hover)
        .label(words)
        .with_child(text(words).size(fs_sm()).bold().fg(ink))
}
