//! Settings → Interface: how much room rows take, whether anything moves, whether the pages
//! share one background, the font and size of the app's text, and the app icon. The font is
//! picked from a searchable list of the fonts the computer has, each drawn in its face.

use gpui::{AnyElement, SharedString, Window, prelude::*, px};
use super::look::density_cards;
use super::reading::{blink_row, motion_row, text_size_cards};
use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, switch_row, token_row};
use crate::settings::general::app_icon_row;
use patchwork_ui::{FONT_UI, theme};

/// The family name that stands for the system's own font.
const SYSTEM_FONT: &str = ".SystemUIFont";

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

/// What the font select offers: the app's own font, the system's, then `all` in order.
fn font_choices(all: &[SharedString]) -> Vec<FontChoice> {
    let own = FontChoice {
        family: None,
        name: SharedString::new_static("Theme default"),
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

#[derive(Default)]
pub(super) struct Fonts {
    choices: Option<std::rc::Rc<[FontChoice]>>,
}

/// The row that shows the app's font in its own face, with a searchable list of the fonts the
/// computer has, each drawn in its face.
fn font_row(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);

    let choices = std::rc::Rc::clone(d.themes.fonts.choices.get_or_insert_with(|| {
        font_choices(&public_fonts(cx.text_system().all_font_names())).into()
    }));
    let picked = choices.iter().position(|c| c.family == d.settings.ui_font);
    let rows = choices
        .iter()
        .map(|c| (c.name.clone(), Some(c.face.clone())))
        .collect::<Vec<_>>();
    let select = d.picker(
        "font".into(),
        TITLE.into(),
        d.settings.ui_font.clone().unwrap_or_default().into(),
        &rows,
        picked,
        std::rc::Rc::new(move |d, i, cx| {
            if let Some(choice) = choices.get(i) {
                d.update(|s| s.ui_font.clone_from(&choice.family), cx);
            }
        }),
        window,
        cx,
    );
    token_row(TITLE, &t)
        .child(select.w(px(SELECT_W)))
        .into_any_element()
}

/// The switch that has the Orchestrator and chats show one background.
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
