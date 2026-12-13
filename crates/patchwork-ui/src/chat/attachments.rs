//! The chip a dropped file, folder or picture is shown as, in a message and before it is sent.

use std::path::PathBuf;

use gpui::component::{Sizable as _, WindowExt as _, button::ButtonVariants as _};
use gpui::component::attachment::{
    Attachment as Chip, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
};
use gpui::{ElementId, ObjectFit, SharedString, div, img, prelude::*};
use crate::icons::{IconName, icon};
use crate::Theme;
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
    let title = a.name.clone();
    move |_, window, cx| {
        cx.stop_propagation();
        let path = path.clone();
        let title = title.clone();
        window.open_dialog(cx, move |dialog, window, _| {
            let viewport = window.viewport_size();
            dialog
                .close_button(false)
                .title(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().min_w_0().truncate().child(title.clone()))
                        .child(
                            crate::button("close-image-preview")
                                .ghost()
                                .small()
                                .icon(IconName::X)
                                .accessibility_label("Close")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
                .w(viewport.width * 0.8)
                .child(
                    img(path.clone())
                        .w_full()
                        .h(viewport.height * 0.65)
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(|| div().child("Image unavailable").into_any_element()),
                )
        });
    }
}
