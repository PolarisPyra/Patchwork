//! The chip a dropped file, folder or picture is shown as, in a message and before it is sent.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use quilt::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui::{ElementId, ObjectFit, SharedString, div, img, prelude::*, px};
use crate::icons::{IconName, icon};
use crate::{Theme, Toast, push_toast, radius, theme};
use patchwork_domain::chats::{Attachment, AttachmentKind};

fn kind_name(kind: AttachmentKind) -> IconName {
    match kind {
        AttachmentKind::Image => IconName::Image,
        AttachmentKind::File => IconName::File,
        AttachmentKind::Folder => IconName::FolderSimple,
    }
}

/// Whether the file at `path` is a picture the app can draw, though agents may not take it as one,
/// such as an SVG, so its chip still shows a thumbnail.
fn drawable(path: &str) -> bool {
    use gpui::ImageDecoder as _;
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        ext.eq_ignore_ascii_case("svg")
            || gpui::DefaultImageDecoder
                .extensions()
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// The side of the square a chip's picture or icon shows in.
const CHIP_THUMBNAIL: f32 = 18.;

/// Whether the file at `path` is an SVG, which is drawn rather than decoded.
fn is_svg(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("svg"))
}

/// A dropped file, folder, or image as a slim one-line chip of its icon and name.
///
/// A picture shows its thumbnail, or its icon if it cannot be read, and the full path shows on
/// hover. A click shows a picture in the preview and opens a file or folder in the system's app.
pub fn attachment_chip(
    id: impl Into<SharedString>,
    a: &Attachment,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let name = kind_name(a.kind);
    let muted = t.text_muted;
    // A place on disk reads as a link to it.
    let ink = t.accent_text;
    let picture = a.kind == AttachmentKind::Image || drawable(&a.path);
    let thumbnail = div()
        .flex()
        .flex_none()
        .size(px(CHIP_THUMBNAIL))
        .items_center()
        .justify_center()
        .rounded(px(crate::radius_sm()))
        .overflow_hidden();
    let media = if picture {
        // An SVG is drawn as itself; any other picture is decoded at the chip's size.
        let source: gpui::ImageSource = if is_svg(&a.path) {
            PathBuf::from(&a.path).into()
        } else {
            crate::thumbnails::thumbnail(
                &a.path,
                crate::thumbnails::Fit::Box {
                    width: CHIP_THUMBNAIL,
                    height: CHIP_THUMBNAIL,
                },
            )
        };
        thumbnail.child(
            img(source)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    icon(IconName::Image, 14.)
                        .text_color(muted)
                        .into_any_element()
                }),
        )
    } else {
        thumbnail.child(icon(name, 14.).text_color(ink))
    };
    let label = a.name.clone();
    let chip = quilt::h_flex()
        .id(ElementId::Name(id.into()))
        .flex_none()
        .gap_1()
        .h_6()
        .px_1p5()
        .max_w(px(260.))
        .rounded(px(crate::radius_sm()))
        .text_color(ink)
        .hover(|s| s.bg(t.bg_hover))
        .cursor_pointer()
        .tooltip(crate::text_tooltip(a.path.clone()))
        // The press is the chip's: without this the chat's text selection starts on it and the
        // release never reaches the click.
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(media)
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(crate::font_mono())
                .text_size(px(crate::fs_xs()))
                .child(label),
        );
    if picture {
        chip.on_click(preview_image(a))
    } else {
        let path = PathBuf::from(&a.path);
        chip.on_click(move |_, _, cx| crate::open_with_system(&path, cx))
    }
}

/// An attachment shown over the workspace below its title bar.
#[derive(Debug)]
pub struct ImagePreview {
    path: PathBuf,
    name: String,
    view: Rc<Cell<View>>,
    focus: gpui::FocusHandle,
    previous: Option<gpui::FocusHandle>,
    /// The picture decoded for this preview, freed when the preview closes.
    images: gpui::Entity<gpui::RetainAllImageCache>,
}

type PreviewChange = Rc<dyn Fn(Option<ImagePreview>, &mut gpui::App)>;
struct PreviewHost(PreviewChange);
impl gpui::Global for PreviewHost {}

