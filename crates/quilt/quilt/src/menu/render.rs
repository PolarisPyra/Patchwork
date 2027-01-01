//! How a popup menu draws: the card, its rows, the marks beside them, and open submenus.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use gpui::{
    AnyElement, App, AvailableSpace, Context, Edges, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, accesskit::Toggled, anchored, canvas, deferred,
    div, prelude::FluentBuilder as _, px, relative, rems,
};
use quilt_swatch::{Theme, radius, theme};

use super::{MENU_CONTEXT, MenuGlyphs, PopupMenu, PopupMenuItem, Side};
use super::popup::SCROLLABLE_ITEM_COUNT;
use crate::{Icon, ScrollableElement as _, Size, popover_surface};

/// What every row of one menu draws the same way.
#[derive(Clone, Copy)]
struct RowStyle {
    has_left_icon: bool,
    check_side: Side,
    radius: Pixels,
    height: Pixels,
}

/// The tallest a scrolling menu grows by default, in rems: 450px at a 16px rem.
const MAX_HEIGHT_REMS: f32 = 28.125;
/// The widest a menu grows by default, in rems: 500px at a 16px rem.
const MAX_WIDTH_REMS: f32 = 31.25;
/// The narrowest a menu draws, in rems.
const MIN_WIDTH_REMS: f32 = 8.;
/// The gap a submenu keeps from the window's edges.
const EDGE_PADDING: Pixels = px(4.);

impl Render for PopupMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // However a menu was filled, a long one scrolls rather than running off the window.
        if self.menu_items.len() > SCROLLABLE_ITEM_COUNT {
            self.scrollable = true;
        }
        self.adopt_submenus(cx);
        self.scroll_to_checked_item(cx);

        let t = *theme(cx);
        let view = cx.entity();
        let count = self.menu_items.len();
        // Separators and headings stay out of the accessibility tree, so items are numbered
        // without them.
        let set_size = self
            .menu_items
            .iter()
            .filter(|item| item.is_menu_item())
            .count();
        let max_height = self.max_height.unwrap_or_else(|| {
            let half = window.window_bounds().get_bounds().size.height * 0.5;
            half.min(rems(MAX_HEIGHT_REMS).to_pixels(window.rem_size()))
        });
        // The rows of every menu match Settings' pickers: 28px tall, in the inherited text size.
        let (height, row_radius) = match self.size {
            Size::Small => (px(20.), px(radius()).min(px(8.)) / 2.),
            _ => (px(28.), px(radius()).min(px(8.))),
        };
        let style = RowStyle {
            has_left_icon: self
                .menu_items
                .iter()
                .any(|item| item.has_left_icon(self.check_side)),
            check_side: self.check_side,
            radius: row_radius,
            height,
        };

        let mut position = 0;
        let rows: Vec<AnyElement> = self
            .menu_items
            .iter()
            .enumerate()
            // A trailing separator separates nothing.
            .filter(|(ix, item)| !(*ix + 1 == count && item.is_separator()))
            .map(|(ix, item)| {
                let numbered = item.is_menu_item().then(|| {
                    position += 1;
                    (position, set_size)
                });
                self.render_row(ix, item, numbered, style, &t, window, cx)
            })
            .collect();

        popover_surface(div().flex().flex_col().id("popup-menu"), &t)
            .role(Role::Menu)
            .when_some(
                self.accessibility_label.clone(),
                StatefulInteractiveElement::aria_label,
            )
            .key_context(MENU_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::dismiss))
            .on_mouse_down_out(cx.listener(Self::on_mouse_down_out))
            .relative()
            .occlude()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .id("items")
                    .p_1()
                    .min_w(rems(MIN_WIDTH_REMS))
                    .when_some(self.min_width, Styled::min_w)
                    .max_w(rems(MAX_WIDTH_REMS))
                    .when_some(self.max_width, Styled::max_w)
                    .when(self.scrollable, |this| {
                        this.max_h(max_height)
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                    })
                    .children(rows),
            )
            // Measured on the card, not the scrolling list, which would count the probe as
            // content and scroll by its own padding.
            .child(
                canvas(
                    move |bounds, _, cx| view.update(cx, |menu, cx| menu.set_bounds(bounds, cx)),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(self.scrollable, |this| {
                this.vertical_scrollbar(&self.scroll_handle)
            })
    }
}

