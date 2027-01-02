//! What goes to chat apps as a file: a reply too long to read as messages, the diff of what a
//! reply changed, and a picture.

use image::imageops::FilterType;

pub(crate) use crate::core::gateway::FILE_LIMIT;

use super::net::{chunks, mime};
use crate::core::provider::clip;
use super::platform::Platform;
use crate::core::{Core, Error};
use crate::core::orchestration::changes::turn_files::turn_file_diff;
use crate::core::chats::Role;
use crate::gateway::hub::HUB;

/// The most messages a reply is split into before it is sent as a file instead.
pub(super) const MESSAGES: usize = 2;

/// The most characters of a reply's opening shown beside its file.
const CAPTION_LIMIT: usize = 300;

/// The most characters of a diff shown as a message where the chat app takes no files.
const DIFF_TEXT_LIMIT: usize = 6000;

/// The quality a picture over `FILE_LIMIT` is saved again at, as a JPEG: high enough that the
/// text in it stays readable.
const JPEG_QUALITY: u8 = 85;

/// The longest side a picture is scaled down to when it is over `FILE_LIMIT` even as a JPEG.
/// Telegram shows photos at most this wide.
const SMALLER_SIDE: u32 = 2560;

/// A picture as it is when it fits in `FILE_LIMIT`, else saved again as a JPEG, and scaled down
/// to `SMALLER_SIDE` when that is not enough; with the extension of what it now is.
///
/// # Errors
///
/// Returns an error when `bytes` are not a PNG, JPEG, GIF or WebP picture, or are over the limit
/// and cannot be made small enough.
fn fit_picture(bytes: Vec<u8>) -> Result<(Vec<u8>, &'static str), Error> {
    let extension = match mime(&bytes) {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => return Err("That is not a PNG, JPEG, GIF or WebP picture".into()),
    };
    if bytes.len() <= FILE_LIMIT {
        return Ok((bytes, extension));
    }
    if extension == "gif" {
        // Saving it again would keep only its first frame.
        return Err("The GIF is larger than chat apps take".into());
    }
    let picture =
        image::load_from_memory(&bytes).map_err(|e| format!("Could not read the picture: {e}"))?;
    drop(bytes);
    let jpeg = to_jpeg(&picture)?;
    if jpeg.len() <= FILE_LIMIT {
        return Ok((jpeg, "jpg"));
    }
    let smaller = to_jpeg(&picture.resize(SMALLER_SIDE, SMALLER_SIDE, FilterType::Triangle))?;
    if smaller.len() <= FILE_LIMIT {
        return Ok((smaller, "jpg"));
    }
    Err("The picture is too large to send, even made smaller".into())
}

/// `picture` saved as a JPEG at `JPEG_QUALITY`.
fn to_jpeg(picture: &image::DynamicImage) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&picture.to_rgb8())
        .map_err(|e| format!("Could not make the picture smaller: {e}"))?;
    Ok(out)
}

impl Core {
    pub(super) fn say_long(platform: Platform, conversation: &str, text: &str) {
        if chunks(text, platform.limit()).len() <= MESSAGES {
            Self::say(platform, conversation, text);
            return;
        }
        let opening = text.trim().split("\n\n").next().unwrap_or_default();
        let caption = clip(opening, CAPTION_LIMIT);
        if !Self::say_file(platform, conversation, "reply.md", text, &caption) {
            Self::say(platform, conversation, text);
        }
    }

    pub(crate) fn send_diff(
        &self,
        platform: Platform,
        conversation: &str,
        chat_id: Option<&str>,
    ) -> Option<String> {
        if !self.has_gateway() {
            return Some("Chat apps are not running.".to_string());
        }
        let Some(chat) = chat_id.and_then(|id| self.store().chat(id)) else {
            return Some("No chat yet. Your next message starts one.".to_string());
        };
        let Some(root) = chat
            .project_id
            .as_deref()
            .and_then(|id| self.project_root(id).ok())
        else {
            return Some("This chat is in no project, so it changes no files.".to_string());
        };
        let Some((turn, files)) = chat
            .messages
            .iter()
            .rev()
            .filter(|m| m.role == Role::Assistant && !m.files.is_empty())
            .find_map(|m| Some((m.turn.as_ref()?, &m.files)))
        else {
            return Some("No reply in this chat changed files.".to_string());
        };
        let mut diff = String::new();
        for path in files {
            match turn_file_diff(&root, turn, path) {
                Ok(file) => diff.push_str(&file),
                Err(error) => {
                    log::warn!(error:% = error; "could not diff a file for a chat app: {{error}}");
                }
            }
        }
        if diff.trim().is_empty() {
            return Some("Patchwork could not read the changes.".to_string());
        }
        let count = if files.len() == 1 {
            "1 file".to_string()
        } else {
            format!("{} files", files.len())
        };
        let caption = format!("{}: {count} changed", chat.title);
        if !Self::say_file(platform, conversation, "changes.patch", &diff, &caption) {
            Self::say(
                platform,
                conversation,
                &format!("{caption}\n\n{}", clip(&diff, DIFF_TEXT_LIMIT)),
            );
        }
        None
    }

