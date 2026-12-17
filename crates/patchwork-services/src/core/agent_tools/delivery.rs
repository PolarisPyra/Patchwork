//! Handing the person a file, a notification or a message while the agent works.

// Rust guideline compliant 2026-10-09

use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use serde_json::{Value, json};

use super::{Cx, open, required, row, spec, text};
use crate::core::Error;
use crate::core::events::WindowCommand;
use crate::core::notifications::DesktopNotice;

pub(super) const SEND_FILE: &str = "send_user_file";
pub(super) const NOTIFY: &str = "push_notification";
pub(super) const MESSAGE: &str = "send_message_to_user";

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            SEND_FILE,
            "Hand the person a file you made or found, shown as a card they can open in the canvas or save elsewhere. Use it for deliverables such as reports, images, archives and exports.",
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

/// Whether `path` names a picture the card can show.
pub(super) fn is_picture(path: &std::path::Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp"
        )
    })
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
pub(super) fn file_card(path: &std::path::Path, caption: &str) -> Result<ToolCard, Error> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if meta.is_dir() {
        return Err(format!(
            "{} is a folder; send a file, such as an archive of it",
            path.display()
        )
        .into());
    }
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
    if is_picture(path) {
        card = card.image(shown);
    }
    Ok(card)
}

fn send_file(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let path = cx.resolve(required(args, "path")?);
    Ok(file_card(&path, text(args, "caption"))?.to_json())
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
