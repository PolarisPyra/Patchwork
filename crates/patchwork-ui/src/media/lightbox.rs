//! Unified media lightbox drawn over the workspace below its title bar for images and videos.
//!
//! GIFs intentionally do not open in this lightbox; they stay as inline animated embeds.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, CursorStyle, Entity, FocusHandle, MouseButton, ObjectFit, Pixels,
    Point, RetainAllImageCache, SharedString, Window, div, img, prelude::*, px,
};
use quilt::menu::{ContextMenuExt as _, PopupMenuItem};

use super::video::{SEEK_STEP_SECS, VideoController, video_controller};
use super::video_view::{VideoPlayerView, VideoPresentation};
use crate::icons::{IconName, icon};
use crate::{Toast, icon_button, open_url, open_with_system, push_toast, radius, theme};
use patchwork_domain::chats::Attachment;

enum MediaContent {
    Image {
        path: PathBuf,
        name: String,
        view: Rc<Cell<View>>,
        /// The picture decoded for this preview, freed when the preview closes.
        images: Entity<RetainAllImageCache>,
    },
    Video {
        path: PathBuf,
        name: String,
        controller: Entity<VideoController>,
        player: Entity<VideoPlayerView>,
    },
}

/// An image or video shown in an expanded lightbox over the workspace below its title bar.
pub struct MediaPreview {
    content: MediaContent,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
}

impl std::fmt::Debug for MediaPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match &self.content {
            MediaContent::Image { .. } => "Image",
            MediaContent::Video { .. } => "Video",
        };
        f.debug_struct("MediaPreview")
            .field("kind", &kind)
            .finish_non_exhaustive()
    }
}

type PreviewChange = Rc<dyn Fn(Option<MediaPreview>, &mut App)>;
struct PreviewHost(PreviewChange);
impl gpui::Global for PreviewHost {}

/// Attach the media lightbox to the workspace overlay.
pub fn on_preview(cx: &mut App, change: impl Fn(Option<MediaPreview>, &mut App) + 'static) {
    cx.set_global(PreviewHost(Rc::new(change)));
}

fn show(preview: Option<MediaPreview>, cx: &mut App) {
    let change = Rc::clone(&cx.global::<PreviewHost>().0);
    change(preview, cx);
}

/// Opens the expanded media lightbox for an image file.
pub fn open_image_preview(
    path: PathBuf,
    name: impl Into<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let previous = window.focused(cx);
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    show(
        Some(MediaPreview {
            content: MediaContent::Image {
                path,
                name: name.into(),
                view: Rc::new(Cell::new(View::FIT)),
                images: RetainAllImageCache::new(cx),
            },
            focus,
            previous,
        }),
        cx,
    );
}

/// Opens the expanded media lightbox for a video, reusing its shared [`VideoController`].
pub fn open_video_preview(
    controller: Entity<VideoController>,
    name: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    let name: SharedString = name.into();
    let path = controller.read(cx).path().to_path_buf();
    let previous = window.focused(cx);
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    let player = cx.new(|cx| {
        VideoPlayerView::new(
            "lightbox-video",
            controller.clone(),
            name.clone(),
            VideoPresentation::Lightbox,
            cx,
        )
    });
    show(
        Some(MediaPreview {
            content: MediaContent::Video {
                path,
                name: name.to_string(),
                controller,
                player,
            },
            focus,
            previous,
        }),
        cx,
    );
}

/// Click handler that opens an image attachment in the media lightbox.
pub fn preview_image(a: &Attachment) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
    let path = PathBuf::from(&a.path);
    let name = a.name.clone();
    move |_, window, cx| {
        cx.stop_propagation();
        open_image_preview(path.clone(), name.clone(), window, cx);
    }
}

/// Click handler that opens a video attachment in the media lightbox.
pub fn preview_video(a: &Attachment) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
    let path = PathBuf::from(&a.path);
    let name = a.name.clone();
    move |_, window, cx| {
        cx.stop_propagation();
        let controller = video_controller(path.clone(), cx);
        open_video_preview(controller, name.clone(), window, cx);
    }
}

type CloseFn = Rc<dyn Fn(&mut Window, &mut App)>;

