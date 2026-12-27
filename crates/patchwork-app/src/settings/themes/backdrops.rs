use std::sync::Arc;

use gpui::{AnyElement, App, Entity, ObjectFit, Window, div, img, prelude::*, px};
use patchwork_client::local::core::settings::Theme as ThemeSetting;
use patchwork_ui::backgrounds::{PRESETS, butterfly_preview, preset_fill, scene_preview};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, theme};
use patchwork_domain::backgrounds::ChatBackground;
use patchwork_domain::themes::{BackdropChoice, Scheme};

use super::cards::{DELETE, Extras, Tool, card, grid};
use super::files::{Filed, file_tools};
use crate::background_picker::{BackgroundPicker, PickerEvent, no_background_fill};
use crate::settings::controls::RadioItem;
use crate::settings::themes::{Kind, generator};
use crate::settings::{SettingsDialog, SettingsEvent};

enum File {
    Scene(String, (bool, bool)),
    Picture(String),
}

impl SettingsDialog {
    pub(super) fn backdrop_slot(&self, cx: &App) -> Option<Scheme> {
        let follows =
            self.settings.theme == ThemeSetting::System && self.settings.theme_id.is_none();
        follows.then(|| {
            if theme(cx).is_dark() {
                Scheme::Dark
            } else {
                Scheme::Light
            }
        })
    }

