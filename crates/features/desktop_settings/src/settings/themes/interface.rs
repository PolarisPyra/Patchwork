//! Settings → Interface: how much room rows take, whether anything moves, whether the pages
//! share one background, the font and size of the app's text, and the app icon. The font is
//! picked from a searchable kit select of the fonts the computer has, each drawn in its face.

// Rust guideline compliant 2026-10-09

use gpui::component::IndexPath;
use gpui::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui::{AnyElement, App, Entity, SharedString, Subscription, Window, div, prelude::*, px};

use super::look::density_cards;
use super::reading::{blink_row, motion_row, text_size_cards};
use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, empty, switch_row, token_row};
use crate::settings::general::app_icon_row;
use patchwork_design_theme::{FONT_UI, theme};

/// The family name that stands for the system's own font.
const SYSTEM_FONT: &str = ".SystemUIFont";

/// How tall a row of the kit's list is at its default size, so the menu's height counts rows.
const ROW_H: f32 = 28.;
/// Eight fonts show at once.
const LIST_H: f32 = ROW_H * 8.;
/// Wide enough for a long family name drawn in a wide face.
const MENU_W: f32 = 280.;
/// The width of the select itself, the same as the other selects of the pane.
const SELECT_W: f32 = 220.;

const TITLE: &str = "Font";

/// A row of the font select: the family the settings keep, its name, and the family it is
/// drawn in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FontChoice {
    family: Option<String>,
    name: SharedString,
    face: SharedString,
}

impl FontChoice {
    /// The name, drawn in the font it names.
    fn sample(&self) -> gpui::Div {
        div()
            .min_w_0()
            .truncate()
            .font_family(self.face.clone())
            .child(self.name.clone())
    }
}

impl SelectItem for FontChoice {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.sample().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.sample()
    }

    fn value(&self) -> &Option<String> {
        &self.family
    }
}

/// What the font select offers: the app's own font, the system's, then `all` in order.
fn font_choices(all: &[SharedString]) -> Vec<FontChoice> {
    let own = FontChoice {
        family: None,
        name: SharedString::new_static("Default"),
        face: SharedString::new_static(FONT_UI),
    };
    let system = FontChoice {
        family: Some(SYSTEM_FONT.to_string()),
        name: SharedString::new_static("System"),
        face: SharedString::new_static(SYSTEM_FONT),
    };
    let named = all.iter().map(|font| FontChoice {
        family: Some(font.to_string()),
        name: font.clone(),
        face: font.clone(),
    });
    [own, system].into_iter().chain(named).collect()
}

/// The fonts the computer offers, without the system's private ones, in name order.
fn public_fonts(mut names: Vec<String>) -> Vec<SharedString> {
    // A name with a leading dot is one of the system's private fonts.
    names.retain(|name| !name.starts_with('.'));
    names.sort_by_key(|name| name.to_lowercase());
    names.into_iter().map(SharedString::from).collect()
}

/// The font picker of the pane: a kit [`Select`] of the fonts the computer has.
#[derive(Default)]
pub(super) struct Fonts {
    /// The select's state, and the dialog's subscription to its picks.
    select: Option<(FontSelect, Subscription)>,
}

type FontSelect = Entity<SelectState<SearchableVec<FontChoice>>>;

/// The font select's state, made with the computer's fonts on first use and kept on the font
/// the settings hold.
fn font_state(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> FontSelect {
    let current = d.settings.ui_font.clone();
    if let Some(state) = d.themes.fonts.select.as_ref().map(|(s, _)| s.clone()) {
        if state.read(cx).selected_value() != Some(&current) {
            state.update(cx, |s, cx| s.set_selected_value(&current, window, cx));
        }
        return state;
    }
    let choices = font_choices(&public_fonts(cx.text_system().all_font_names()));
    let picked = choices
        .iter()
        .position(|c| c.family == current)
        .map(IndexPath::new);
    let state = cx.new(|cx| {
        SelectState::new(SearchableVec::new(choices), picked, window, cx).searchable(true)
    });
    let confirm = cx.subscribe(
        &state,
        |d, _, event: &SelectEvent<SearchableVec<FontChoice>>, cx| {
            if let SelectEvent::Confirm(Some(family)) = event {
                let family = family.clone();
                d.update(|s| s.ui_font = family, cx);
            }
        },
    );
    d.themes.fonts.select = Some((state.clone(), confirm));
    state
}

/// The row that shows the app's font in its own face, with a searchable list of the fonts the
/// computer has, each drawn in its face.
fn font_row(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let state = font_state(d, window, cx);
    let select = Select::new(&state)
        .id("font")
        .cursor_pointer()
        .accessibility_label(TITLE)
        .search_placeholder("Search fonts")
        .menu_width(px(MENU_W))
        .menu_max_h(px(LIST_H))
        .empty(move |_, _| empty("No fonts match", &t));
    token_row(TITLE, &t)
        .child(div().flex_none().w(px(SELECT_W)).child(select))
        .into_any_element()
}

/// The switch that has the Orchestrator, chats and Quilts show one background.
fn sync_row(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    switch_row(
        "sync-backgrounds",
        "Sync backgrounds",
        d.settings.sync_backgrounds,
        |d, on, cx| d.update(|s| s.set_sync_backgrounds(on), cx),
        cx,
    )
    .into_any_element()
}

pub(crate) fn interface_pane(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let font = font_row(d, window, cx);
    Section::new("Interface")
        .child(density_cards(d, cx))
        .child(motion_row(d, cx))
        .child(blink_row(d, cx))
        .child(sync_row(d, cx))
        .child(font)
        .child(text_size_cards(d, cx))
        .child(app_icon_row(d, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_and_system_fonts_lead_the_list() {
        let all = [SharedString::from("Inter"), SharedString::from("Mono")];
        let rows = font_choices(&all);
        let named: Vec<(Option<&str>, &str, &str)> = rows
            .iter()
            .map(|c| (c.family.as_deref(), c.name.as_ref(), c.face.as_ref()))
            .collect();
        assert_eq!(
            named,
            [
                (None, "Default", FONT_UI),
                (Some(SYSTEM_FONT), "System", SYSTEM_FONT),
                (Some("Inter"), "Inter", "Inter"),
                (Some("Mono"), "Mono", "Mono"),
            ]
        );
    }

    #[test]
    fn each_font_is_drawn_in_its_own_face() {
        for choice in font_choices(&[SharedString::from("Fira Code")]) {
            match choice.family.as_deref() {
                None => assert_eq!(choice.face.as_ref(), FONT_UI),
                Some(family) => assert_eq!(choice.face.as_ref(), family),
            }
        }
    }

    #[test]
    fn private_fonts_are_hidden_and_the_rest_sorted_by_name() {
        let names = ["zeta", ".Hidden", "Alpha", "beta"]
            .map(String::from)
            .to_vec();
        let fonts = public_fonts(names);
        assert_eq!(fonts, ["Alpha", "beta", "zeta"].map(SharedString::from));
    }

    #[test]
    fn the_search_matches_a_font_by_any_part_of_its_name() {
        let rows = font_choices(&[SharedString::from("JetBrains Mono")]);
        let mono = rows.last().expect("the named font is listed");
        assert!(mono.matches("brains"));
        assert!(mono.matches("MONO"));
        assert!(!mono.matches("serif"));
        assert_eq!(*mono.value(), Some("JetBrains Mono".to_string()));
    }
}
