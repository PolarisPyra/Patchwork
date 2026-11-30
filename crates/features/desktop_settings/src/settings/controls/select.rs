//! Dropdowns on the settings pages.
//!
//! A flat list of choices is a kit [`Select`] whose state the dialog keeps by a stable key, so a
//! page only names the choices and what picking one does. A menu with submenus is a select-like
//! [`Button`] that opens a kit [`DropdownMenu`](gpui::component::menu::DropdownMenu).

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::component::button::Button;
use gpui::component::menu::{PopupMenu, PopupMenuItem};
use gpui::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui::{Div, Entity, SharedString, Subscription, Window, div, prelude::*, px};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::Theme;

use crate::settings::SettingsDialog;

/// One row of a settings [`Select`]: its place among the options and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    index: usize,
    title: SharedString,
}

impl SelectItem for Choice {
    type Value = usize;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &usize {
        &self.index
    }
}

/// A select with more rows than this has a search field at the top of its menu.
const SEARCH_FROM: usize = 8;

/// What a picked row does to the dialog, given the row's index.
type Pick = Rc<dyn Fn(&mut SettingsDialog, usize, &mut Context<SettingsDialog>)>;

/// A select's retained state, kept by the dialog under the select's key.
pub(in crate::settings) struct SelectSlot {
    state: Entity<SelectState<SearchableVec<Choice>>>,
    titles: Vec<SharedString>,
    pick: Pick,
    _confirm: Subscription,
}

/// The rows a select shows for `options`, numbered in order.
#[must_use]
pub fn choice_rows<T>(options: &[(T, SharedString)]) -> Vec<Choice> {
    options
        .iter()
        .enumerate()
        .map(|(index, (_, title))| Choice {
            index,
            title: title.clone(),
        })
        .collect()
}

/// The index of the option whose value is `chosen`, if any is.
#[must_use]
pub fn chosen_index<T: PartialEq>(options: &[(T, SharedString)], chosen: &T) -> Option<usize> {
    options.iter().position(|(value, _)| value == chosen)
}

impl SettingsDialog {
    /// A kit [`Select`] named `key`, offering `options` with `chosen` picked.
    ///
    /// Picking a row runs `set` with its value. `current` is shown when `chosen` is none of the
    /// options, such as a saved value that is no longer listed. A long list can be searched.
    /// The state is made on first use
    /// and kept until the page changes; each draw brings its rows and pick up to date.
    ///
    /// The select is wrapped in a box 12rem wide; set another width on the returned box.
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
        let rows = choice_rows(&options);
        let titles: Vec<SharedString> = rows.iter().map(|r| r.title.clone()).collect();
        let picked = chosen_index(&options, chosen);
        let pick: Pick = Rc::new(move |d, index, cx| {
            if let Some((value, _)) = options.get(index) {
                set(d, value.clone(), cx);
            }
        });
        let existing = self
            .selects
            .borrow()
            .get(&key)
            .map(|slot| (slot.state.clone(), slot.titles != titles));
        let state = if let Some((state, changed)) = existing {
            if changed {
                state.update(cx, |s, cx| {
                    s.set_items(SearchableVec::new(rows), window, cx);
                });
            }
            if state.read(cx).selected_value().copied() != picked {
                state.update(cx, |s, cx| match picked {
                    Some(ix) => s.set_selected_value(&ix, window, cx),
                    None => s.set_selected_index(None, window, cx),
                });
            }
            let mut selects = self.selects.borrow_mut();
            if let Some(slot) = selects.get_mut(&key) {
                slot.titles = titles;
                slot.pick = pick;
            }
            state
        } else {
            let searchable = rows.len() > SEARCH_FROM;
            let state = cx.new(|cx| {
                let ix = picked.map(gpui::component::IndexPath::new);
                SelectState::new(SearchableVec::new(rows), ix, window, cx).searchable(searchable)
            });
            let confirmed = key.clone();
            let confirm = cx.subscribe(
                &state,
                move |d, _, event: &SelectEvent<SearchableVec<Choice>>, cx| {
                    let SelectEvent::Confirm(Some(index)) = event else {
                        return;
                    };
                    let pick = d
                        .selects
                        .borrow()
                        .get(&confirmed)
                        .map(|s| Rc::clone(&s.pick));
                    if let Some(pick) = pick {
                        pick(d, *index, cx);
                    }
                },
            );
            self.selects.borrow_mut().insert(
                key.clone(),
                SelectSlot {
                    state: state.clone(),
                    titles,
                    pick,
                    _confirm: confirm,
                },
            );
            state
        };
        div().flex_none().w_48().child(
            Select::new(&state)
                .id(key)
                .cursor_pointer()
                .placeholder(current)
                .accessibility_label(label)
                .menu_max_h(px(360.)),
        )
    }
}

/// A select-like button: a bordered box with what is picked and a caret.
///
/// Give it a menu with `.dropdown_menu(menu_of(..))`.
pub fn select_box(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    current: impl Into<SharedString>,
    t: &Theme,
) -> Button {
    patchwork_design_theme::button(id.into())
        .outline()
        .accessibility_label(label)
        .flex_none()
        .min_w(px(144.))
        .max_w(px(240.))
        .px_2p5()
        .child(
            div()
                .size_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_color(t.text)
                .child(div().min_w_0().truncate().child(current.into()))
                .child(icon(IconName::CaretDown, 12.)),
        )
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

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Vec<(Option<u8>, SharedString)> {
        vec![
            (None, "Default".into()),
            (Some(1), "One".into()),
            (Some(2), "Two".into()),
        ]
    }

    #[test]
    fn rows_are_numbered_in_order_with_their_names() {
        let rows = choice_rows(&options());
        let named: Vec<(usize, &str)> = rows
            .iter()
            .map(|r| (*r.value(), r.title.as_ref()))
            .collect();
        assert_eq!(named, [(0, "Default"), (1, "One"), (2, "Two")]);
    }

    #[test]
    fn the_chosen_value_maps_to_its_row() {
        assert_eq!(chosen_index(&options(), &None), Some(0));
        assert_eq!(chosen_index(&options(), &Some(2)), Some(2));
    }

    #[test]
    fn a_search_keeps_the_rows_whose_name_holds_it() {
        let rows = choice_rows(&options());
        let found: Vec<&str> = rows
            .iter()
            .filter(|r| r.matches("O"))
            .map(|r| r.title.as_ref())
            .collect();
        assert_eq!(found, ["One", "Two"]);
    }

    #[test]
    fn a_value_not_offered_maps_to_no_row() {
        assert_eq!(chosen_index(&options(), &Some(9)), None);
        assert_eq!(chosen_index::<u8>(&[], &1), None);
    }
}
