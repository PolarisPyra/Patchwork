//! Handing the person a file, a notification or a message while the agent works.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use image::ImageFormat;
use patchwork_domain::chats::{CardAction, CardKind, ToolCard, image_media_type};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Cx, is_unc_path, open, required, row, spec, text};
use crate::core::Error;
use crate::core::chats::attachments::{
    HASH_DIGITS, MAX_ATTACHMENT_BYTES, MAX_IMAGE_DECODE_ALLOC_BYTES, MAX_IMAGE_DIMENSION,
};
use crate::core::events::WindowCommand;
use crate::core::notifications::DesktopNotice;

static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) const SEND_FILE: &str = "send_user_file";
pub(super) const NOTIFY: &str = "push_notification";
pub(super) const MESSAGE: &str = "send_message_to_user";

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            SEND_FILE,
            "Hand the person a file or image you made or found, shown inline on desktop and on their phone (Patchwork mobile app and connected chat apps). Use it whenever the user asks to see or receive an image, screenshot, chart, report, archive or export.",
            json!({
                "path": {"type": "string", "description": "The file, absolute or from the work folder"},
                "caption": {"type": "string", "description": "One line on what it is"},
            }),
            &["path"],
        ),
        spec(
            NOTIFY,
            "Show the person a desktop notification, for something they should see now even when Patchwork is in the background, such as a long build finishing.",
            json!({
                "title": {"type": "string"},
                "body": {"type": "string"},
            }),
            &["title"],
        ),
        spec(
            MESSAGE,
            "Tell the person something while you keep working, without ending the turn: progress, a warning or a finding. Shown as its own card in the transcript.",
            json!({
                "message": {"type": "string"},
                "level": {"type": "string", "enum": ["info", "success", "warning"]},
            }),
            &["message"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        SEND_FILE => send_file(cx, args),
        NOTIFY => notify(cx, args),
        MESSAGE => message(args),
        _ => return None,
    })
}

/// Whether `path` names a picture format directly supported by desktop, mobile, and gateways.
pub(super) fn is_picture(path: &Path) -> bool {
    path.to_str().is_some_and(|p| image_media_type(p).is_some())
}

/// Whether `path` has a raster image extension supported by `image` that should be validated and
/// snapshotted.
fn is_picture_candidate(path: &Path) -> bool {
    is_picture(path) || ImageFormat::from_path(path).is_ok()
}

/// Sanitizes a file stem for storage inside the chat's `sent` snapshot directory.
fn clean_stem(path: &Path) -> String {
    let raw = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let clean: String = raw
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let clean = clean.trim().trim_start_matches('.');
    if clean.is_empty() {
        "image".into()
    } else {
        clean.into()
    }
}

/// Validates an image file and snapshots a durable copy inside `chats/<id>/sent/<hash>/<name>`
/// so later edits or deletions of temporary files do not break desktop or phone previews.
fn snapshot_picture(cx: &Cx<'_>, path: &Path, meta_len: u64) -> Result<Option<String>, Error> {
    if !is_picture_candidate(path) {
        return Ok(None);
    }
    if meta_len == 0 {
        return Err(format!("Cannot send empty image {}", path.display()).into());
    }
    if meta_len > MAX_ATTACHMENT_BYTES {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("Cannot send empty image {}", path.display()).into());
    }
    let format = image::guess_format(&bytes)
        .map_err(|e| format!("{} is not a valid image file: {e}", path.display()))?;
    let mut converted = Vec::new();
    let (out_bytes, ext): (Cow<'_, [u8]>, &str) = match format {
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP => {
            (Cow::Borrowed(&bytes), format.extensions_str()[0])
        }
        _ => {
            let mut reader = image::ImageReader::new(Cursor::new(&bytes))
                .with_guessed_format()
                .map_err(|e| format!("Cannot read image {}: {e}", path.display()))?;
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(MAX_IMAGE_DECODE_ALLOC_BYTES);
            limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
            limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
            reader.limits(limits);
            let decoded = reader
                .decode()
                .map_err(|e| format!("Cannot decode image {}: {e}", path.display()))?;
            decoded
                .write_to(&mut Cursor::new(&mut converted), ImageFormat::Png)
                .map_err(|e| format!("Cannot convert image {} to PNG: {e}", path.display()))?;
            (
                Cow::Borrowed(&converted),
                ImageFormat::Png.extensions_str()[0],
            )
        }
    };

    let hash = format!("{:x}", Sha256::digest(out_bytes.as_ref()));
    let dir = cx.out_dir("sent")?.join(&hash[..HASH_DIGITS]);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not prepare image snapshot folder: {e}"))?;
    let dest = dir.join(format!("{}.{ext}", clean_stem(path)));
    if !dest.is_file() {
        let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp-{}-{seq}", std::process::id()));
        if let Err(e) = std::fs::write(&tmp, out_bytes.as_ref()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("Could not write image snapshot: {e}").into());
        }
        if let Err(e) = std::fs::rename(&tmp, &dest) {
            let _ = std::fs::remove_file(&tmp);
            if !dest.is_file() {
                return Err(format!("Could not finalize image snapshot: {e}").into());
            }
        }
    }
    Ok(Some(dest.to_string_lossy().into_owned()))
}

/// A size in bytes as people read it.
pub(super) fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

/// The card for the file at `path`, with ways to open and keep it.
pub(super) fn file_card(cx: &Cx<'_>, path: &Path, caption: &str) -> Result<ToolCard, Error> {
    if is_unc_path(path) {
        return Err("Network/UNC paths are not allowed".into());
    }
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!(
            "{} is a folder; send a file, such as an archive of it",
            path.display()
        )
        .into());
    }
    if !meta.is_file() {
        return Err(format!("{} is not a regular file", path.display()).into());
    }
    let picture = snapshot_picture(cx, path, meta.len())?;
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let shown = path.to_string_lossy().into_owned();
    let mut card = ToolCard::new(CardKind::File, name)
        .body(caption)
        .row(row(size_text(meta.len()), shown.clone()))
        .action(open("Open", path))
        .action(CardAction::SaveAs {
            label: "Save as".into(),
            path: shown.clone(),
        })
        .action(CardAction::Reveal {
            label: "Show in folder".into(),
            path: shown.clone(),
        })
        .data(json!({"path": shown}));
    if let Some(picture) = picture {
        card = card.image(picture);
    }
    Ok(card)
}

fn send_file(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let path = cx.resolve(required(args, "path")?);
    Ok(file_card(cx, &path, text(args, "caption"))?.to_json())
}

fn notify(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let title = required(args, "title")?.to_string();
    let body = text(args, "body").to_string();
    cx.core.command(WindowCommand::Notify {
        chat_id: cx.chat.id.clone(),
        notice: DesktopNotice {
            tag: format!("{}:agent:{}", cx.chat.id, crate::core::system::now_ms()),
            title: title.clone(),
            body: body.clone(),
        },
    });
    Ok(ToolCard::new(CardKind::Notification, title)
        .body(body)
        .to_json())
}

fn message(args: &Value) -> Result<String, Error> {
    let message = required(args, "message")?;
    let level = match text(args, "level") {
        "success" | "warning" => text(args, "level"),
        _ => "info",
    };
    Ok(ToolCard::new(CardKind::Message, message)
        .data(json!({"level": level}))
        .to_json())
}
