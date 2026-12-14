//! The chip a dropped file, folder or picture is shown as, in a message and before it is sent.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::component::{Sizable as _, WindowExt as _, button::ButtonVariants as _};
use gpui::component::attachment::{
    Attachment as Chip, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use gpui::component::dialog::DialogEntrance;
use gpui::{ElementId, ObjectFit, SharedString, div, img, prelude::*, px};
use crate::icons::{IconName, PhosphorIcon, icon};
use crate::{Theme, Toast, push_toast, radius, theme};
use patchwork_domain::chats::{Attachment, AttachmentKind};

fn kind_name(kind: AttachmentKind) -> IconName {
    match kind {
        AttachmentKind::Image => IconName::Image,
        AttachmentKind::File => IconName::File,
        AttachmentKind::Folder => IconName::Folder,
    }
}

/// Whether the file at `path` is a picture the app can draw, though agents may not take it as one,
/// such as an SVG, so its chip still shows a thumbnail.
fn drawable(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        let ext = ext.to_ascii_lowercase();
        gpui::Img::extensions().contains(&ext.as_str())
    })
}

/// A dropped file, folder, or image as gpui-kit's attachment chip, with its full path on hover.
/// A picture shows its thumbnail, or its icon if it cannot be read.
pub fn attachment_chip(id: impl Into<SharedString>, a: &Attachment, t: &Theme) -> Chip {
    let name = kind_name(a.kind);
    let muted = t.text_muted;
    let media = if a.kind == AttachmentKind::Image || drawable(&a.path) {
        AttachmentMedia::new().child(
            img(PathBuf::from(&a.path))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    icon(IconName::Image, 13.)
                        .text_color(muted)
                        .into_any_element()
                }),
        )
    } else {
        AttachmentMedia::new().child(icon(name, 13.).text_color(muted))
    };
    let mut chip = Chip::new();
    if a.kind == AttachmentKind::Image || drawable(&a.path) {
        chip = chip.cursor_pointer().on_click(preview_image(a));
    }
    chip.id(ElementId::Name(id.into()))
        .small()
        .tooltip(a.path.clone())
        .media(media)
        .content(
            AttachmentContent::new()
                .title(AttachmentTitle::new(a.name.clone()))
                .description(AttachmentDescription::new(name.kebab_name().to_uppercase())),
        )
}