    fn add_backdrop_picture(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::pick_paths(
            cx,
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Add background".into()),
            },
            move |_, paths, cx| {
                let Some(path) = paths.first().map(|p| p.to_string_lossy().into_owned()) else {
                    return;
                };
                patchwork_ui::tasks::off_thread(
                    cx,
                    move || {
                        core.import_background_image(&path)
                            .map_err(|e| e.to_string())
                    },
                    move |d, imported, cx| {
                        match imported {
                            Ok(file) => {
                                d.themes.error = None;
                                let slot = d.backdrop_slot(cx);
                                d.update(
                                    |s| s.pick_backdrop(slot, BackdropChoice::Image { file }),
                                    cx,
                                );
                                d.load_themes(cx);
                            }
                            Err(e) => d.themes.error = Some(e),
                        }
                        cx.notify();
                    },
                );
            },
        );
    }

    fn remove_picture(&mut self, file: &str, name: String, cx: &mut Context<Self>) {
        if let Some(picker) = &self.themes.picker {
            picker.update(cx, |p, cx| p.remove_picture(file, name, cx));
            return;
        }
        match self.core.remove_background_image(file) {
            Ok(_) => {
                self.themes.error = None;
                self.settings = self.core.settings();
                self.load_themes(cx);
                cx.emit(SettingsEvent::Changed);
            }
            Err(e) => self.themes.error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(super) fn keep_drawn_background(&mut self, id: String, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        self.run(
            move || core.import_drawn_background(&id),
            |d, drawn, cx| {
                d.themes.writing[Kind::Picture as usize] = None;
                match drawn {
                    Ok(file) => match &d.themes.picker {
                        Some(picker) => picker.update(cx, |p, cx| p.added(file, cx)),
                        None => {
                            d.update(
                                |s| s.pick_chat_background(ChatBackground::Image { file }),
                                cx,
                            );
                        }
                    },
                    Err(e) => d.themes.error = Some(e.to_string()),
                }
                cx.notify();
            },
            cx,
        );
    }
}

pub(super) fn backdrop_cards(
    d: &SettingsDialog,
    cx: &mut Context<SettingsDialog>,
) -> Vec<RadioItem> {
    let t = *theme(cx);
    let slot = d.backdrop_slot(cx);
    let current = d.settings.backdrop_of(slot).clone();
    let still = d.settings.reduce_motion;

    let fixed = [
        (
            "No background".to_string(),
            no_background_fill(&t),
            BackdropChoice::None,
            None,
        ),
        (
            "Butterfly".to_string(),
            div().child(butterfly_preview(&d.themes.flight, still)),
            BackdropChoice::Butterfly,
            None,
        ),
    ];
    let scenes = d.themes.scenes.iter().map(|saved| {
        let id = saved.id.clone();
        (
            saved.file.name.clone(),
            div().child(scene_preview(
                Arc::clone(saved),
                t.bg_app,
                t.text_muted,
                still,
            )),
            BackdropChoice::Scene { id: id.clone() },
            Some(File::Scene(id, (saved.custom, saved.edited))),
        )
    });
    let presets = PRESETS.iter().map(|&(id, name)| {
        (
            name.to_string(),
            div().relative().bg(t.bg_app).children(preset_fill(id, &t)),
            BackdropChoice::Preset { id: id.to_string() },
            None,
        )
    });
    let pictures = d.themes.pictures.iter().map(|picture| {
        (
            picture.name.clone().unwrap_or_else(|| "Picture".into()),
            div().bg(t.bg_app).child(
                img(crate::background_picker::swatch_picture(
                    picture.path.clone(),
                ))
                .size_full()
                .object_fit(ObjectFit::Cover),
            ),
            BackdropChoice::Image {
                file: picture.file.clone(),
            },
            Some(File::Picture(picture.file.clone())),
        )
    });

    fixed
        .into_iter()
        .chain(scenes)
        .chain(presets)
        .chain(pictures)
        .enumerate()
        .map(|(n, (name, swatch, choice, file))| {
            let checked = choice == current;
            let key = format!("backdrop-{n}");
            let tools = match file {
                Some(File::Scene(id, state)) => file_tools(&key, &name, Filed::Scene, &id, state),
                Some(File::Picture(file)) => {
                    let removed = name.clone();
                    vec![Tool::new(
                        format!("delete-{key}"),
                        (DELETE, format!("Delete {name}")),
                        IconName::Trash,
                        move |d, cx| d.remove_picture(&file, removed.clone(), cx),
                    )]
                }
                None => Vec::new(),
            };
            card(
                key,
                name,
                swatch,
                checked,
                Extras { notes: &[], tools },
                move |d, cx| {
                    let choice = choice.clone();
                    let slot = d.backdrop_slot(cx);
                    d.update(|s| s.pick_backdrop(slot, choice), cx);
                },
                cx,
            )
        })
        .collect()
}

fn picker(d: &mut SettingsDialog, cx: &mut Context<SettingsDialog>) -> Entity<BackgroundPicker> {
    let value = d.settings.chat_background.clone();
    if let Some(picker) = &d.themes.picker {
        picker.update(cx, |p, _| p.set_value(Some(value), None));
        return picker.clone();
    }
    let core = Arc::clone(&d.core);
    let picker = cx.new(|cx| {
        BackgroundPicker::new(
            core,
            "Chat theme",
            Some(value),
            Some(ChatBackground::None),
            None,
            cx,
        )
    });
    let watch = cx.subscribe(&picker, |d, _, e: &PickerEvent, cx| match e {
        PickerEvent::Picked(Some(background)) => {
            let background = background.clone();
            d.update(|s| s.pick_chat_background(background), cx);
        }
        PickerEvent::Picked(None) => {}
        PickerEvent::PicturesChanged => {
            d.settings = d.core.settings();
            d.themes.loaded = false;
            cx.emit(SettingsEvent::Changed);
            cx.notify();
        }
    });
    d.themes.picker_watch.push(watch);
    d.themes.picker = Some(picker.clone());
    picker
}

pub(crate) fn orchestrator_background_pane(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    if !d.themes.loaded {
        d.load_themes(cx);
    }
    let windows = d.backdrop_slot(cx).map(|scheme| {
        div()
            .pt_3()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(match scheme {
                Scheme::Light => "In light windows",
                Scheme::Dark => "In dark windows",
            })
    });
    let add_picture = crate::background_picker::add_tile("add-backdrop", "Add background", &t)
        .on_click(cx.listener(|d, _, _, cx| d.add_backdrop_picture(cx)))
        .into_any_element();
    let scenes_dir = d.core.scenes_dir();
    div()
        .flex()
        .flex_col()
        .children(windows)
        .child(grid(
            "backdrops",
            "Board theme",
            backdrop_cards(d, cx),
            Some(add_picture),
        ))
        .child(generator(
            d,
            Kind::Scene,
            "A koi pond at dusk",
            scenes_dir,
            window,
            cx,
        ))
        .into_any_element()
}

pub(crate) fn chat_background_pane(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    if !d.themes.loaded {
        d.load_themes(cx);
    }
    let chat_background = picker(d, cx);
    let pictures_dir = d.core.backgrounds_dir();
    div()
        .flex()
        .flex_col()
        .child(div().py_2p5().child(chat_background))
        .child(generator(
            d,
            Kind::Picture,
            "Soft hills in morning fog",
            pictures_dir,
            window,
            cx,
        ))
        .into_any_element()
}