    pub(crate) fn send_file_to_chats(
        &self,
        chat_id: &str,
        name: &str,
        bytes: &[u8],
        caption: &str,
    ) -> Result<usize, Error> {
        if !self.has_gateway() {
            return Err("Chat apps are not running".into());
        }
        if bytes.len() > FILE_LIMIT {
            return Err(format!(
                "The file is larger than the {} MB chat apps take",
                FILE_LIMIT / (1024 * 1024)
            )
            .into());
        }
        let mut took = 0;
        let mut refused: Option<Error> = None;
        for bound in self.bound_conversations(chat_id) {
            let sent = HUB
                .connector(bound.platform)
                .ok_or_else(|| Error::from("That chat app is not connected"))
                .and_then(|c| c.send_file(&bound.conversation, name, bytes, caption));
            match sent {
                Ok(()) => took += 1,
                Err(error) => refused = Some(error),
            }
        }
        match (took, refused) {
            (0, Some(error)) => Err(error),
            (0, None) => Err("No chat app conversation talks to this chat".into()),
            (took, _) => Ok(took),
        }
    }

    pub(crate) fn send_picture_to_chats(
        &self,
        chat_id: &str,
        stem: &str,
        bytes: Vec<u8>,
        caption: &str,
    ) -> Result<(String, usize), Error> {
        if !self.has_gateway() {
            return Err("Chat apps are not running".into());
        }
        let (bytes, extension) = fit_picture(bytes)?;
        let name = format!("{stem}.{extension}");
        let took = self.send_file_to_chats(chat_id, &name, &bytes, caption)?;
        Ok((name, took))
    }

    pub(super) fn say_file(
        platform: Platform,
        conversation: &str,
        name: &str,
        text: &str,
        caption: &str,
    ) -> bool {
        let Some(connector) = HUB.connector(platform) else {
            return false;
        };
        match connector.send_file(conversation, name, text.as_bytes(), caption) {
            Ok(()) => true,
            Err(error) => {
                log::debug!(platform = platform.id(), error:% = error; "could not send a file to {{platform}}: {{error}}");
                false
            }
        }
    }

    /// Reads an image file from `path`, resizes/re-encodes it if needed to fit chat-app limits,
    /// and sends it to `conversation` on `platform`. Best-effort; logs failures without failing.
    pub(super) fn say_picture_file(
        platform: Platform,
        conversation: &str,
        path: &str,
        caption: &str,
    ) {
        let fs_path = std::path::Path::new(path);
        if path.is_empty() || crate::core::agent_tools::is_unc_path(fs_path) {
            return;
        }
        let Ok(meta) = std::fs::metadata(fs_path) else {
            return;
        };
        if !meta.is_file()
            || meta.len() == 0
            || meta.len() > crate::core::chats::attachments::MAX_ATTACHMENT_BYTES
        {
            return;
        }
        let Ok(bytes) = std::fs::read(fs_path) else {
            return;
        };
        let (bytes, extension) = match fit_picture(bytes) {
            Ok(fitted) => fitted,
            Err(error) => {
                log::debug!(platform = platform.id(), error:% = error; "could not prepare picture for {{platform}}: {{error}}");
                return;
            }
        };
        let Some(stem) = fs_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let name = format!("{stem}.{extension}");
        let Some(connector) = HUB.connector(platform) else {
            return;
        };
        if let Err(error) = connector.send_file(conversation, &name, &bytes, caption) {
            log::debug!(platform = platform.id(), error:% = error; "could not send picture to {{platform}}: {{error}}");
        }
    }
}
