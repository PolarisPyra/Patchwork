//! The bar above the diff, with: the previous and next change, a
//! find field, and the viewer's options.

use std::ops::Range;

use super::view::{DiffInlineUnit, DiffMode};
use patchwork_ui::editor::Input;
use quilt::menu::{DropdownMenu as _, PopupMenuItem};
use quilt::Sizable as _;
use gpui::{AnyElement, Role, div, prelude::*, px, rems};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, tabular_figures};

use crate::canvas::Canvas;

/// How many unchanged lines the viewer shows around each change before it folds the rest.
const CONTEXT_LINES: usize = 3;

/// The byte ranges of `query` in `text`, ignoring ASCII case, without overlaps.
pub(super) fn find_in(text: &str, query: &str) -> Vec<Range<usize>> {
    let (hay, needle) = (text.as_bytes(), query.as_bytes());
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= hay.len() {
        if hay[at..at + needle.len()].eq_ignore_ascii_case(needle) {
            found.push(at..at + needle.len());
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// How many times `query` appears in `text`, ignoring ASCII case, without overlaps.
pub(super) fn count_in(text: &str, query: &str) -> usize {
    let (hay, needle) = (text.as_bytes(), query.as_bytes());
    if needle.is_empty() || needle.len() > hay.len() {
        return 0;
    }
    let first = needle[0].to_ascii_lowercase();
    let rest = &needle[1..];
    let limit = hay.len() - needle.len();
    let mut count = 0;
    let mut at = 0;
    while at <= limit {
        if hay[at].to_ascii_lowercase() == first
            && hay[at + 1..at + needle.len()].eq_ignore_ascii_case(rest)
        {
            count += 1;
            at += needle.len();
        } else {
            at += 1;
        }
    }
    count
}

impl Canvas {
    /// The bar above the diff. `matches` is how many times the find field's text is in the diff.
    pub(super) fn diff_toolbar(
        &self,
        matches: usize,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &self.diff_state;
        let split = state.mode == DiffMode::Split;
        let (context, unit) = (state.context, state.unit);
        let (wrap, hover) = (self.diff_wrap, self.diff_hover);
        let searching = !self.diff_find.read(cx).value().trim().is_empty();
        let canvas = cx.entity().downgrade();

        let nav = quilt::button_group(
            "diff-nav",
            [
                patchwork_ui::button("previous-change")
                    .icon(IconName::ArrowUp)
                    .accessibility_label("Previous change"),
                patchwork_ui::button("next-change")
                    .icon(IconName::ArrowDown)
                    .accessibility_label("Next change"),
            ],
            cx.listener(move |this, &index, _, cx| {
                this.diff_state.jump(index != 0);
                cx.notify();
            }),
        );

        let options = patchwork_ui::button("diff-options")
            .outline()
            .small()
            .label("Options")
            .accessibility_label("Diff options")
            .dropdown_menu(move |menu, window, cx| {
                let set = |f: fn(&mut Canvas, &mut Context<Canvas>)| {
                    let canvas = canvas.clone();
                    move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
                        let _ = canvas.update(cx, |this, cx| {
                            f(this, cx);
                            cx.notify();
                        });
                    }
                };
                let context_menu = {
                    let set_three = set(|this, _| {
                        this.diff_state.context = Some(CONTEXT_LINES);
                        this.diff_state.rebuild();
                    });
                    let set_all = set(|this, _| {
                        this.diff_state.context = None;
                        this.diff_state.rebuild();
                    });
                    move |menu: quilt::menu::PopupMenu,
                          _: &mut gpui::Window,
                          _: &mut Context<quilt::menu::PopupMenu>| {
                        menu.item(
                            PopupMenuItem::new(format!("{CONTEXT_LINES} lines around changes"))
                                .checked(context == Some(CONTEXT_LINES))
                                .on_click(set_three.clone()),
                        )
                        .item(
                            PopupMenuItem::new("All the lines the diff has")
                                .checked(context.is_none())
                                .on_click(set_all.clone()),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("Expand all")
                                .disabled(context.is_none())
                                .on_click(set_all.clone()),
                        )
                        .item(
                            PopupMenuItem::new("Collapse all")
                                .disabled(context == Some(CONTEXT_LINES))
                                .on_click(set_three.clone()),
                        )
                    }
                };
                let inline_menu = {
                    let words = set(|this, _| {
                        this.diff_state.set_unit(Some(DiffInlineUnit::Word));
                    });
                    let chars = set(|this, _| {
                        this.diff_state.set_unit(Some(DiffInlineUnit::Character));
                    });
                    let lines = set(|this, _| {
                        this.diff_state.set_unit(None);
                    });
                    move |menu: quilt::menu::PopupMenu,
                          _: &mut gpui::Window,
                          _: &mut Context<quilt::menu::PopupMenu>| {
                        menu.item(
                            PopupMenuItem::new("Words")
                                .checked(unit == Some(DiffInlineUnit::Word))
                                .on_click(words.clone()),
                        )
                        .item(
                            PopupMenuItem::new("Characters")
                                .checked(unit == Some(DiffInlineUnit::Character))
                                .on_click(chars.clone()),
                        )
                        .item(
                            PopupMenuItem::new("Whole lines only")
                                .checked(unit.is_none())
                                .on_click(lines.clone()),
                        )
                    }
                };
                menu.item(
                    PopupMenuItem::new("Side by side")
                        .checked(split)
                        .on_click(set(|this, cx| {
                            let mode = if this.diff_state.mode == DiffMode::Split {
                                DiffMode::Unified
                            } else {
                                DiffMode::Split
                            };
                            this.diff_state.mode = mode;
                            this.diff_state.rebuild();
                            cx.set_global(crate::canvas::Layout(mode));
                            cx.emit(crate::canvas::CanvasEvent::LayoutChanged);
                        })),
                )
                .submenu("Context", window, cx, context_menu)
                .submenu("Inline changes", window, cx, inline_menu)
                .separator()
                .item(
                    PopupMenuItem::new("Wrap long lines")
                        .checked(wrap)
                        .on_click(set(|this, _| this.diff_wrap = !this.diff_wrap)),
                )
                .item(
                    PopupMenuItem::new("Highlight the line under the pointer")
                        .checked(hover)
                        .on_click(set(|this, _| this.diff_hover = !this.diff_hover)),
                )
            });

        div()
            .id("diff-toolbar")
            .role(Role::Toolbar)
            .aria_label("Diff")
            .flex()
            .flex_wrap()
            .flex_none()
            .min_w_0()
            .items_center()
            .gap_x_2()
            .gap_y_1p5()
            .child(nav)
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .min_w_0()
                    .max_w_full()
                    .when(searching, |d| {
                        let line_count = self.diff_state.find_lines.len();
                        let label = match (matches, self.diff_state.find_active) {
                            (0, _) => "No matches".to_string(),
                            (_, Some(i)) if line_count > 0 => {
                                format!("{} / {}", i + 1, line_count)
                            }
                            (1, _) => "1 match".to_string(),
                            (n, _) => format!("{n} matches"),
                        };
                        d.child(
                            div()
                                .flex_none()
                                .text_sm()
                                .text_color(t.text_muted)
                                .font_features(tabular_figures())
                                .child(label),
                        )
                        .when(line_count > 0, |d| {
                            d.child(quilt::button_group(
                                "diff-find-nav",
                                [
                                    patchwork_ui::button("diff-find-prev")
                                        .icon(IconName::CaretUp)
                                        .accessibility_label("Previous match"),
                                    patchwork_ui::button("diff-find-next")
                                        .icon(IconName::CaretDown)
                                        .accessibility_label("Next match"),
                                ],
                                cx.listener(|this, &index, _, cx| {
                                    this.diff_state.jump_find(index != 0);
                                    cx.notify();
                                }),
                            ))
                        })
                    })
                    .child(
                        div()
                            .min_w(px(100.))
                            .w(rems(14.))
                            .max_w_full()
                            .flex_shrink(1.)
                            .child(
                                Input::new(&self.diff_find)
                                    .prefix(
                                        div()
                                            .text_color(t.text_subtle)
                                            .child(icon(IconName::MagnifyingGlass, 14.)),
                                    )
                                    .cleanable(true)
                                    .aria_label("Find in the diff"),
                            ),
                    )
                    .child(options),
            )
            .into_any_element()
    }
}
