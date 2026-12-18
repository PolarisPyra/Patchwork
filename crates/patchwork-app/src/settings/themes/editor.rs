//! The editor of Settings → Themes: the colors of one color scheme's file, changed with a
//! color picker or three sliders, and written to the file as they change.
//!
//! The file is watched, so the app is drawn in the new colors while the scheme is the one
//! showing. What is hard to read in it is listed under the sliders.

use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use std::sync::Arc;

use patchwork_ui::editor::{TextArea, Input, InputEvent};
use gpui::{
    AnyElement, Focusable, Entity, Hsla, Rgba, Role, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use patchwork_domain::themes::{Color, ThemeFile};

use super::slider::{SLIDES, Sliders, color_of, slides_of};
use crate::settings::SettingsDialog;
use crate::settings::controls::{RadioSet, radio, token_row, warning_alert};
use patchwork_ui::{fs_sm, Theme as Colors, radius, radius_sm, theme};

/// A color of a color scheme that the editor changes.
struct Token {
    name: &'static str,
    /// The color the file names for it. None is one the file leaves to be mixed.
    get: fn(&ThemeFile) -> Option<Color>,
    set: fn(&mut ThemeFile, Option<Color>),
    /// The color it is drawn in, named or mixed.
    shown: fn(&Colors) -> Hsla,
    /// It is one of the four every other color is mixed from, which a file always names.
    anchor: bool,
}

macro_rules! anchor {
    ($name:literal, $field:ident, $shown:ident) => {
        Token {
            name: $name,
            get: |file| Some(file.colors.$field),
            set: |file, color| {
                if let Some(color) = color {
                    file.colors.$field = color;
                }
            },
            shown: |palette| palette.$shown,
            anchor: true,
        }
    };
}

macro_rules! named {
    ($name:literal, $field:ident) => {
        Token {
            name: $name,
            get: |file| file.overrides.$field,
            set: |file, color| file.overrides.$field = color,
            shown: |palette| palette.$field,
            anchor: false,
        }
    };
}

const TOKENS: [Token; 21] = [
    anchor!("Surface", surface, bg_app),
    anchor!("Text", text, text),
    anchor!("Faint text", muted, text_muted),
    anchor!("Accent", accent, accent),
    named!("Panels", bg_panel),
    named!("Reading area", bg_editor),
    named!("Inputs", bg_input),
    named!("Hover", bg_hover),
    named!("Selected", bg_selected),
    named!("Selected, unfocused", bg_selected_muted),
    named!("Popups", bg_elevated),
    named!("Border", border),
    named!("Strong border", border_strong),
    named!("Faintest text", text_subtle),
    named!("Text on accent", text_on_accent),
    named!("Accent hover", accent_hover),
    named!("Links", accent_text),
    named!("Success", success),
    named!("Danger", danger),
    named!("Warning", warning),
    named!("Your messages", bubble),
];

/// The color scheme being edited.
pub(super) struct Editing {
    id: String,
    file: ThemeFile,
    /// Which of `TOKENS` the sliders change.
    token: usize,
    /// The hue, saturation and lightness the sliders show. Kept apart from the color, which
    /// forgets its hue once it is gray.
    slides: [f32; 3],
    /// The file is being written, and it changed again since.
    saving: bool,
    dirty: bool,
    /// The kit controls, made on the first draw, which has the window they need.
    controls: Option<Controls>,
}

/// The editor's controls: the color picker and the three sliders.
struct Controls {
    picker: Entity<TextArea>,
    sliders: Sliders,
    _picked: Subscription,
}

impl Editing {
    /// Shows the color of the token being edited on the sliders.
    fn read_slides(&mut self) {
        let shown = (TOKENS[self.token].shown)(&Colors::from_file(&self.file));
        self.slides = slides_of(shown);
    }
}

/// The color `shown` as a file writes it.
fn code(shown: Hsla) -> Color {
    let Rgba { r, g, b, .. } = shown.into();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a channel is between zero and one"
    )]
    let [r, g, b] = [r, g, b].map(|c| (c.clamp(0., 1.) * 255.).round() as u32);
    Color(r << 16 | g << 8 | b)
}