/// Attach the image viewer to the workspace overlay.
pub fn on_preview(
    cx: &mut gpui::App,
    change: impl Fn(Option<ImagePreview>, &mut gpui::App) + 'static,
) {
    cx.set_global(PreviewHost(Rc::new(change)));
}

fn show(preview: Option<ImagePreview>, cx: &mut gpui::App) {
    let change = Rc::clone(&cx.global::<PreviewHost>().0);
    change(preview, cx);
}

pub fn preview_image(
    a: &Attachment,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + use<> {
    let path = PathBuf::from(&a.path);
    let name = a.name.clone();
    move |_, window, cx| {
        cx.stop_propagation();
        let previous = window.focused(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        show(
            Some(ImagePreview {
                path: path.clone(),
                name: name.clone(),
                view: Rc::new(Cell::new(View::FIT)),
                focus,
                previous,
                images: gpui::RetainAllImageCache::new(cx),
            }),
            cx,
        );
    }
}

impl ImagePreview {
    /// Cover the content and status bar, leaving the window controls usable.
    pub fn layer(&self, window: &mut gpui::Window, cx: &mut gpui::App) -> gpui::AnyElement {
        let Self {
            path,
            name,
            view,
            focus,
            previous,
            images,
        } = self;
        let previous = previous.clone();
        let close = Rc::new(move |window: &mut gpui::Window, cx: &mut gpui::App| {
            if let Some(handle) = &previous {
                window.focus(handle, cx);
            }
            show(None, cx);
        });
        let t = *theme(cx);
        let viewport = window.viewport_size();
        let padding = quilt::window::window_paddings(window);
        let radii = quilt::window::window_corner_radii(window);
        let top = px(crate::TOOLBAR_H);
        let vw = (viewport.width - padding.left - padding.right)
            .as_f32()
            .max(1.);
        let vh = (viewport.height - padding.top - padding.bottom - top)
            .as_f32()
            .max(1.);
        let center = (
            padding.left.as_f32() + vw / 2.,
            (padding.top + top).as_f32() + vh / 2.,
        );
        let resource = gpui::Resource::from(path.clone());
        let decoded = images
            .update(cx, |images, cx| images.load(&resource, window, cx))
            .and_then(Result::ok);
        let natural = decoded.as_ref().map_or((vw, vh), |image| {
            let size = image.size(0);
            (size.width.0 as f32, size.height.0 as f32)
        });
        let frame = Frame::new(vw, vh, natural);
        let cur = frame.clamp(view.get());
        view.set(cur);
        let (w, h) = (frame.w * cur.scale, frame.h * cur.scale);
        let inside = move |pos: gpui::Point<gpui::Pixels>| {
            (pos.x.as_f32() - center.0 - cur.x).abs() <= w / 2.
                && (pos.y.as_f32() - center.1 - cur.y).abs() <= h / 2.
        };
        let image = div()
            .absolute()
            .left(px((vw - w) / 2. + cur.x))
            .top(px((vh - h) / 2. + cur.y))
            .w(px(w))
            .h(px(h))
            .child(
                div()
                    .size_full()
                    .child(
                        img(path.clone())
                            .image_cache(images)
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .with_fallback(move || {
                                div()
                                    .text_color(t.text_muted)
                                    .child("Image unavailable")
                                    .into_any_element()
                            }),
                    )
                    .context_menu({
                        let path = path.clone();
                        let name = name.clone();
                        move |menu, _, _| {
                            let path = path.clone();
                            let name = name.clone();
                            let decoded = decoded.clone();
                            menu.item(
                                image_menu_item("Copy Image", IconName::Copy, decoded.is_some())
                                    .on_click(move |_, window, cx| {
                                        if let Some(image) = &decoded {
                                            copy_image(std::sync::Arc::clone(image), window, cx);
                                        }
                                    }),
                            )
                            .item(
                                image_menu_item("Save As…", IconName::DownloadSimple, true)
                                    .on_click(move |_, window, cx| {
                                        save_image(path.clone(), &name, window, cx);
                                    }),
                            )
                        }
                    }),
            );
        let stage = div()
            .id("image-preview-stage")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .cursor(if cur.drag.is_some() {
                gpui::CursorStyle::ClosedHand
            } else {
                gpui::CursorStyle::Arrow
            })
            .on_mouse_down(gpui::MouseButton::Left, {
                let view = Rc::clone(view);
                move |e, _, cx| {
                    cx.stop_propagation();
                    let mut cur = view.get();
                    cur.drag = Some((e.position, cur.x, cur.y, inside(e.position)));
                    view.set(cur);
                }
            })
            .on_mouse_move({
                let view = Rc::clone(view);
                move |e, window, _| {
                    let mut cur = view.get();
                    let Some((start, origin_x, origin_y, true)) = cur.drag else {
                        return;
                    };
                    if e.pressed_button == Some(gpui::MouseButton::Left) {
                        cur.x = origin_x + (e.position.x - start.x).as_f32();
                        cur.y = origin_y + (e.position.y - start.y).as_f32();
                    } else {
                        cur.drag = None;
                    }
                    view.set(frame.clamp(cur));
                    window.refresh();
                }
            })
            .on_mouse_up_out(gpui::MouseButton::Left, {
                let view = Rc::clone(view);
                move |_, window, _| {
                    let mut cur = view.get();
                    if cur.drag.take().is_some() {
                        view.set(cur);
                        window.refresh();
                    }
                }
            })
            .on_mouse_up(gpui::MouseButton::Left, {
                let close = Rc::clone(&close);
                let view = Rc::clone(view);
                move |e, window, cx| {
                    let mut cur = view.get();
                    let Some((start, _, _, on_image)) = cur.drag.take() else {
                        return;
                    };
                    if !on_image
                        && !inside(e.position)
                        && (e.position.x - start.x)
                            .as_f32()
                            .hypot((e.position.y - start.y).as_f32())
                            < 4.
                    {
                        close(window, cx);
                        return;
                    }
                    view.set(cur);
                    window.refresh();
                }
            })
            .on_scroll({
                let view = Rc::clone(view);
                move |e, window, cx| {
                    cx.stop_propagation();
                    let dy = e.delta.pixel_delta(window.line_height()).y.as_f32();
                    view.set(frame.zoom(
                        view.get(),
                        (dy * 0.0025).exp(),
                        e.position.x.as_f32() - center.0,
                        e.position.y.as_f32() - center.1,
                    ));
                    window.refresh();
                }
            })
            .child(image);
        let step = |id: &'static str, glyph: IconName, label: &'static str, by: f32| {
            let view = Rc::clone(view);
            tool_button(id, glyph, label).on_click(move |_, window, _| {
                view.set(frame.zoom(view.get(), by, 0., 0.));
                window.refresh();
            })
        };
        div()
            .id("image-preview")
            .absolute()
            .top(top)
            .bottom_0()
            .left_0()
            .right_0()
            .occlude()
            .track_focus(focus)
            .on_key_down({
                let close = Rc::clone(&close);
                move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        close(window, cx);
                    }
                    cx.stop_propagation();
                }
            })
            .overflow_hidden()
            .child(
                crate::scrim(0.78)
                    .rounded_bl(radii.bottom_left)
                    .rounded_br(radii.bottom_right),
            )
            .child(stage)
            .child(
                div()
                    .absolute()
                    .top_3()
                    .right_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .occlude()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .p_1()
                            .rounded(px(radius()))
                            .bg(t.bg_elevated)
                            .child(step(
                                "image-preview-zoom-in",
                                IconName::MagnifyingGlassPlus,
                                "Zoom in",
                                ZOOM_STEP,
                            ))
                            .child(step(
                                "image-preview-zoom-out",
                                IconName::MagnifyingGlassMinus,
                                "Zoom out",
                                1. / ZOOM_STEP,
                            ))
                            .child(
                                tool_button(
                                    "image-preview-reset",
                                    IconName::ArrowCounterClockwise,
                                    "Reset zoom",
                                )
                                .on_click({
                                    let view = Rc::clone(view);
                                    move |_, window, _| {
                                        view.set(View::FIT);
                                        window.refresh();
                                    }
                                }),
                            )
                            .child(
                                tool_button("image-preview-save", IconName::DownloadSimple, "Save")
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
                                    IconName::ArrowSquareOut,
                                    "Open in browser",
                                )
                                .on_click({
                                    let path = path.clone();
                                    move |_, _, cx| crate::open_url(&file_url(&path), cx)
                                }),
                            ),
                    )
                    .child(
                        div().p_1().rounded(px(radius())).bg(t.bg_elevated).child(
                            tool_button("close-image-preview", IconName::X, "Close")
                                .on_click(move |_, window, cx| close(window, cx)),
                        ),
                    ),
            )
            .into_any_element()
    }
}

