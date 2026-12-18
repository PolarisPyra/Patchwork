//! Searchable settings choices with a Quilt popover and editor.
use std::rc::Rc;
use quilt::{
    menu::{PopupMenu, PopupMenuItem},
    overlay::Popover,
    FocusableExt as _,
};
use gpui::{
    Focusable, Div, Entity, SharedString, Subscription, Window, div, prelude::*, px, ScrollHandle,
    StyleRefinement,
};
use patchwork_ui::{
    editor::{Input, InputEvent, TextArea, Up, Down},
    icons::{icon, IconName},
    theme,
};
use crate::settings::SettingsDialog;

type Pick = Rc<dyn Fn(&mut SettingsDialog, usize, &mut Context<SettingsDialog>)>;
pub(in crate::settings) struct SelectSlot {
    search: Entity<TextArea>,
    _subscription: Subscription,
    pick: Pick,
    open: bool,
    hot: usize,
    shown: Vec<usize>,
    scroll: ScrollHandle,
}

impl SettingsDialog {
    fn choose(&mut self, key: &SharedString, row: Option<usize>, cx: &mut Context<Self>) {
        let selection = self.selects.borrow_mut().get_mut(key).and_then(|slot| {
            if !slot.open {
                return None;
            }
            let index = *slot.shown.get(row.unwrap_or(slot.hot))?;
            slot.open = false;
            Some((Rc::clone(&slot.pick), index))
        });
        if let Some((pick, index)) = selection {
            pick(self, index, cx);
            cx.notify();
        }
    }

