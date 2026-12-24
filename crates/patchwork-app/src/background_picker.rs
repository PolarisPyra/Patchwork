use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use quilt::{Radio, RadioGroup};
use quilt::Sizable as _;
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use quilt::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui::{
    AnyElement, ClipboardEntry, ClipboardItem, Div, EventEmitter, FocusHandle, FontWeight,
    KeyDownEvent, ObjectFit, Role, SharedString, Window, canvas, div, img, prelude::*, px,
    relative,
};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::backgrounds::{BackgroundImage, ChatBackground, RemovedBackground};
use patchwork_ui::backgrounds::{PRESETS, PreviewFlight, butterfly_preview, preset_fill, scene_preview};
use patchwork_ui::icons::{IconName, Spinner, icon};
use patchwork_ui::{Theme, applied, fs_sm, radius, radius_sm, theme};
use patchwork_domain::themes::SavedScene;

const UNDO: Duration = Duration::from_secs(6);
const PICTURE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];
pub(crate) const CARD: f32 = 150.;
pub(crate) const PICTURE: f32 = 64.;
pub(crate) const GAP: f32 = 4.;
const SHARED_VEIL: f32 = 0.55;

#[derive(Debug)]
pub enum PickerEvent {
    Picked(Option<ChatBackground>),
    PicturesChanged,
}

#[derive(Debug)]
pub struct BackgroundPicker {
    core: Arc<Core>,
    label: &'static str,
    value: Option<ChatBackground>,
    cleared: Option<ChatBackground>,
    shared: Option<ChatBackground>,
    images: Option<Vec<BackgroundImage>>,
    scenes: Vec<Arc<SavedScene>>,
    flight: PreviewFlight,
    importing: bool,
    undo: Option<(String, RemovedBackground)>,
    error: Option<String>,
    radios: Vec<FocusHandle>,
    grid_width: Rc<Cell<f32>>,
}

impl EventEmitter<PickerEvent> for BackgroundPicker {}

pub(crate) fn no_background_fill(t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.bg_hover)
        .child(icon(IconName::Prohibit, 26.))
}

pub(crate) fn add_tile(id: &'static str, label: &'static str, t: &Theme) -> Button {
    patchwork_ui::button(id)
        .ghost()
        .accessibility_label(label)
        .m(px(7.))
        .w(px(CARD - 14.))
        .h(px(PICTURE))
        .p_0()
        .flex_none()
        .rounded(px(radius_sm()))
        .border_1()
        .border_dashed()
        .border_color(t.border_strong)
        .text_color(t.text_muted)
        .child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1p5()
                .text_size(px(fs_sm()))
                .child(icon(IconName::Plus, 16.))
                .child(label),
        )
}

/// A picture as a swatch shows it, decoded at the swatch's size rather than its own.
pub(crate) fn swatch_picture(path: impl Into<PathBuf>) -> gpui::ImageSource {
    patchwork_ui::thumbnails::thumbnail(
        path,
        patchwork_ui::thumbnails::Fit::Box {
            width: CARD,
            height: PICTURE,
        },
    )
}

fn is_picture(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| PICTURE_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
}

