//! The bar above the diff, laid out as gpui-kit's diff example: the previous and next change, a
//! find field, and the viewer's options.

use std::ops::Range;

use gpui::component::button::ButtonGroup;
use gpui::component::diff::{DiffInlineUnit, DiffMode, DiffState};
use gpui::component::input::Input;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui::component::Sizable as _;
use gpui::{AnyElement, Role, div, prelude::*, rems};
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

impl Canvas {
    /// The bar above the diff. `matches` is how many times the find field's text is in the diff.
    pub(super) fn diff_toolbar(
        &self,
        matches: usize,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.diff_state.read(cx);
        let split = state.mode() == DiffMode::Split;
        let (context, unit) = (state.context_lines(), state.inline_unit());
        let (wrap, hover) = (self.diff_wrap, self.diff_hover);
        let searching = !self.diff_find.read(cx).value().trim().is_empty();
        let canvas = cx.entity().downgrade();

        let nav = ButtonGroup::new("diff-nav")
            .outline()
            .small()
            .child(
                patchwork_ui::button("previous-change")
                    .icon(IconName::ArrowUp)
                    .accessibility_label("Previous change")
                    .tooltip("Previous change"),
            )
            .child(
                patchwork_ui::button("next-change")
                    .icon(IconName::ArrowDown)
                    .accessibility_label("Next change")
                    .tooltip("Next change"),
            )
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                this.jump_to_change(if picked.contains(&0) { -1 } else { 1 }, cx);
            }));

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
                    let set_three = set(|this, cx| {
                        this.diff_state
                            .update(cx, |s, cx| s.set_context_lines(Some(CONTEXT_LINES), cx));
                    });
                    let set_all = set(|this, cx| {
                        this.diff_state
                            .update(cx, |s, cx| s.set_context_lines(None, cx));
                    });
                    let expand = set(|this, cx| {
                        this.diff_state.update(cx, DiffState::expand_unchanged);
                    });
                    let collapse = set(|this, cx| {
                        this.diff_state.update(cx, DiffState::collapse_unchanged);
                    });
                    move |menu: gpui::component::menu::PopupMenu,
                          _: &mut gpui::Window,
                          _: &mut Context<gpui::component::menu::PopupMenu>| {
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
                                .on_click(expand.clone()),
                        )
                        .item(
                            PopupMenuItem::new("Collapse all")
                                .disabled(context.is_none())
                                .on_click(collapse.clone()),
                        )
                    }
                };
                let inline_menu = {
                    let words = set(|this, cx| {
                        this.diff_state.update(cx, |s, cx| {
                            s.set_inline_unit(Some(DiffInlineUnit::Word), cx);
                        });
                    });
                    let chars = set(|this, cx| {
                        this.diff_state.update(cx, |s, cx| {
                            s.set_inline_unit(Some(DiffInlineUnit::Character), cx);
                        });
                    });
                    let lines = set(|this, cx| {
                        this.diff_state
                            .update(cx, |s, cx| s.set_inline_unit(None, cx));
                    });
                    move |menu: gpui::component::menu::PopupMenu,
                          _: &mut gpui::Window,
                          _: &mut Context<gpui::component::menu::PopupMenu>| {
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
                            let mode = if this.diff_state.read(cx).mode() == DiffMode::Split {
                                DiffMode::Unified
                            } else {
                                DiffMode::Split
                            };
                            this.diff_state
                                .update(cx, |state, cx| state.set_mode(mode, cx));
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
            .flex_none()
            .items_center()
            .gap_2()
            .child(nav)
            .child(div().flex_1())
            .when(searching, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_sm()
                        .text_color(t.text_muted)
                        .font_features(tabular_figures())
                        .child(match matches {
                            0 => "No matches".to_string(),
                            1 => "1 match".to_string(),
                            n => format!("{n} matches"),
                        }),
                )
            })
            .child(
                div().w(rems(14.)).flex_none().child(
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
            .child(options)
            .into_any_element()
    }
}