impl SettingsDialog {
    /// Opens the editor on the color scheme `id`, or closes it when it is open on it.
    pub(super) fn edit_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.themes.editing.as_ref().is_some_and(|e| e.id == id) {
            self.themes.editing = None;
        } else if let Some(theme) = self.themes.themes.iter().find(|theme| theme.id == id) {
            let mut editing = Editing {
                id: id.to_string(),
                file: theme.file.clone(),
                token: 0,
                slides: [0.; 3],
                saving: false,
                dirty: false,
                controls: None,
            };
            editing.read_slides();
            self.themes.editing = Some(editing);
        }
        cx.notify();
    }

    /// Closes the editor when it is open on the color scheme `id`, which is gone or reset.
    pub(super) fn close_editor(&mut self, id: &str) {
        if self.themes.editing.as_ref().is_some_and(|e| e.id == id) {
            self.themes.editing = None;
        }
    }

    /// Names the color of the token being edited, or leaves it to be mixed, and writes the
    /// file.
    fn set_token(&mut self, color: Option<Color>, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.themes.editing else {
            return;
        };
        (TOKENS[editing.token].set)(&mut editing.file, color);
        let (id, file) = (editing.id.clone(), editing.file.clone());
        // The card shows the change before the file is read again.
        if let Some(theme) = self.themes.themes.iter_mut().find(|theme| theme.id == id) {
            theme.notes = file.notes();
            theme.file = file;
        }
        self.save_edit(cx);
        cx.notify();
    }

    /// Writes the edited file, one write at a time: a change made during a write is written
    /// after it.
    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &mut self.themes.editing else {
            return;
        };
        if editing.saving {
            editing.dirty = true;
            return;
        }
        editing.saving = true;
        let (id, file) = (editing.id.clone(), editing.file.clone());
        let core = Arc::clone(&self.core);
        self.run(
            move || core.write_theme(&id, &file).map_err(|e| e.to_string()),
            |d, written, cx| {
                if let Err(e) = written {
                    d.themes.error = Some(e);
                }
                let Some(editing) = &mut d.themes.editing else {
                    return;
                };
                editing.saving = false;
                if std::mem::take(&mut editing.dirty) {
                    d.save_edit(cx);
                }
            },
            cx,
        );
    }
}

/// The colors to pick from, each a swatch over its name.
fn chips(
    token: usize,
    palette: &Colors,
    file: &ThemeFile,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let chips = TOKENS.iter().enumerate().map(|(n, entry)| {
        let checked = n == token;
        // A color the file leaves to be mixed is drawn fainter than one it names.
        let mixed = (entry.get)(file).is_none();
        radio(
            SharedString::from(format!("edit-token-{n}")),
            entry.name,
            checked,
        )
        .flex_none()
        .h_6()
        .px_2()
        .flex()
        .items_center()
        .gap_1p5()
        .rounded(px(radius_sm()))
        .border_1()
        .text_size(px(fs_sm()))
        .map(|chip| {
            if checked {
                chip.border_color(t.accent).bg(t.bg_accent_soft)
            } else {
                chip.border_color(t.border).hover(move |s| s.bg(t.bg_hover))
            }
        })
        .when(mixed && !checked, |chip| chip.text_color(t.text_muted))
        .child(
            div()
                .size_3()
                .rounded_full()
                .border_1()
                .border_color(t.border_strong)
                .bg((entry.shown)(palette)),
        )
        .child(entry.name)
        .on_click(cx.listener(move |d, _, _, cx| {
            if let Some(editing) = &mut d.themes.editing {
                editing.token = n;
                editing.read_slides();
            }
            cx.notify();
        }))
    });
    RadioSet::new("edit-tokens", "Color to edit")
        .py_2()
        .flex()
        .flex_wrap()
        .gap_1()
        .items(chips)
        .into_any_element()
}