impl PopupMenu {
    /// Wires submenus added with `item`, which had no parent when built, the way `submenu`
    /// wires its own: for closing together, clicks outside, the arrow keys and their names.
    fn adopt_submenus(&self, cx: &mut Context<Self>) {
        let parent = cx.entity().downgrade();
        let priority = self.priority + 1;
        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { label, menu, .. } = item
                && menu.read(cx).parent_menu.is_none()
            {
                menu.update(cx, |menu, _| {
                    menu.parent_menu = Some(parent.clone());
                    menu.priority = priority;
                    menu.accessibility_label
                        .get_or_insert_with(|| label.clone());
                });
            }
        }
    }

    /// The key that runs `action`, drawn at the end of its row.
    fn key_label(
        &self,
        action: Option<&dyn gpui::Action>,
        t: &Theme,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let key = self.key_for(action?, window, cx)?;
        Some(
            div()
                .flex_nowrap()
                .flex_shrink_0()
                .min_w_5()
                .p_0()
                .rounded(px(radius() / 2.))
                .text_color(t.text_muted)
                .text_xs()
                .text_center()
                .line_height(relative(1.))
                .whitespace_normal()
                .child(quilt_seam::key_label(&key))
                .into_any_element(),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one row needs the whole menu's state"
    )]
    fn render_row(
        &self,
        ix: usize,
        item: &PopupMenuItem,
        numbered: Option<(usize, usize)>,
        style: RowStyle,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let glyphs = cx.try_global::<MenuGlyphs>().cloned().unwrap_or_default();
        let selected = self.selected_index == Some(ix);
        let clickable = item.is_clickable();
        let is_submenu = matches!(item, PopupMenuItem::Submenu { .. });
        let is_left_check = style.check_side == Side::Left && item.is_checked();
        let right_check =
            (style.check_side == Side::Right && item.is_checked()).then(|| glyph(&glyphs.check));
        let toggled = item.is_checked().then_some(true);
        let left_icon = |icon: Option<Icon>, checked: bool| {
            style
                .has_left_icon
                .then(|| left_icon(icon, checked, &glyphs))
        };

        let row = MenuRow {
            id: ix.into(),
            presentational: !item.is_menu_item(),
            label: item.a11y_label(),
            numbered,
            selected,
            toggled,
            disabled: !clickable,
            danger: matches!(item, PopupMenuItem::Item { danger: true, .. }),
            on_hover: Some(Box::new({
                let view = cx.entity();
                move |hovered: &bool, window: &mut Window, cx: &mut App| {
                    view.update(cx, |menu, cx| {
                        menu.on_row_hover(ix, *hovered, clickable, is_submenu, window, cx);
                    });
                }
            })),
            on_click: None,
            t: *t,
            radius: style.radius,
        };

        let element = match item {
            PopupMenuItem::Separator => row
                .into_div(None)
                .h_auto()
                .p_0()
                .my_1()
                .mx_neg_1()
                .border_b_1()
                .border_color(t.border),
            // A heading names the rows under it: flush with the menu's left edge, not held in
            // the column its items' icons take, with room above it to set the group apart.
            PopupMenuItem::Label(label) => {
                row.into_div(None).h_auto().pt(px(10.)).pb(px(3.)).child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .text_color(t.text_muted)
                        .child(ellipsized(label.clone())),
                )
            }
            PopupMenuItem::ElementItem {
                icon,
                render,
                action,
                ..
            } => {
                let key = self.key_label(action.as_deref(), t, window, cx);
                row.into_div(Self::click_handler(ix, clickable, cx))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h(style.height)
                            .items_center()
                            .gap_x_2()
                            .children(left_icon(icon.clone(), is_left_check))
                            .child(render(window, cx))
                            .children(right_check.map(|check| check.ml(rems(0.75)))),
                    )
                    .children(key)
            }
            PopupMenuItem::Item {
                icon,
                label,
                action,
                disabled,
                danger,
                ..
            } => {
                let key = self.key_label(action.as_deref(), t, window, cx);
                let tint = danger.then(|| if *disabled { t.text_muted } else { t.danger });
                let icon = icon.clone().map(|icon| match tint {
                    Some(color) => icon.text_color(color),
                    None => icon,
                });
                row.into_div(Self::click_handler(ix, clickable, cx))
                    .h(style.height)
                    .gap_x_2()
                    .children(left_icon(icon, is_left_check))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_3()
                            .items_center()
                            .justify_between()
                            .child(ellipsized(label.clone()))
                            .children(right_check)
                            .children(key),
                    )
            }
            PopupMenuItem::Submenu {
                icon, label, menu, ..
            } => row
                .into_div(Self::click_handler(ix, clickable, cx))
                .items_start()
                .child(
                    div()
                        .flex()
                        .min_h(style.height)
                        .size_full()
                        .items_center()
                        .gap_x_2()
                        .children(left_icon(icon.clone(), false))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w(px(0.))
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .child(ellipsized(label.clone()))
                                .child(glyph(&glyphs.submenu).text_color(t.text_muted)),
                        ),
                )
                .when(selected, |this| {
                    this.child(open_submenu(menu.clone(), self.priority + 1))
                }),
        };
        element.into_any_element()
    }

    fn click_handler(ix: usize, clickable: bool, cx: &mut Context<Self>) -> Option<RowClick> {
        clickable.then(|| -> RowClick {
            Box::new({
                let view = cx.entity();
                move |event, window, cx| {
                    view.update(cx, |menu, cx| menu.on_item_click(ix, event, window, cx));
                }
            })
        })
    }

    fn on_row_hover(
        &mut self,
        ix: usize,
        hovered: bool,
        clickable: bool,
        is_submenu: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let submenu_has_focus = |menu: &Self, window: &Window, cx: &App| {
            menu.active_submenu()
                .is_some_and(|submenu| submenu.read(cx).focus_handle.contains_focused(window, cx))
        };
        if hovered && clickable {
            // Pointing elsewhere closes the open submenu: take back the focus the keys moved
            // into it.
            if self.selected_index != Some(ix) && submenu_has_focus(self, window, cx) {
                self.focus_handle.focus(window, cx);
            }
            self.selected_index = Some(ix);
        } else if hovered {
            // A row that cannot be chosen leaves none highlighted, so Enter does not run a row
            // the pointer left.
            if submenu_has_focus(self, window, cx) {
                self.focus_handle.focus(window, cx);
            }
            self.selected_index = None;
        } else if !is_submenu
            && self.selected_index == Some(ix)
            // A key press ends hover under a still pointer: keep the highlight so the next
            // arrow key moves on from here.
            && !window.last_input_was_keyboard()
        {
            self.selected_index = None;
        }
        cx.notify();
    }
}