    fn move_choice(&self, key: &SharedString, step: isize, cx: &mut Context<Self>) {
        if let Some(slot) = self.selects.borrow_mut().get_mut(key) {
            slot.hot = slot
                .hot
                .saturating_add_signed(step)
                .min(slot.shown.len().saturating_sub(1));
            slot.scroll.scroll_to_item(slot.hot);
            cx.notify();
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub fn select<T: Clone + PartialEq + 'static>(
        &self,
        key: impl Into<SharedString>,
        label: impl Into<SharedString>,
        current: impl Into<SharedString>,
        options: Vec<(T, SharedString)>,
        chosen: &T,
        set: impl Fn(&mut Self, T, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = key.into();

        let picked = options.iter().position(|(value, _)| value == chosen);
        let rows = options
            .iter()
            .map(|(_, title)| (title.clone(), None))
            .collect::<Vec<_>>();
        self.picker(
            key,
            label.into(),
            current.into(),
            &rows,
            picked,
            Rc::new(move |d, i, cx| {
                if let Some((value, _)) = options.get(i) {
                    set(d, value.clone(), cx);
                }
            }),
            window,
            cx,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the selection, presentation and callback belong to the caller"
    )]
    pub(in crate::settings) fn picker(
        &self,
        key: SharedString,
        label: SharedString,
        current: SharedString,
        rows: &[(SharedString, Option<SharedString>)],
        picked: Option<usize>,
        pick: Pick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let font = key.as_ref() == "font";
        let searchable = font || rows.len() > 8;
        let mut slots = self.selects.borrow_mut();
        let slot = slots.entry(key.clone()).or_insert_with(|| {
            let search = cx.new(|cx| {
                TextArea::input(cx).placeholder(if font { "Search fonts" } else { "Search" })
            });
            let id = key.clone();
            let subscription = cx.subscribe_in(
                &search,
                window,
                move |d, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        if let Some(slot) = d.selects.borrow_mut().get_mut(&id) {
                            slot.hot = 0;
                            slot.scroll.scroll_to_item(0);
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => d.choose(&id, None, cx),
                },
            );
            SelectSlot {
                search,
                _subscription: subscription,
                pick: Rc::clone(&pick),
                open: false,
                hot: 0,
                shown: Vec::new(),
                scroll: ScrollHandle::new(),
            }
        });
        slot.pick = pick;
        let (title, face) = rows
            .get(picked.unwrap_or(usize::MAX))
            .cloned()
            .unwrap_or((current, None));
        let trigger = patchwork_ui::button(key.clone())
            .outline()
            .focus_ring(key.as_ref() != "update-channel")
            .accessibility_label(label)
            .w_full()
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .when_some(face, gpui::Styled::font_family)
                    .child(title),
            )
            .child(icon(IconName::CaretDown, 14.));
        let id = key.clone();
        let dialog = cx.weak_entity();
        let mut pop = Popover::new(SharedString::from(format!("picker-{key}")))
            .open(slot.open)
            .trigger_style(StyleRefinement::default().w_full())
            .trigger(trigger)
            .on_open_change(move |open, window, cx| {
                let _ = dialog.update(cx, |d, cx| {
                    let search = d.selects.borrow_mut().get_mut(&id).map(|s| {
                        s.open = *open;
                        s.search.clone()
                    });
                    if *open && let Some(search) = search {
                        search.update(cx, |s, cx| s.set_value("", window, cx));
                    }
                    cx.notify();
                });
            })
            .w(px(if font { 280. } else { 220. }))
            .p_1();
        let focus = slot.search.read(cx).focus_handle(cx);
        pop = pop.track_focus(&focus);
        if slot.open {
            let query = slot.search.read(cx).value().to_lowercase();
            slot.shown = rows
                .iter()
                .enumerate()
                .filter_map(|(i, (title, _))| {
                    (query.is_empty() || title.to_lowercase().contains(&query)).then_some(i)
                })
                .collect();
            slot.hot = slot.hot.min(slot.shown.len().saturating_sub(1));
            let hover = theme(cx).bg_hover;
            let list = div()
                .id("options")
                .max_h(px(if font { 224. } else { 320. }))
                .overflow_y_scroll()
                .track_scroll(&slot.scroll)
                .when(slot.shown.is_empty(), |el| el.child("No matches"))
                .children(slot.shown.iter().enumerate().map(|(pos, &index)| {
                    let (title, face) = rows[index].clone();
                    let id = key.clone();
                    div()
                        .id(pos)
                        .h(px(28.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(pos == slot.hot, |el| el.bg(hover))
                        .hover(move |el| el.bg(hover))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .when_some(face, gpui::Styled::font_family)
                                .child(title),
                        )
                        .when(picked == Some(index), |el| {
                            el.child(icon(IconName::Check, 14.))
                        })
                        .on_click(cx.listener(move |d, _, _, cx| d.choose(&id, Some(pos), cx)))
                }));
            let up = key.clone();
            let down = key.clone();
            pop = pop.child(
                div()
                    .id("picker-content")
                    .when(!searchable, |el| el.track_focus(&focus))
                    .capture_action(cx.listener(move |d, _: &Up, _, cx| {
                        cx.stop_propagation();
                        d.move_choice(&up, -1, cx);
                    }))
                    .capture_action(cx.listener(move |d, _: &Down, _, cx| {
                        cx.stop_propagation();
                        d.move_choice(&down, 1, cx);
                    }))
                    .on_key_down(cx.listener(move |d, event: &gpui::KeyDownEvent, _, cx| {
                        if !searchable {
                            match event.keystroke.key.as_str() {
                                "up" => d.move_choice(&key, -1, cx),
                                "down" => d.move_choice(&key, 1, cx),
                                "enter" => d.choose(&key, None, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .when(searchable, |el| el.child(Input::new(&slot.search)))
                    .child(list),
            );
        } else {
            slot.hot = picked.unwrap_or_default();
            slot.scroll.scroll_to_item(slot.hot);
        }
        div().flex_none().w_48().child(pop)
    }
}

/// A dropdown menu builder whose rows `build` makes from the dialog when the menu opens.
pub fn menu_of(
    cx: &Context<SettingsDialog>,
    build: impl Fn(&mut SettingsDialog, &mut Window, &mut Context<SettingsDialog>) -> Vec<PopupMenuItem>
    + 'static,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let dialog = cx.entity().downgrade();
    move |menu, window, cx| {
        let items = dialog
            .update(cx, |d, cx| build(d, window, cx))
            .unwrap_or_default();
        items.into_iter().fold(
            menu.min_w(px(160.)).max_h(px(360.)).scrollable(true),
            PopupMenu::item,
        )
    }
}
