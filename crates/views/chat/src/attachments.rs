//! The chip a dropped file, folder or picture is shown as, in a message and before it is sent.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

use gpui::component::Sizable as _;
use gpui::component::attachment::{
    Attachment as Chip, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use gpui::{ElementId, ObjectFit, SharedString, img, prelude::*};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::Theme;
use patchwork_model::chats::{Attachment, AttachmentKind};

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
    Chip::new()
        .id(ElementId::Name(id.into()))
        .small()
        .tooltip(a.path.clone())
        .media(media)
        .content(
            AttachmentContent::new()
                .title(AttachmentTitle::new(a.name.clone()))
                .description(AttachmentDescription::new(name.kebab_name().to_uppercase())),
        )
}