/// The editor, under the color schemes, while one is being edited.
pub(super) fn editor(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Option<AnyElement> {
    let t = *theme(cx);
    let editing = d.themes.editing.as_ref()?;
    let (token, slides) = (editing.token, editing.slides);
    let entry = &TOKENS[token];
    let palette = Colors::from_file(&editing.file);
    let shown = (entry.shown)(&palette);
    let named = (entry.get)(&editing.file);
    let mut notes = editing.file.notes();
    let low: Vec<_> = [
        ("Reading area", palette.text, palette.bg_editor),
        ("Inputs", palette.text, palette.bg_input),
        ("Your messages", palette.text, palette.bubble),
        ("Links", palette.accent_text, palette.bg_editor),
        ("Text on accent", palette.text_on_accent, palette.accent),
    ]
    .into_iter()
    .filter(|(_, text, background)| (*text, *background) != (palette.text, palette.bg_app))
    .filter_map(|(label, text, background)| {
        code(text)
            .low_text_contrast(code(background))
            .map(|ratio| format!("{label} ({ratio:.2})"))
    })
    .collect();
    if !low.is_empty() {
        notes.push(format!("Low text contrast in {}.", low.join(", ")));
    }
    let title = format!("Edit {}", editing.file.name);
    let picker = chips(token, &palette, &editing.file, cx);
    let controls = editing
        .controls
        .is_none()
        .then(|| make_controls(shown, slides, window, cx));
    let editing = d.themes.editing.as_mut()?;
    if let Some(made) = controls {
        editing.controls = Some(made);
    }
    let controls = editing.controls.as_ref()?;
    // Bring the controls up to a color changed elsewhere, as by another token picked.
    let hex = format!("#{:06X}", code(shown).0);
    let input = controls.picker.read(cx);
    if !input.focus_handle(cx).is_focused(window) && !input.value().eq_ignore_ascii_case(&hex) {
        controls
            .picker
            .update(cx, |p, cx| p.set_value(hex, window, cx));
    }
    controls.sliders.show(slides, window, cx);
    let mixed = (!entry.anchor && named.is_some()).then(|| {
        patchwork_ui::action_button("edit-mixed")
            .ghost()
            .label("Use the mixed color")
            .on_click(cx.listener(|d, _, _, cx| {
                d.set_token(None, cx);
                if let Some(editing) = &mut d.themes.editing {
                    editing.read_slides();
                }
            }))
    });
    let color = token_row(entry.name, &t)
        .child(
            div().w_40().child(
                Input::new(&controls.picker)
                    .suffix(
                        quilt::overlay::Popover::new("color-palette")
                            .trigger(
                                patchwork_ui::button("color-swatch")
                                    .ghost()
                                    .accessibility_label("Choose color")
                                    .child(div().size(px(16.)).rounded_sm().bg(shown)),
                            )
                            .child(color_grid(cx)),
                    )
                    .aria_label(format!("{} color", entry.name)),
            ),
        )
        .children(mixed);
    let mixers: Vec<_> = SLIDES
        .into_iter()
        .enumerate()
        .map(|(n, (name, _))| {
            token_row(name, &t).child(controls.sliders.slider(n, name, slides[n], &t))
        })
        .collect();
    let done = patchwork_ui::action_button("edit-done")
        .ghost()
        .accessibility_label("Done editing")
        .child("Done")
        .on_click(cx.listener(|d, _, _, cx| {
            d.themes.editing = None;
            cx.notify();
        }));
    Some(
        div()
            .id("theme-editor")
            .role(Role::Group)
            .aria_label(title.clone())
            .mb_2p5()
            .p_2p5()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(done),
            )
            .child(picker)
            .child(color)
            .children(mixers)
            .children(
                notes
                    .into_iter()
                    .enumerate()
                    .map(|(n, note)| warning_alert(format!("edit-note-{n}"), note)),
            )
            .into_any_element(),
    )
}

/// Makes the editor's color picker and sliders at `shown`, each writing the token it edits.
fn make_controls(
    shown: Hsla,
    slides: [f32; 3],
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Controls {
    let picker = cx.new(|cx| TextArea::input(cx).placeholder("#RRGGBB"));
    picker.update(cx, |p, cx| {
        p.set_value(format!("#{:06X}", code(shown).0), window, cx);
    });
    let on_pick = cx.subscribe(&picker, |d, input, event: &InputEvent, cx| {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let text = input.read(cx).value().trim().trim_start_matches('#');
        if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let Ok(rgb) = u32::from_str_radix(text, 16) else {
            return;
        };
        d.set_token(Some(Color(rgb)), cx);
        if let Some(editing) = &mut d.themes.editing {
            editing.read_slides();
        }
    });
    let three = Sliders::new(
        slides,
        |d, n, value, cx| {
            let Some(editing) = &mut d.themes.editing else {
                return;
            };
            editing.slides[n] = value;
            let color = color_of(editing.slides);
            d.set_token(Some(code(color)), cx);
        },
        cx,
    );
    Controls {
        picker,
        sliders: three,
        _picked: on_pick,
    }
}

fn color_grid(cx: &Context<SettingsDialog>) -> impl IntoElement + use<> {
    quilt::v_flex().gap_1().children((0usize..7).map(|y| {
        quilt::h_flex().gap_1().children((0..12).map(|x| {
            let color = if y == 0 {
                gpui::hsla(0., 0., x as f32 / 11., 1.)
            } else {
                gpui::hsla(x as f32 / 12., 0.8, 0.96 - y as f32 * 0.13, 1.)
            };
            let value = code(color);
            patchwork_ui::button(("palette-color", y * 12 + x))
                .ghost()
                .with_size(quilt::Size::Size(px(18.)))
                .accessibility_label(format!("#{:06X}", value.0))
                .child(div().size(px(16.)).rounded_sm().bg(color))
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.set_token(Some(value), cx);
                    if let Some(editing) = &mut d.themes.editing {
                        editing.read_slides();
                    }
                }))
        }))
    }))
}
