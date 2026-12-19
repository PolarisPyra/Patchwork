//! Virtualized composer suggestions. Keyboard focus stays in the draft.
use super::commands::Item;
use gpui::{uniform_list, UniformListScrollHandle, EventEmitter, Stateful};
use gpui::{App, Div, Entity, FontWeight, Role, ScrollStrategy, Window, div, prelude::*, px, relative};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, font_mono, fs_xs, theme};
use patchwork_ui::chat::sigils::SigilKind;
use std::rc::Rc;

/// The height of a file's row, which is one line of its path.
const FILE_ROW_H: f32 = 28.;
/// The height of a command's, skill's or agent's row.
const ROW_H: f32 = 32.;
/// The tallest the list grows before it scrolls.
const LIST_MAX_H: f32 = 480.;

/// The heading over a menu of `kind`, what it says when nothing matches, and its rows' icon.
fn words(kind: SigilKind) -> (&'static str, &'static str, IconName) {
    match kind {
        SigilKind::Files => ("Files", "No matching files", IconName::File),
        SigilKind::Commands => ("Commands", "No matching command.", IconName::Terminal),
        SigilKind::Skills => ("Skills", "No matching skill.", IconName::Sparkle),
        SigilKind::Agents => ("Agents", "No matching agent.", IconName::Robot),
        SigilKind::Chats => ("Chats", "No matching chat.", IconName::ChatCircle),
    }
}

/// The open menu's entries, with their scroll position.
pub(in crate::chat::composer) struct SigilRows {
    kind: SigilKind,
    /// The character the user types for `kind`, shown in place of the default one.
    sigil: char,
    items: Rc<[Item]>,
    scroll: UniformListScrollHandle,
    hot: usize,
}

impl SigilRows {
    pub(super) fn new() -> Self {
        Self {
            kind: SigilKind::Commands,
            sigil: '/',
            items: Rc::from([]),
            scroll: UniformListScrollHandle::new(),
            hot: 0,
        }
    }

    /// Lists `items` for `kind`. True when they are not the ones already listed.
    fn set(&mut self, kind: SigilKind, sigil: char, items: Rc<[Item]>) -> bool {
        let changed = self.kind != kind || self.items != items;
        self.kind = kind;
        self.sigil = sigil;
        self.items = items;
        changed
    }
}

pub(super) struct Picked(pub usize);
impl EventEmitter<Picked> for SigilRows {}

impl SigilRows {
    fn render_item(&self, index: usize, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let item = self.items.get(index)?;
        let t = *theme(cx);
        let files = self.kind == SigilKind::Files;
        let shown = if self.kind == SigilKind::Chats {
            format!("{} {}", self.sigil, item.name.get(1..).unwrap_or_default())
        } else {
            format!("{}{}", self.sigil, item.name.get(1..).unwrap_or_default())
        };
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(fs_xs()));
        let (aria, content) = if files {
            // The name first and its folder after it, quieter, as the web's mention rows.
            let folder_at = item
                .name
                .trim_end_matches('/')
                .rfind('/')
                .map_or(0, |at| at + 1);
            let (folder, name) = item.name.split_at(folder_at);
            let glyph = if item.name.ends_with('/') {
                IconName::FolderSimple
            } else {
                IconName::File
            };
            let content = content
                .font_family(font_mono())
                .child(icon(glyph, 12.).flex_none().text_color(t.text_muted))
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.6))
                        .truncate()
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_subtle)
                        .child(folder.to_owned()),
                );
            (item.name.clone(), content)
        } else {
            let (_, _, lead) = words(self.kind);
            let content = content
                .child(icon(lead, 13.).flex_none().text_color(t.text_muted))
                .child(
                    div()
                        .flex_none()
                        .when(self.kind != SigilKind::Chats, |d| {
                            d.font_family(font_mono())
                        })
                        .child(shown.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_muted)
                        .child(item.description.clone()),
                );
            (shown, content)
        };
        Some(
            div()
                .id(("sigil-item", index))
                .w_full()
                .overflow_hidden()
                .flex()
                .items_center()
                .role(Role::ListBoxOption)
                .when(index == self.hot, |row| row.bg(t.accent.opacity(0.16)))
                .hover(move |row| row.bg(t.accent.opacity(0.24)))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Picked(index))))
                .cursor_pointer()
                .aria_label(aria)
                .h(px(if files { FILE_ROW_H } else { ROW_H }))
                .px_2()
                .py_0()
                .rounded(px(4.))
                .child(content),
        )
    }
}

impl Render for SigilRows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.items.is_empty() {
            let (_, empty, _) = words(self.kind);
            return div()
                .px_2()
                .py_1p5()
                .text_size(px(fs_xs()))
                .text_color(theme(cx).text_muted)
                .child(empty)
                .into_any_element();
        }
        let height = if self.kind == SigilKind::Files {
            FILE_ROW_H
        } else {
            ROW_H
        };
        uniform_list(
            "suggestions",
            self.items.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| this.render_item(i, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .w_full()
        .h(px((height * self.items.len() as f32).min(LIST_MAX_H)))
        .into_any_element()
    }
}

/// Lists `items` for `kind` with row `highlight` highlighted, back at the top when they are not
/// the ones already listed.
pub(super) fn show(
    list: &Entity<SigilRows>,
    kind: SigilKind,
    sigil: char,
    items: Rc<[Item]>,
    highlight: usize,
    _window: &mut Window,
    cx: &mut App,
) {
    list.update(cx, |list, _| {
        if list.set(kind, sigil, items) {
            list.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        list.hot = highlight;
    });
}

/// Moves the highlight to `row`, scrolling just far enough to show it.
pub(super) fn highlight(list: &Entity<SigilRows>, row: usize, _window: &mut Window, cx: &mut App) {
    list.update(cx, |list, cx| {
        list.hot = row;
        list.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    });
}

/// The menu's card, as the web's slash and mention menus: a heading naming the list over
/// the suggestions.
///
/// A press on it leaves the keys in the draft, so a click on a row picks it without the draft
/// losing them.
pub(super) fn card(list: &Entity<SigilRows>, t: &Theme, cx: &App) -> Div {
    let (label, _, _) = words(list.read(cx).kind);
    // The heading sits outside the scrolled list, so the keys' row numbers stay the list's.
    div()
        .occlude()
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .w_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .map(|card| quilt::popover_surface(card, patchwork_ui::theme(cx)))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border_strong)
        .bg(t.bg_elevated)
        .p_1()
        .font_weight(FontWeight::NORMAL)
        .child(
            div()
                .px_2()
                .py_1()
                .text_size(px(fs_xs()))
                .text_color(t.text_subtle)
                .child(label),
        )
        .child(
            div()
                .id("sigil-menu")
                .role(Role::Group)
                .aria_label(label)
                .flex()
                .flex_col()
                .min_h_0()
                .child(list.clone()),
        )
}