impl MediaPreview {
    /// Cover the content and status bar, leaving the window controls usable.
    pub fn layer(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let previous = self.previous.clone();
        let close: CloseFn = Rc::new(move |window: &mut Window, cx: &mut App| {
            if let Some(handle) = &previous {
                window.focus(handle, cx);
            }
            show(None, cx);
        });
        match &self.content {
            MediaContent::Image {
                path,
                name,
                view,
                images,
            } => self.image_layer(path, name, view, images, &close, window, cx),
            MediaContent::Video {
                path,
                name,
                controller,
                player,
            } => self.video_layer(path, name, controller, player, &close, window, cx),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "splits image lightbox layout cleanly from layer()"
    )]
    fn image_layer(
        &self,
        path: &Path,
        name: &str,
        view: &Rc<Cell<View>>,
        images: &Entity<RetainAllImageCache>,
        close: &CloseFn,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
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
        let path_buf = path.to_path_buf();
        let resource = gpui::Resource::from(path_buf.clone());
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
        let inside = move |pos: Point<Pixels>| {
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
                        img(path_buf.clone())
                            .image_cache(images)
                            .id("media-preview-image")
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
                        let path = path_buf.clone();
                        let name = name.to_string();
                        move |menu, _, _| {
                            let path = path.clone();
                            let name = name.clone();
                            let decoded = decoded.clone();
                            menu.item(
                                media_menu_item("Copy Image", IconName::Copy, decoded.is_some())
                                    .on_click(move |_, window, cx| {
                                        if let Some(image) = &decoded {
                                            copy_image(std::sync::Arc::clone(image), window, cx);
                                        }
                                    }),
                            )
                            .item(
                                media_menu_item("Save As…", IconName::DownloadSimple, true)
                                    .on_click(move |_, window, cx| {
                                        save_media(path.clone(), &name, "image", window, cx);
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
                CursorStyle::ClosedHand
            } else {
                CursorStyle::Arrow
            })
            .on_mouse_down(MouseButton::Left, {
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
                    if e.pressed_button == Some(MouseButton::Left) {
                        cur.x = origin_x + (e.position.x - start.x).as_f32();
                        cur.y = origin_y + (e.position.y - start.y).as_f32();
                    } else {
                        cur.drag = None;
                    }
                    view.set(frame.clamp(cur));
                    window.refresh();
                }
            })
            .on_mouse_up_out(MouseButton::Left, {
                let view = Rc::clone(view);
                move |_, window, _| {
                    let mut cur = view.get();
                    if cur.drag.take().is_some() {
                        view.set(cur);
                        window.refresh();
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let close = Rc::clone(close);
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

        let zoom_in = icon_button(
            "image-preview-zoom-in",
            IconName::MagnifyingGlassPlus,
            "Zoom in",
            false,
            cx,
        )
        .tooltip("Zoom in")
        .on_click({
            let view = Rc::clone(view);
            move |_, window, _| {
                view.set(frame.zoom(view.get(), ZOOM_STEP, 0., 0.));
                window.refresh();
            }
        });
        let zoom_out = icon_button(
            "image-preview-zoom-out",
            IconName::MagnifyingGlassMinus,
            "Zoom out",
            false,
            cx,
        )
        .tooltip("Zoom out")
        .on_click({
            let view = Rc::clone(view);
            move |_, window, _| {
                view.set(frame.zoom(view.get(), 1. / ZOOM_STEP, 0., 0.));
                window.refresh();
            }
        });
        let reset = icon_button(
            "image-preview-reset",
            IconName::ArrowCounterClockwise,
            "Reset zoom",
            false,
            cx,
        )
        .tooltip("Reset zoom")
        .on_click({
            let view = Rc::clone(view);
            move |_, window, _| {
                view.set(View::FIT);
                window.refresh();
            }
        });
        let save = icon_button(
            "image-preview-save",
            IconName::DownloadSimple,
            "Save",
            false,
            cx,
        )
        .tooltip("Save")
        .on_click({
            let path = path_buf.clone();
            let name = name.to_string();
            move |_, window, cx| {
                save_media(path.clone(), &name, "image", window, cx);
            }
        });
        let open_browser = icon_button(
            "image-preview-open",
            IconName::ArrowSquareOut,
            "Open in browser",
            false,
            cx,
        )
        .tooltip("Open in browser")
        .on_click({
            let path = path_buf;
            move |_, _, cx| open_url(&file_url(&path), cx)
        });
        let close_btn = icon_button("close-image-preview", IconName::X, "Close", false, cx)
            .tooltip("Close")
            .on_click({
                let close = Rc::clone(close);
                move |_, window, cx| close(window, cx)
            });

        div()
            .id("image-preview")
            .absolute()
            .top(top)
            .bottom_0()
            .left_0()
            .right_0()
            .occlude()
            .track_focus(&self.focus)
            .on_key_down({
                let close = Rc::clone(close);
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
                    .gap_2()
                    .occlude()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(px(radius()))
                            .bg(t.bg_elevated)
                            .child(zoom_in)
                            .child(zoom_out)
                            .child(reset)
                            .child(save)
                            .child(open_browser),
                    )
                    .child(
                        div()
                            .p_1()
                            .rounded(px(radius()))
                            .bg(t.bg_elevated)
                            .child(close_btn),
                    ),
            )
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "splits video lightbox layout cleanly from layer()"
    )]
    fn video_layer(
        &self,
        path: &Path,
        name: &str,
        controller: &Entity<VideoController>,
        player: &Entity<VideoPlayerView>,
        close: &CloseFn,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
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

        let aspect = controller.read(cx).aspect_ratio().clamp(0.4, 2.6);
        let max_w = (vw * 0.88).clamp(320., 1280.);
        let max_h = (vh * 0.82).clamp(240., 840.);
        // Reserve ~76px for the control bar so the video stage maintains its natural ratio.
        let controls_h = 76.;
        let stage_max_h = (max_h - controls_h).max(160.);
        let (box_w, box_h) = if max_w / stage_max_h > aspect {
            (
                (stage_max_h * aspect).clamp(360., max_w),
                stage_max_h + controls_h,
            )
        } else {
            (max_w, (max_w / aspect).min(stage_max_h) + controls_h)
        };

        let path_buf = path.to_path_buf();
        let save = icon_button(
            "video-preview-save",
            IconName::DownloadSimple,
            "Save",
            false,
            cx,
        )
        .tooltip("Save")
        .on_click({
            let path = path_buf.clone();
            let name = name.to_string();
            move |_, window, cx| {
                save_media(path.clone(), &name, "video", window, cx);
            }
        });
        let open_external = icon_button(
            "video-preview-open",
            IconName::ArrowSquareOut,
            "Open in default app",
            false,
            cx,
        )
        .tooltip("Open in default app")
        .on_click({
            let path = path_buf;
            move |_, _, cx| open_with_system(&path, cx)
        });
        let close_btn = icon_button("close-video-preview", IconName::X, "Close", false, cx)
            .tooltip("Close")
            .on_click({
                let close = Rc::clone(close);
                move |_, window, cx| close(window, cx)
            });

        let controller_keys = controller.clone();
        let close_keys = Rc::clone(close);
        let close_scrim = Rc::clone(close);

        div()
            .id("video-preview")
            .absolute()
            .top(top)
            .bottom_0()
            .left_0()
            .right_0()
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(move |event, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => close_keys(window, cx),
                    "space" => controller_keys.update(cx, VideoController::toggle_play),
                    "left" => {
                        controller_keys.update(cx, |c, cx| c.step(-SEEK_STEP_SECS, cx));
                    }
                    "right" => {
                        controller_keys.update(cx, |c, cx| c.step(SEEK_STEP_SECS, cx));
                    }
                    "m" => controller_keys.update(cx, VideoController::toggle_mute),
                    _ => {}
                }
                cx.stop_propagation();
            })
            .overflow_hidden()
            .child(
                crate::scrim(0.78)
                    .rounded_bl(radii.bottom_left)
                    .rounded_br(radii.bottom_right),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cx.stop_propagation();
                        close_scrim(window, cx);
                    })
                    .child(
                        div()
                            .w(px(box_w))
                            .h(px(box_h))
                            .rounded(px(radius()))
                            .border_1()
                            .border_color(t.border)
                            .overflow_hidden()
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(player.clone()),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top_3()
                    .right_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .occlude()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(px(radius()))
                            .bg(t.bg_elevated)
                            .child(save)
                            .child(open_external),
                    )
                    .child(
                        div()
                            .p_1()
                            .rounded(px(radius()))
                            .bg(t.bg_elevated)
                            .child(close_btn),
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
    drag: Option<(Point<Pixels>, f32, f32, bool)>,
}

impl View {
    const FIT: Self = Self {
        scale: 1.,
        x: 0.,
        y: 0.,
        drag: None,
    };
}

fn media_menu_item(label: &'static str, glyph: IconName, enabled: bool) -> PopupMenuItem {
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

fn copy_image(image: std::sync::Arc<gpui::RenderImage>, window: &mut Window, cx: &mut App) {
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

fn save_media(source: PathBuf, name: &str, noun: &'static str, window: &mut Window, cx: &mut App) {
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
                    Toast::error(format!("Couldn't save the {noun}. {error}")),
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