pub fn preview_image(
    a: &Attachment,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + use<> {
    let path = PathBuf::from(&a.path);
    let name = a.name.clone();
    move |_, window, cx| {
        cx.stop_propagation();
        let path = path.clone();
        let name = name.clone();
        let view = Rc::new(Cell::new(View::FIT));
        window.open_dialog(cx, move |dialog, window, cx| {
            let t = *theme(cx);
            let viewport = window.viewport_size();
            let (vw, vh) = (viewport.width.as_f32(), viewport.height.as_f32());
            let cur = view.get();
            let (w, h) = (vw * cur.scale, vh * cur.scale);
            let image = img(path.clone())
                .object_fit(ObjectFit::Contain)
                .absolute()
                .left(px((vw - w) / 2. + cur.x))
                .top(px((vh - h) / 2. + cur.y))
                .w(px(w))
                .h(px(h))
                .with_fallback(move || {
                    div()
                        .text_color(t.text_muted)
                        .child("Image unavailable")
                        .into_any_element()
                });
            let stage = div()
                .id("image-preview-stage")
                .absolute()
                .inset_0()
                .overflow_hidden()
                .cursor(if cur.drag.is_some() {
                    gpui::CursorStyle::ClosedHand
                } else {
                    gpui::CursorStyle::OpenHand
                })
                .on_mouse_down(gpui::MouseButton::Left, {
                    let view = Rc::clone(&view);
                    move |e, window, _| {
                        let mut cur = view.get();
                        cur.drag = Some((e.position.x.as_f32(), e.position.y.as_f32()));
                        view.set(cur);
                        window.refresh();
                    }
                })
                .on_mouse_move({
                    let view = Rc::clone(&view);
                    move |e, window, _| {
                        let mut cur = view.get();
                        let Some((sx, sy)) = cur.drag else { return };
                        if e.pressed_button == Some(gpui::MouseButton::Left) {
                            let (px_, py_) = (e.position.x.as_f32(), e.position.y.as_f32());
                            cur.x += px_ - sx;
                            cur.y += py_ - sy;
                            cur.drag = Some((px_, py_));
                        } else {
                            cur.drag = None;
                        }
                        view.set(cur);
                        window.refresh();
                    }
                })
                .on_mouse_up(gpui::MouseButton::Left, {
                    let view = Rc::clone(&view);
                    move |_, window, _| {
                        let mut cur = view.get();
                        cur.drag = None;
                        view.set(cur);
                        window.refresh();
                    }
                })
                .on_scroll({
                    let view = Rc::clone(&view);
                    move |e, window, _| {
                        let dy = e.delta.pixel_delta(window.line_height()).y.as_f32();
                        let cur = view.get();
                        let scale = (cur.scale * (dy * 0.0025).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
                        let cx_ = e.position.x.as_f32() - vw / 2.;
                        let cy_ = e.position.y.as_f32() - vh / 2.;
                        let ratio = scale / cur.scale;
                        view.set(View {
                            scale,
                            x: cx_ - (cx_ - cur.x) * ratio,
                            y: cy_ - (cy_ - cur.y) * ratio,
                            drag: cur.drag,
                        });
                        window.refresh();
                    }
                })
                .child(image);
            let step = |id: &'static str, glyph: PhosphorIcon, label: &'static str, by: f32| {
                let view = Rc::clone(&view);
                tool_button(id, glyph, label).on_click(move |_, window, _| {
                    let cur = view.get();
                    let scale = (cur.scale * by).clamp(MIN_ZOOM, MAX_ZOOM);
                    let ratio = scale / cur.scale;
                    view.set(View {
                        scale,
                        x: cur.x * ratio,
                        y: cur.y * ratio,
                        drag: None,
                    });
                    window.refresh();
                })
            };
            dialog
                .close_button(false)
                .centered()
                .entrance(DialogEntrance::Fade)
                .w(viewport.width)
                .h(viewport.height)
                .p_0()
                .bg(gpui::transparent_black())
                .border_0()
                .rounded_none()
                .child(
                    div().relative().size_full().child(stage).child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .p_1()
                                    .rounded(px(radius()))
                                    .bg(t.bg_elevated)
                                    .child(step(
                                        "image-preview-zoom-in",
                                        PhosphorIcon::MagnifyingGlassPlus,
                                        "Zoom in",
                                        ZOOM_STEP,
                                    ))
                                    .child(step(
                                        "image-preview-zoom-out",
                                        PhosphorIcon::MagnifyingGlassMinus,
                                        "Zoom out",
                                        1. / ZOOM_STEP,
                                    ))
                                    .child(
                                        tool_button(
                                            "image-preview-reset",
                                            PhosphorIcon::ArrowCounterClockwise,
                                            "Reset zoom",
                                        )
                                        .on_click({
                                            let view = Rc::clone(&view);
                                            move |_, window, _| {
                                                view.set(View::FIT);
                                                window.refresh();
                                            }
                                        }),
                                    )
                                    .child(
                                        tool_button(
                                            "image-preview-save",
                                            PhosphorIcon::DownloadSimple,
                                            "Save",
                                        )
                                        .on_click({
                                            let path = path.clone();
                                            let name = name.clone();
                                            move |_, window, cx| {
                                                save_image(path.clone(), &name, window, cx);
                                            }
                                        }),
                                    )
                                    .child(
                                        tool_button(
                                            "image-preview-open",
                                            PhosphorIcon::ArrowSquareOut,
                                            "Open in browser",
                                        )
                                        .on_click({
                                            let path = path.clone();
                                            move |_, _, cx| cx.open_url(&file_url(&path))
                                        }),
                                    ),
                            )
                            .child(
                                div().p_1().rounded(px(radius())).bg(t.bg_elevated).child(
                                    tool_button("close-image-preview", PhosphorIcon::X, "Close")
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                ),
                            ),
                    ),
                )
        });
    }
}

const ZOOM_STEP: f32 = 1.25;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 8.;

#[derive(Clone, Copy)]
struct View {
    scale: f32,
    x: f32,
    y: f32,
    drag: Option<(f32, f32)>,
}

impl View {
    const FIT: Self = Self {
        scale: 1.,
        x: 0.,
        y: 0.,
        drag: None,
    };
}

fn tool_button(
    id: &'static str,
    glyph: PhosphorIcon,
    label: &'static str,
) -> gpui::component::button::Button {
    crate::button(id)
        .ghost()
        .small()
        .icon(glyph)
        .accessibility_label(label)
}

fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from("file://");
    if !text.starts_with('/') {
        url.push('/');
    }
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                url.push(char::from(byte));
            }
            _ => {
                let _ = write!(url, "%{byte:02X}");
            }
        }
    }
    url
}

fn save_image(source: PathBuf, name: &str, window: &mut gpui::Window, cx: &mut gpui::App) {
    let downloads = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Downloads"))
        .filter(|dir| dir.is_dir());
    let Some(dir) = downloads.or_else(|| source.parent().map(Path::to_path_buf)) else {
        push_toast(
            Toast::error("Couldn't find a folder to save to"),
            window,
            cx,
        );
        return;
    };
    let picked = cx.prompt_for_new_path(&dir, Some(name));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let error = match picked.await {
            Ok(Ok(Some(dest))) => cx
                .background_spawn(async move { std::fs::copy(&source, dest).map(|_| ()) })
                .await
                .err(),
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(error)) => Some(std::io::Error::other(error)),
        };
        if let Some(error) = error {
            let _ = handle.update(cx, |_, window, cx| {
                push_toast(
                    Toast::error(format!("Couldn't save the image. {error}")),
                    window,
                    cx,
                );
            });
        }
    })
    .detach();
}
