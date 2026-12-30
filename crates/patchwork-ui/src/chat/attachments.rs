//! The chip a dropped file, folder or picture is shown as, in a message and before it is sent.

use std::path::PathBuf;

use gpui::{ElementId, ObjectFit, SharedString, div, img, prelude::*, px};
use patchwork_domain::chats::Attachment;

use crate::Theme;
use crate::icons::{IconName, icon};
use crate::media::{MediaKind, is_svg, media_kind};

pub use crate::media::lightbox::{
    MediaPreview, on_preview, open_image_preview, open_video_preview, preview_image, preview_video,
};

/// The side of the square a chip's picture or icon shows in.
const CHIP_THUMBNAIL: f32 = 18.;

/// A dropped file, folder, video, or image as a slim one-line chip of its icon and name.
///
/// Images and GIFs show a small thumbnail (or an icon fallback if unreadable); videos show a film
/// icon. Clicking an image or video opens the expanded media lightbox, while GIFs, files, and
/// folders open with the system app when shown as chips.
pub fn attachment_chip(
    id: impl Into<SharedString>,
    a: &Attachment,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let kind = media_kind(a);
    let muted = t.text_muted;
    // A place on disk reads as a link to it.
    let ink = t.accent_text;
    let thumbnail = div()
        .flex()
        .flex_none()
        .size(px(CHIP_THUMBNAIL))
        .items_center()
        .justify_center()
        .rounded(px(crate::radius_sm()))
        .overflow_hidden();
    let media = match kind {
        MediaKind::Image | MediaKind::Gif => {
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
        }
        MediaKind::Video => thumbnail.child(icon(IconName::FilmStrip, 14.).text_color(ink)),
        MediaKind::File => thumbnail.child(icon(IconName::File, 14.).text_color(ink)),
        MediaKind::Folder => thumbnail.child(icon(IconName::FolderSimple, 14.).text_color(ink)),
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
    match kind {
        MediaKind::Image => chip.on_click(preview_image(a)),
        MediaKind::Video => chip.on_click(preview_video(a)),
        MediaKind::Gif | MediaKind::File | MediaKind::Folder => {
            let path = PathBuf::from(&a.path);
            chip.on_click(move |_, _, cx| crate::open_with_system(&path, cx))
        }
    }
}
