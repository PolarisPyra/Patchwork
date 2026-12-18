//! Dropdowns on the settings pages.
//!
//! A flat list of choices is a kit [`Select`] whose state the dialog keeps by a stable key, so a
//! page only names the choices and what picking one does. A menu with submenus is a select-like
//! [`Button`] that opens a kit [`DropdownMenu`](gpui::component::menu::DropdownMenu).

use std::rc::Rc;

use gpui::component::menu::{PopupMenu, PopupMenuItem};
use gpui::component::searchable_list::SearchableListDelegate;
use gpui::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui::component::{FocusableExt as _, IndexPath};
use gpui::{
    AnyElement, App, Div, Entity, SharedString, Subscription, Task, Window, div, prelude::*, px,
};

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

    /// The row's title, padded 4px more above and below than the kit's row.
    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().py_1().child(self.title.clone())
    }
}

/// The gap above each row of a settings select's menu.
///
/// The kit draws rows edge to edge, so a picked row and a hovered one would touch. Each row sits
/// in its own section whose header is this tall, which is the only spacing hook the kit's list has.
const ROW_GAP: f32 = 4.;

/// A settings select's rows, one per section so a [`ROW_GAP`] header separates them.
pub(in crate::settings) struct Choices {
    rows: Vec<Choice>,
    /// Indexes into `rows` of those matching the search, in order.
    shown: Vec<usize>,
}

impl Choices {
    fn new(rows: Vec<Choice>) -> Self {
        let shown = (0..rows.len()).collect();
        Self { rows, shown }
    }
}

impl SearchableListDelegate for Choices {
    type Item = Choice;

    fn sections_count(&self, _: &App) -> usize {
        self.shown.len()
    }

    fn items_count(&self, section: usize) -> usize {
        usize::from(section < self.shown.len())
    }

    fn item(&self, ix: IndexPath) -> Option<&Choice> {
        if ix.row != 0 {
            return None;
        }
        self.shown.get(ix.section).and_then(|&i| self.rows.get(i))
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Choice: SelectItem<Value = V>,
        V: PartialEq,
    {
        self.shown
            .iter()
            .position(|&i| self.rows.get(i).is_some_and(|row| row.value() == value))
            .map(|section| IndexPath::default().section(section))
    }

    fn perform_search(&mut self, query: &str, _: &mut Window, _: &mut App) -> Task<()> {
        self.shown = (0..self.rows.len())
            .filter(|&i| self.rows[i].matches(query))
            .collect();
        Task::ready(())
    }

    fn render_section_header(&self, _: usize, _: &mut Window, _: &mut App) -> Option<AnyElement> {
        Some(div().h(px(ROW_GAP)).into_any_element())
    }
}

/// A select with more rows than this has a search field at the top of its menu.
const SEARCH_FROM: usize = 8;

/// What a picked row does to the dialog, given the row's index.
type Pick = Rc<dyn Fn(&mut SettingsDialog, usize, &mut Context<SettingsDialog>)>;

/// A select's retained state, kept by the dialog under the select's key.
pub(in crate::settings) struct SelectSlot {
    state: Entity<SelectState<Choices>>,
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
                    s.set_items(Choices::new(rows), window, cx);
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
                let ix = picked.map(|section| IndexPath::default().section(section));
                SelectState::new(Choices::new(rows), ix, window, cx).searchable(searchable)
            });
            let confirmed = key.clone();
            let confirm = cx.subscribe(&state, move |d, _, event: &SelectEvent<Choices>, cx| {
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
            });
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
                .focus_ring(key.as_ref() != "update-channel")
                .id(key)
                .cursor_pointer()
                .placeholder(current)
                .accessibility_label(label)
                .menu_max_h(px(360.)),
        )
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