const ZOOM_STEP: f32 = 1.25;
const MIN_ZOOM: f32 = 1.;
const MAX_ZOOM: f32 = 8.;

#[derive(Clone, Copy, Debug)]
struct View {
    scale: f32,
    x: f32,
    y: f32,
    drag: Option<(gpui::Point<gpui::Pixels>, f32, f32, bool)>,
}

impl View {
    const FIT: Self = Self {
        scale: 1.,
        x: 0.,
        y: 0.,
        drag: None,
    };
}

fn image_menu_item(label: &'static str, glyph: IconName, enabled: bool) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        div()
            .flex()
            .items_center()
            .min_w_40()
            .when(enabled, Styled::cursor_pointer)
            .h_9()
            .px_2()
            .gap_2p5()
            .text_size(px(crate::fs_md()))
            .child(icon(glyph, 16.).text_color(theme(cx).text_muted))
            .child(label)
    })
    .accessibility_label(label)
    .disabled(!enabled)
}

fn tool_button(id: &'static str, glyph: IconName, label: &'static str) -> quilt::button::Button {
    crate::button(id)
        .ghost()
        .with_size(quilt::Size::Size(px(crate::TOOLBAR_H * 0.85)))
        .tooltip(label)
        .icon(glyph)
        .accessibility_label(label)
}