type RowClick = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>;
type RowHover = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// The row around an item's content: its highlight, hover, click and accessibility.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent state of one row, read once while drawing it"
)]
struct MenuRow {
    id: ElementId,
    presentational: bool,
    label: Option<SharedString>,
    numbered: Option<(usize, usize)>,
    selected: bool,
    toggled: Option<bool>,
    disabled: bool,
    danger: bool,
    on_hover: Option<RowHover>,
    on_click: Option<RowClick>,
    t: Theme,
    radius: Pixels,
}

impl MenuRow {
    fn into_div(mut self, on_click: Option<RowClick>) -> gpui::Stateful<gpui::Div> {
        self.on_click = on_click;
        let t = self.t;
        let (hover_bg, hover_text): (Hsla, Hsla) = if self.danger {
            (t.danger.opacity(0.12), t.danger)
        } else {
            (t.bg_hover, t.text)
        };
        div()
            .flex()
            .flex_row()
            .id(self.id)
            .when(!self.presentational, |this| this.role(Role::MenuItem))
            .when_some(self.label, StatefulInteractiveElement::aria_label)
            .when_some(self.numbered, |this, (position, size)| {
                this.aria_position_in_set(position).aria_size_of_set(size)
            })
            .aria_selected(self.selected)
            .when_some(self.toggled, |this, on| {
                this.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            // A long list scrolls; its rows keep their height instead of squeezing to fit.
            .flex_shrink_0()
            .gap_x_2()
            .py_0()
            .px(px(8.))
            .text_color(t.text)
            .relative()
            .items_center()
            .justify_between()
            .rounded(self.radius)
            .when_some(self.on_hover, |this, on_hover| this.on_hover(on_hover))
            .when(!self.disabled, |this| {
                // Not group hover: GPUI styles an element before it registers its group, which
                // would keep the pointer's row lit after a key moved the highlight away.
                this.when(self.danger, |this| this.text_color(t.danger))
                    .hover(move |this| this.bg(hover_bg).text_color(hover_text))
                    .when(self.selected, |this| {
                        this.bg(hover_bg).text_color(hover_text)
                    })
                    .when_some(self.on_click, |this, on_click| {
                        this.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(on_click)
                        .cursor_pointer()
                    })
            })
            .when(self.disabled, |this| this.text_color(t.text_muted))
    }
}

/// A label that ends in an ellipsis when the row is too narrow.
fn ellipsized(label: SharedString) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(0.))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(label)
}

/// One of the menu's own marks, at the small icon size.
fn glyph(path: &SharedString) -> Icon {
    Icon::new(path.clone(), None).size_3().flex_shrink_0()
}

/// What a row draws at its start: its icon, else a check when checked, else an empty space the
/// width of one, so labels line up.
fn left_icon(icon: Option<Icon>, checked: bool, glyphs: &MenuGlyphs) -> AnyElement {
    match icon {
        // Menus draw their icons in one colour, at the size given or the small one.
        Some(icon) if icon.has_size() => {
            icon.without_secondary().flex_shrink_0().into_any_element()
        }
        Some(icon) => icon
            .without_secondary()
            .size_3p5()
            .flex_shrink_0()
            .into_any_element(),
        None if checked => div()
            .size_3p5()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(glyph(&glyphs.check))
            .into_any_element(),
        None => div().size_3p5().flex_shrink_0().into_any_element(),
    }
}

/// An open submenu, laid beside its row once the row is placed.
fn open_submenu(menu: gpui::Entity<PopupMenu>, priority: usize) -> impl IntoElement {
    canvas(
        move |row, window, cx| {
            let rem = window.rem_size();
            let target = quilt_seam::submenu_target(
                row,
                rems(0.5).to_pixels(rem),
                rems(0.25).to_pixels(rem),
            );
            // Attached to the row's end with no offset, so it flips round to the menu's other
            // side where it does not fit.
            let mut submenu = deferred(
                anchored()
                    .attach(target, gpui::Anchor::TopRight)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(Edges::all(EDGE_PADDING))
                    .child(div().id("submenu").occlude().child(menu)),
            )
            .with_priority(priority)
            .into_any_element();
            submenu.prepaint_as_root(row.origin, AvailableSpace::min_size(), window, cx);
            submenu
        },
        |_, mut submenu, window, cx| submenu.paint(window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