impl BackgroundPicker {
    pub fn new(
        core: Arc<Core>,
        label: &'static str,
        value: Option<ChatBackground>,
        cleared: Option<ChatBackground>,
        shared: Option<ChatBackground>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            core,
            label,
            value,
            cleared,
            shared,
            images: None,
            scenes: Vec::new(),
            flight: PreviewFlight::default(),
            importing: false,
            undo: None,
            error: None,
            radios: Vec::new(),
            grid_width: Rc::default(),
        };
        this.load_images(cx);
        this
    }

    pub fn set_value(&mut self, value: Option<ChatBackground>, shared: Option<ChatBackground>) {
        self.value = value;
        self.shared = shared;
    }

    pub fn failed(&mut self, value: Option<ChatBackground>, error: String, cx: &mut Context<Self>) {
        self.value = value;
        self.error = Some(error);
        cx.notify();
    }

    pub fn load_images(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let task =
            cx.background_spawn(async move { (core.list_background_images(), core.list_scenes()) });
        cx.spawn(async move |this, cx| {
            let (images, scenes) = task.await;
            let _ = this.update(cx, |p, cx| {
                p.scenes = scenes.into_iter().map(Arc::new).collect();
                match images {
                    Ok(images) => p.images = Some(images),
                    Err(e) => p.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn added(&mut self, file: String, cx: &mut Context<Self>) {
        self.load_images(cx);
        cx.emit(PickerEvent::PicturesChanged);
        self.pick(Some(ChatBackground::Image { file }), cx);
    }

    pub fn remove_picture(&mut self, file: &str, name: String, cx: &mut Context<Self>) {
        self.error = None;
        match self.core.remove_background_image(file) {
            Ok(removed) => {
                self.undo = Some((name.clone(), removed));
                self.load_images(cx);
                cx.emit(PickerEvent::PicturesChanged);
                patchwork_ui::tasks::after(cx, UNDO, move |p, cx| {
                    if p.undo.as_ref().is_some_and(|(n, _)| *n == name) {
                        p.undo = None;
                        cx.notify();
                    }
                });
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn pick(&mut self, background: Option<ChatBackground>, cx: &mut Context<Self>) {
        self.error = None;
        self.value.clone_from(&background);
        cx.emit(PickerEvent::Picked(background));
        cx.notify();
    }

    fn choose_picture(&mut self, cx: &mut Context<Self>) {
        patchwork_ui::tasks::pick_paths(
            cx,
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            },
            move |p, paths, cx| {
                let Some(path) = paths
                    .first()
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|p| is_picture(p))
                else {
                    return;
                };
                p.add(
                    move |s| s.import_background_image(&path).map(|f| vec![f]),
                    cx,
                );
            },
        );
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let read = patchwork_clipboard::read(cx);
        cx.spawn(async move |this, cx| {
            let item = read.await;
            let _ = this.update(cx, |this, cx| this.paste_item(item.as_ref(), cx));
        })
        .detach();
    }

    /// Adds the pictures in `item`, as files or as pixels.
    fn paste_item(&mut self, item: Option<&ClipboardItem>, cx: &mut Context<Self>) {
        let (mut paths, mut pixels) = (Vec::new(), None);
        let usable = |p: &str| is_picture(p) && std::path::Path::new(p).is_file();
        for entry in item.iter().flat_map(|item| item.entries()) {
            match entry {
                ClipboardEntry::Image(image) => pixels = Some(image.bytes.clone()),
                ClipboardEntry::String(s) => paths.extend(
                    s.text()
                        .lines()
                        .map(|l| l.trim().trim_start_matches("file://").to_string())
                        .filter(|p| usable(p)),
                ),
                ClipboardEntry::ExternalPaths(files) => paths.extend(
                    files
                        .paths()
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .filter(|p| usable(p)),
                ),
            }
        }
        paths.dedup();
        self.add(
            move |s| match pixels {
                _ if !paths.is_empty() => {
                    paths.iter().map(|p| s.import_background_image(p)).collect()
                }
                Some(bytes) => s.import_background_bytes(bytes, None).map(|f| vec![f]),
                None => Err("The clipboard holds no picture".into()),
            },
            cx,
        );
    }

    fn add(
        &mut self,
        load: impl FnOnce(&Core) -> Result<Vec<String>, patchwork_client::local::core::Error>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        self.importing = true;
        self.error = None;
        cx.notify();
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || load(&core),
            move |p, added, cx| {
                p.importing = false;
                match added {
                    Ok(files) => {
                        p.load_images(cx);
                        cx.emit(PickerEvent::PicturesChanged);
                        if let Some(file) = files.last() {
                            p.pick(Some(ChatBackground::Image { file: file.clone() }), cx);
                        }
                    }
                    Err(e) => p.error = Some(e.to_string()),
                }
                cx.notify();
            },
        );
    }

    fn choices(&self) -> Vec<Option<ChatBackground>> {
        std::iter::once(self.cleared.clone())
            .chain(std::iter::once(Some(ChatBackground::Butterfly)))
            .chain(
                self.scenes
                    .iter()
                    .map(|s| Some(ChatBackground::Scene { id: s.id.clone() })),
            )
            .chain(
                PRESETS
                    .iter()
                    .map(|&(id, _)| Some(ChatBackground::Preset { id: id.to_string() })),
            )
            .chain(self.images.iter().flatten().map(|i| {
                Some(ChatBackground::Image {
                    file: i.file.clone(),
                })
            }))
            .collect()
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &e.keystroke;
        if ks.key == "v" && (ks.modifiers.control || ks.modifiers.platform) {
            cx.stop_propagation();
            return self.paste(cx);
        }
        let Some(at) = self.radios.iter().position(|f| f.is_focused(window)) else {
            return;
        };
        let choices = self.choices();
        let last = choices.len().saturating_sub(1);
        let columns = ((self.grid_width.get() + GAP) / (CARD + GAP))
            .floor()
            .max(1.) as usize;
        let next = match ks.key.as_str() {
            "right" => at + 1,
            "left" => at.saturating_sub(1),
            "down" if at + columns <= last => at + columns,
            "down" if last / columns > at / columns => last,
            "down" => at,
            "up" => at.checked_sub(columns).unwrap_or(at),
            "home" => 0,
            "end" => last,
            _ => return,
        }
        .min(last);
        cx.stop_propagation();
        if let (Some(focus), Some(choice)) = (self.radios.get(next), choices.get(next)) {
            window.focus(focus, cx);
            self.pick(choice.clone(), cx);
        }
    }

    fn clear_checked(&self) -> bool {
        match (&self.cleared, &self.value) {
            (None, value) => value.is_none(),
            (Some(cleared), Some(value)) => {
                std::mem::discriminant(cleared) == std::mem::discriminant(value)
            }
            (Some(_), None) => false,
        }
    }

    fn take_back(&mut self, cx: &mut Context<Self>) {
        let Some((_, removed)) = self.undo.take() else {
            return;
        };
        match self.core.restore_background_image(&removed) {
            Ok(()) => {
                self.load_images(cx);
                cx.emit(PickerEvent::PicturesChanged);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    fn clear_choice(
        &self,
        focus: &FocusHandle,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = if self.cleared.is_some() {
            "No background"
        } else {
            "Same as all chats"
        };
        let shared = match (&self.cleared, &self.shared) {
            (None, Some(ChatBackground::Preset { id })) => {
                preset_fill(id, t).map(IntoElement::into_any_element)
            }
            (None, Some(ChatBackground::Image { file })) => self
                .images
                .iter()
                .flatten()
                .find(|i| &i.file == file)
                .map(|i| {
                    img(swatch_picture(&i.path))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element()
                }),
            _ => None,
        };
        let cleared = self.cleared.clone();
        let fill = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.bg_hover)
            .when_some(shared, |d, shared| {
                d.child(shared).child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(t.bg_editor.opacity(SHARED_VEIL)),
                )
            })
            .child(div().relative().child(icon(IconName::Prohibit, 26.)));
        swatch(
            "background-none".into(),
            label.into(),
            self.clear_checked(),
            focus,
            fill,
            t,
            window,
            cx,
        )
        .on_click(cx.listener(move |p, _, _, cx| p.pick(cleared.clone(), cx)))
        .into_any_element()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "each swatch differs in every field"
)]
fn swatch(
    id: SharedString,
    name: SharedString,
    checked: bool,
    focus: &FocusHandle,
    fill: impl IntoElement,
    t: &Theme,
    window: &Window,
    _cx: &gpui::App,
) -> Radio {
    let hover = t.bg_hover;
    Radio::new(id)
        .cursor_pointer()
        .accessibility_label(name.clone())
        .checked(checked)
        .track_focus(focus)
        .tab_stop(focus.tab_stop)
        .when(quilt::is_focus_visible(focus, window), |d| {
            d.relative().child(quilt::focus_ring(
                px(radius()),
                px(1.),
                patchwork_ui::border_focus(),
            ))
        })
        .w(px(CARD))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .p_1p5()
        .rounded(px(radius()))
        .border_1()
        .map(|card| {
            if checked {
                card.border_color(t.accent).bg(t.bg_accent_soft)
            } else {
                card.border_color(gpui::transparent_black())
                    .hover(move |s| s.bg(hover))
            }
        })
        .child(
            div()
                .relative()
                .h(px(PICTURE))
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.border)
                .bg(t.bg_editor)
                .overflow_hidden()
                .child(fill),
        )
        .child(
            div()
                .h_6()
                .flex()
                .items_center()
                .text_size(px(fs_sm()))
                .child(div().id("name").flex_1().min_w_0().truncate().child(name)),
        )
}

impl Render for BackgroundPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let value = self.value.clone();
        let (muted, fg) = (t.text_muted, t.text);
        let choices = self.choices();
        while self.radios.len() < choices.len() {
            self.radios.push(cx.focus_handle());
        }
        let stop = if self.clear_checked() {
            0
        } else {
            choices
                .iter()
                .skip(1)
                .position(|c| *c == value)
                .map_or(0, |at| at + 1)
        };
        let radios: Vec<FocusHandle> = self
            .radios
            .iter()
            .enumerate()
            .map(|(i, f)| f.clone().tab_index(0).tab_stop(i == stop))
            .collect();
        let still = applied(cx).reduce_motion;
        let first_scene = 2;
        let first_preset = first_scene + self.scenes.len();
        let first_picture = first_preset + PRESETS.len();

        let clear = self.clear_choice(&radios[0], &t, window, cx);
        let butterfly = swatch(
            "background-butterfly".into(),
            "Butterfly".into(),
            value == Some(ChatBackground::Butterfly),
            &radios[1],
            div()
                .absolute()
                .inset_0()
                .child(butterfly_preview(&self.flight, still)),
            &t,
            window,
            cx,
        )
        .on_click(cx.listener(|p, _, _, cx| p.pick(Some(ChatBackground::Butterfly), cx)));

        let scenes = self.scenes.iter().enumerate().map(|(n, saved)| {
            let id = saved.id.clone();
            let checked = matches!(&value, Some(ChatBackground::Scene { id: s }) if *s == id);
            swatch(
                SharedString::from(format!("background-scene-{id}")),
                saved.file.name.clone().into(),
                checked,
                &radios[first_scene + n],
                div().absolute().inset_0().child(scene_preview(
                    Arc::clone(saved),
                    t.bg_editor,
                    t.text_muted,
                    still,
                )),
                &t,
                window,
                cx,
            )
            .on_click(cx.listener(move |p, _, _, cx| {
                p.pick(Some(ChatBackground::Scene { id: id.clone() }), cx);
            }))
        });

        let presets = PRESETS.iter().enumerate().map(|(n, &(id, name))| {
            let checked = matches!(&value, Some(ChatBackground::Preset { id: p }) if p == id);
            swatch(
                SharedString::from(format!("background-{id}")),
                name.into(),
                checked,
                &radios[first_preset + n],
                div().absolute().inset_0().children(preset_fill(id, &t)),
                &t,
                window,
                cx,
            )
            .on_click(cx.listener(move |p, _, _, cx| {
                p.pick(Some(ChatBackground::Preset { id: id.to_string() }), cx);
            }))
        });

        let images = self.images.iter().flatten().enumerate().map(|(i, image)| {
            let name = image
                .name
                .clone()
                .unwrap_or_else(|| format!("Picture {}", i + 1));
            let checked =
                matches!(&value, Some(ChatBackground::Image { file }) if *file == image.file);
            let group = SharedString::from(format!("picture-{i}"));
            let (pick, remove, menu_file, keyed_file) = (
                image.file.clone(),
                image.file.clone(),
                image.file.clone(),
                image.file.clone(),
            );
            let (removed_name, menu_name, keyed_name) = (name.clone(), name.clone(), name.clone());
            let picker = cx.entity().downgrade();
            div()
                .group(group.clone())
                .relative()
                .child(
                    swatch(
                        group.clone(),
                        name.clone().into(),
                        checked,
                        &radios[first_picture + i],
                        img(swatch_picture(&image.path))
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                        &t,
                        window,
                        cx,
                    )
                    .on_key_down(cx.listener(move |p, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "delete" {
                            cx.stop_propagation();
                            p.remove_picture(&keyed_file, keyed_name.clone(), cx);
                        }
                    }))
                    .on_click(cx.listener(move |p, _, _, cx| {
                        p.pick(Some(ChatBackground::Image { file: pick.clone() }), cx);
                    }))
                    .context_menu(move |menu, _, _| {
                        let (picker, file, name) =
                            (picker.clone(), menu_file.clone(), menu_name.clone());
                        let delete = PopupMenuItem::element(|_, cx| {
                            div()
                                .text_color(patchwork_ui::theme(cx).danger)
                                .child("Remove")
                        })
                        .icon(IconName::X)
                        .on_click(move |_, _, cx| {
                            let _ = picker
                                .update(cx, |p, cx| p.remove_picture(&file, name.clone(), cx));
                        });
                        menu.min_w(px(140.)).item(delete)
                    }),
                )
                .child(
                    patchwork_ui::button(SharedString::from(format!("remove-picture-{i}")))
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(muted)
                                .hover(t.bg_elevated)
                                .active(t.bg_elevated),
                        )
                        .accessibility_label(format!("Remove {name}"))
                        .group("remove-picture")
                        .absolute()
                        .top(px(2.))
                        .right(px(2.))
                        .size_4()
                        .p_0()
                        .rounded_full()
                        .border_1()
                        .border_color(t.border_strong)
                        .bg(t.bg_elevated)
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .focus(|s| s.opacity(1.))
                        .child(
                            div()
                                .text_color(muted)
                                .group_hover("remove-picture", move |s| s.text_color(fg))
                                .child(icon(IconName::X, 9.)),
                        )
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.remove_picture(&remove, removed_name.clone(), cx);
                        })),
                )
        });

        let importing = self.importing;
        let width = Rc::clone(&self.grid_width);
        let measure = canvas(
            move |bounds, _, _| width.set(bounds.size.width.into()),
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        let add_btn = add_tile("choose-picture", "Add background", &t).when(!importing, |b| {
            b.on_click(cx.listener(|p, _, _, cx| p.choose_picture(cx)))
        });

        div()
            .on_key_down(cx.listener(Self::on_key))
            .child(
                RadioGroup::new("chat-background")
                    .aria_label(self.label)
                    .relative()
                    .flex()
                    .flex_wrap()
                    .gap(px(GAP))
                    .child(measure)
                    .child(clear)
                    .child(butterfly)
                    .children(scenes)
                    .children(presets)
                    .children(images)
                    .when(importing, |g| {
                        g.child(
                            div()
                                .id("adding-picture")
                                .role(Role::Status)
                                .aria_label("Adding the picture")
                                .m(px(7.))
                                .w(px(CARD - 14.))
                                .h(px(PICTURE))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(radius_sm()))
                                .border_1()
                                .border_color(t.border)
                                .child(Spinner::new().with_size(gpui::px(18.)).color(muted)),
                        )
                    })
                    .child(add_btn),
            )
            .children(self.undo.as_ref().map(|(name, _)| {
                div()
                    .id("picture-removed")
                    .role(Role::Status)
                    .flex()
                    .items_center()
                    .gap_2()
                    .pt_2()
                    .text_size(px(fs_sm()))
                    .text_color(muted)
                    .child(div().min_w_0().truncate().child(format!("Removed {name}")))
                    .child(
                        patchwork_ui::button("undo-remove-picture")
                            .text()
                            .accessibility_label("Undo")
                            .group("undo-remove-picture")
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.accent_text)
                                    .group_hover("undo-remove-picture", gpui::Styled::underline)
                                    .child("Undo"),
                            )
                            .on_click(cx.listener(|p, _, _, cx| p.take_back(cx))),
                    )
            }))
            .children(self.error.clone().map(|e| {
                div()
                    .id("picker-error")
                    .role(Role::Alert)
                    .pt_2()
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(e)
            }))
            .line_height(relative(1.5))
    }
}