fn file_url(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let (unc, body) = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        (false, rest)
    } else if let Some(rest) = raw.strip_prefix(r"\\") {
        (true, rest)
    } else {
        (false, raw.as_ref())
    };
    let text = body.replace('\\', "/");
    let mut url = String::from("file://");
    if !unc && !text.starts_with('/') {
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

fn clipboard_png(image: &gpui::RenderImage) -> Option<gpui::Image> {
    use image::ImageEncoder as _;
    let size = image.size(0);
    let mut rgba = image.as_bytes(0)?.to_vec();
    // GPUI stores decoded pixels in BGRA order.
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            &rgba,
            size.width.0.try_into().ok()?,
            size.height.0.try_into().ok()?,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(gpui::Image::from_bytes(gpui::ImageFormat::PNG, bytes))
}

fn copy_image(
    image: std::sync::Arc<gpui::RenderImage>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let png = cx
            .background_spawn(async move { clipboard_png(&image) })
            .await;
        if let Some(image) = png {
            cx.update(|cx| patchwork_clipboard::write(gpui::ClipboardItem::new_image(&image), cx));
        } else {
            let _ = handle.update(cx, |_, window, cx| {
                push_toast(Toast::error("Couldn't copy the image"), window, cx);
            });
        }
    })
    .detach();
}

fn save_image(source: PathBuf, name: &str, window: &mut gpui::Window, cx: &mut gpui::App) {
    let downloads = dirs::download_dir().filter(|dir| dir.is_dir());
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

#[derive(Clone, Copy, Debug)]
struct Frame {
    vw: f32,
    vh: f32,
    w: f32,
    h: f32,
}

impl Frame {
    fn new(vw: f32, vh: f32, (w, h): (f32, f32)) -> Self {
        let fit = (vw * 0.94 / w).min(vh * 0.86 / h).min(1.);
        Self {
            vw,
            vh,
            w: w * fit,
            h: h * fit,
        }
    }

    fn clamp(self, mut view: View) -> View {
        let dx = ((self.w * view.scale - self.vw) / 2.).max(0.);
        let dy = ((self.h * view.scale - self.vh) / 2.).max(0.);
        view.x = view.x.clamp(-dx, dx);
        view.y = view.y.clamp(-dy, dy);
        view
    }

    fn zoom(self, view: View, factor: f32, x: f32, y: f32) -> View {
        let scale = (view.scale * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let ratio = scale / view.scale;
        self.clamp(View {
            scale,
            x: x - (x - view.x) * ratio,
            y: y - (y - view.y) * ratio,
            drag: None,
        })
    }
}
