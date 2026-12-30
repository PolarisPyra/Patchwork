use gpui::{App};
use loom_core::{Element, ElementKind};
use patchwork_ui::{fs_sm, fs_xs, radius_sm, theme};
use crate::screens::chat::messages::{is_image_name};
use crate::screens::chat::{Picked, Sheet, State};
use crate::shared::{TOUCH};
use crate::ui::{Ui as _, col, icon, row, text};

use super::dock::{small_button};
use super::{MOST_UPLOAD, PREVIEW, SIDE};

/// `bytes` as a short size, such as `2.4 MB` or `812 KB`.
pub(super) fn size_of(bytes: usize) -> String {
    const KB: f64 = 1024.;
    #[expect(clippy::cast_precision_loss, reason = "a file's size, shown rounded")]
    let bytes = bytes as f64;
    if bytes >= KB * KB {
        format!("{:.1} MB", bytes / KB / KB)
    } else {
        format!("{:.0} KB", (bytes / KB).ceil())
    }
}

/// Whether `bytes` start as a picture Android draws.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice()))
}

/// Adds a file the person picked to the originating chat's next message (active composer or saved
/// draft). `data` is `None` when the phone could not read it whole.
pub(in crate::screens::chat) fn attach(
    state: &mut State,
    token: u64,
    name: String,
    data: Option<Vec<u8>>,
) {
    let target_chat = (token != 0)
        .then(|| state.pending_picks.get(&token).cloned())
        .flatten();
    state.next_file = state.next_file.wrapping_add(1);
    let id = state.next_file;
    let files = match target_chat {
        Some(target) if target != state.chat => &mut state.drafts.entry(target).or_default().files,
        _ => &mut state.files,
    };
    let held: usize = files
        .iter()
        .filter_map(|file| file.data.as_ref().ok())
        .map(Vec::len)
        .sum();
    let data = match data {
        None => Err("Couldn't read this file. Remove it and pick it again"),
        Some(data) if held + data.len() > MOST_UPLOAD => {
            Err("Over the 50 MB limit. Remove it to send")
        }
        Some(data) => Ok(data),
    };
    let preview = data
        .as_ref()
        .ok()
        .filter(|bytes| is_image_name(&name) && is_picture(bytes))
        .map(|bytes| {
            let key = format!("chat-file-{id}");
            loom_android::image(&key, bytes);
            key
        });
    files.push(Picked {
        id,
        name,
        data,
        preview,
    });
}

/// The files picked for the next message, each with its size or why it can't go, and a way to
/// take it off.
pub(super) fn files(state: &State, cx: &App) -> Option<Element> {
    if state.files.is_empty() {
        return None;
    }
    let t = theme(cx);
    let mut list = col().pad_h(SIDE).pad_top(8.0).gap(4.0).with_key("files");
    for file in &state.files {
        let lead = match &file.preview {
            Some(key) => row().w(TOUCH).h(TOUCH).justify("center").with_child(
                Element::new(ElementKind::Image)
                    .with_prop("src", format!("data:{key}"))
                    .with_prop("fit", "cover")
                    .w(PREVIEW)
                    .h(PREVIEW)
                    .radius(radius_sm())
                    .clip(),
            ),
            None => row().w(TOUCH).h(PREVIEW).justify("center").with_child(icon(
                if is_image_name(&file.name) {
                    "image"
                } else {
                    "paperclip"
                },
                18.0,
                t.text_muted,
            )),
        };
        let (note, tint) = match &file.data {
            Ok(data) => (size_of(data.len()), t.text_subtle),
            Err(why) => ((*why).to_string(), t.danger),
        };
        let mut content = row().gap(8.0).grow(1.0).with_child(lead).with_child(
            col()
                .grow(1.0)
                .with_child(text(file.name.clone()).size(fs_sm()).fg(t.text).lines(1))
                .with_child(text(note).size(fs_xs()).fg(tint).lines(2)),
        );
        if let Some(key) = &file.preview {
            let preview_key = key.clone();
            let preview_name = file.name.clone();
            content = content
                .radius(radius_sm())
                .press(t.bg_hover)
                .label(&format!("Preview {}", file.name))
                .tap(move |shell, _| {
                    loom_android::call("keyboard_hide", "");
                    shell.screens.chat.sheet = Some(Sheet::Image {
                        key: preview_key.clone(),
                        name: preview_name.clone(),
                    });
                    shell.refresh();
                });
        }
        let id = file.id;
        list = list.with_child(
            row()
                .with_key(format!("file-{id}"))
                .gap(8.0)
                .with_child(content)
                .with_child(small_button(
                    format!("unpick-{id}"),
                    "x",
                    "Remove file",
                    cx,
                    move |shell, _| {
                        shell.screens.chat.files.retain(|file| file.id != id);
                        shell.refresh();
                    },
                )),
        );
    }
    Some(list)
}
