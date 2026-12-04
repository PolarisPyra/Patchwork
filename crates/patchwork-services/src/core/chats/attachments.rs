//! Where a chat without a project works, what a message attaches, and text saved where the user
//! picked.

// Rust guideline compliant 2026-10-09

use crate::core::chats::{AttachmentExt};
use crate::core::Error;
use std::path::PathBuf;

use image::ImageFormat;
use sha2::{Digest, Sha256};

use super::Attachment;
use crate::core::Core;

impl Core {
    /// Scratch working directory for a chat that has no project.
    pub fn chat_dir(&self, chat_id: &str) -> PathBuf {
        self.chats_dir.join(chat_id)
    }

    /// Writes `text` to `path`, a file the user picked in a save dialog.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written.
    pub fn save_text_file(&self, path: &str, text: &str) -> Result<(), Error> {
        std::fs::write(path, text).map_err(|e| (e.to_string()).into())
    }

    /// The files and folders at `paths` as attachments, without the ones that are not there.
    /// Reads the disk.
    #[must_use]
    pub fn attach_paths(&self, paths: &[String]) -> Vec<Attachment> {
        paths
            .iter()
            .filter_map(|path| Attachment::from_path(path).ok())
            .collect()
    }

    /// Saves a picture that was pasted, as its pixels, and attaches the file. A picture in a
    /// format agents do not take is saved as a PNG.
    ///
    /// # Errors
    ///
    /// Returns an error when the bytes are not a picture, or the file cannot be written.
    pub fn attach_image(&self, bytes: &[u8]) -> Result<Attachment, Error> {
        let not_picture = |_discarded| "The clipboard does not hold a picture Patchwork can read";
        let format = image::guess_format(bytes).map_err(not_picture)?;
        let mut converted = Vec::new();
        let (bytes, extension) = match format {
            ImageFormat::Png => (bytes, "png"),
            ImageFormat::Jpeg => (bytes, "jpg"),
            ImageFormat::WebP => (bytes, "webp"),
            ImageFormat::Gif => (bytes, "gif"),
            _ => {
                image::load_from_memory(bytes)
                    .and_then(|picture| {
                        picture
                            .write_to(&mut std::io::Cursor::new(&mut converted), ImageFormat::Png)
                    })
                    .map_err(not_picture)?;
                (converted.as_slice(), "png")
            }
        };
        self.save_pasted(bytes, extension)
    }

    /// Saves pasted text too long for the message field as a file, and attaches it.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written.
    pub fn attach_text(&self, text: &str) -> Result<Attachment, Error> {
        self.save_pasted(text.as_bytes(), "txt")
    }

    /// Saves a file sent from another device as `name` and attaches it. Only the last part of
    /// `name` is kept, so it cannot reach outside the pasted folder; a picture in a format agents
    /// do not take is saved as a PNG, as a pasted one is.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written.
    pub fn attach_upload(&self, name: &str, bytes: &[u8]) -> Result<Attachment, Error> {
        let taken = matches!(
            image::guess_format(bytes),
            Ok(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif)
        );
        if !taken && image::guess_format(bytes).is_ok() && image::load_from_memory(bytes).is_ok() {
            return self.attach_image(bytes);
        }
        let name = upload_name(name);
        // Each upload gets a folder named by what it holds, so two files of one name both stay.
        let hash = format!("{:x}", Sha256::digest(bytes));
        let dir = self.pasted_dir.join(&hash[..HASH_DIGITS]);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        if !path.is_file() {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        Attachment::from_path(&path.to_string_lossy())
    }

    /// Writes pasted `bytes` to the pasted folder and attaches the file.
    fn save_pasted(&self, bytes: &[u8], extension: &str) -> Result<Attachment, Error> {
        // Named by what it holds, so pasting the same thing twice keeps one file.
        let hash = format!("{:x}", Sha256::digest(bytes));
        let hash = &hash[..HASH_DIGITS];
        std::fs::create_dir_all(&self.pasted_dir).map_err(|e| e.to_string())?;
        let path = self.pasted_dir.join(format!("pasted-{hash}.{extension}"));
        if !path.is_file() {
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        Attachment::from_path(&path.to_string_lossy())
    }
}

/// The file name an upload called `name` is saved as: its last part, without characters that
/// could not be in a file name, or `file` when nothing is left.
fn upload_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let clean = clean.trim().trim_start_matches('.');
    if clean.is_empty() {
        "file".into()
    } else {
        clean.into()
    }
}

/// The most characters a paste puts in the message field; a longer one is attached as a file.
const LONG_PASTE: usize = 5_000;

/// How many hex digits of a paste's SHA-256 name its file.
const HASH_DIGITS: usize = 16;

/// Whether pasted `text` is long enough to attach as a file instead of filling the field.
#[must_use]
pub fn is_long_paste(text: &str) -> bool {
    text.chars().count() > LONG_PASTE
}

#[cfg(test)]
mod tests {
    use super::upload_name;

    #[test]
    fn an_uploads_name_keeps_only_its_last_part() {
        assert_eq!(upload_name("photo.jpg"), "photo.jpg");
        assert_eq!(upload_name("../../etc/passwd"), "passwd");
        assert_eq!(upload_name("C:\\Users\\a\\notes.txt"), "notes.txt");
        assert_eq!(upload_name("..."), "file");
        assert_eq!(upload_name(""), "file");
        assert_eq!(upload_name(".hidden"), "hidden");
    }
}
