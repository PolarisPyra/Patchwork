//! Media classification, animated GIF decoding, inline video playback, and unified media
//! lightbox preview.

pub mod gif;
pub mod lightbox;
pub mod video;
pub mod video_view;

use patchwork_domain::chats::{Attachment, AttachmentKind};

/// How an attachment or path should be grouped and rendered in messages and previews.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// Static image (PNG, JPEG, WebP, SVG, AVIF, BMP, ICO, etc.). Opens in the media lightbox.
    Image,
    /// Animated GIF. Renders inline as an animated embed without video controls or a lightbox.
    Gif,
    /// Playable video container (MP4, M4V, `WebM`, MOV, OGV, MKV). Renders with inline playback
    /// controls and opens in the media lightbox.
    Video,
    /// Non-media file attachment.
    File,
    /// Folder attachment.
    Folder,
}

impl MediaKind {
    /// Whether this attachment belongs in the top visual media group above file/folder chips.
    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Image | Self::Gif | Self::Video)
    }
}

/// Classifies an [`Attachment`] into its visual or file rendering kind.
#[must_use]
pub fn media_kind(attachment: &Attachment) -> MediaKind {
    match attachment.kind {
        AttachmentKind::Folder => MediaKind::Folder,
        AttachmentKind::Image => {
            if is_gif(&attachment.path) {
                MediaKind::Gif
            } else {
                MediaKind::Image
            }
        }
        AttachmentKind::File => media_kind_for_path(&attachment.path),
    }
}

/// Classifies a filesystem path by its extension.
#[must_use]
pub fn media_kind_for_path(path: &str) -> MediaKind {
    if is_gif(path) {
        MediaKind::Gif
    } else if is_video(path) {
        MediaKind::Video
    } else if is_drawable_image(path) {
        MediaKind::Image
    } else {
        MediaKind::File
    }
}

/// Whether `path` has a `.gif` extension.
#[must_use]
pub fn is_gif(path: &str) -> bool {
    extension(path).is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
}

/// Whether `path` is an SVG file.
#[must_use]
pub fn is_svg(path: &str) -> bool {
    extension(path).is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

/// Whether `path` has a playable video extension.
#[must_use]
pub fn is_video(path: &str) -> bool {
    extension(path).is_some_and(|ext| {
        ext.eq_ignore_ascii_case("mp4")
            || ext.eq_ignore_ascii_case("m4v")
            || ext.eq_ignore_ascii_case("webm")
            || ext.eq_ignore_ascii_case("mov")
            || ext.eq_ignore_ascii_case("ogv")
            || ext.eq_ignore_ascii_case("mkv")
    })
}

/// Whether `path` is a non-GIF image GPUI can render directly or via thumbnails.
#[must_use]
pub fn is_drawable_image(path: &str) -> bool {
    use gpui::ImageDecoder as _;
    extension(path).is_some_and(|ext| {
        !ext.eq_ignore_ascii_case("gif")
            && (ext.eq_ignore_ascii_case("svg")
                || gpui::DefaultImageDecoder
                    .extensions()
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known)))
    })
}

fn extension(path: &str) -> Option<&str> {
    let file = path.rsplit(['/', '\\']).next()?;
    file.rsplit_once('.').map(|(_, ext)| ext)
}
