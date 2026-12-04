use std::error::Error;
use std::fmt;

use loom_core::Op;

use crate::capabilities::{Capabilities, Capability, Platform};

/// Space the platform keeps for itself at each edge, such as a notch or a gesture bar.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Insets {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        [self.top, self.right, self.bottom, self.left]
            .iter()
            .all(|edge| edge.is_finite() && *edge >= 0.)
    }
}

/// A haptic the platform plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Haptic {
    Selection,
    Light,
    Medium,
    Heavy,
    Success,
    Warning,
    Error,
}

/// The size of a laid-out run of text.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextSize {
    pub width: f32,
    pub height: f32,
}

/// Why a host could not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    Unsupported(Capability),
    InvalidUrl(String),
    /// The operations did not fit the host's tree, such as a move of a node it never saw.
    InvalidOp(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(capability) => write!(f, "this host has no {capability}"),
            Self::InvalidUrl(url) => write!(f, "not a URL this host opens: {url}"),
            Self::InvalidOp(why) => write!(f, "invalid operation: {why}"),
        }
    }
}

impl Error for HostError {}

/// A platform's side of rendering: it keeps its copy of the tree and offers native services.
pub trait Host {
    fn platform(&self) -> Platform;

    fn capabilities(&self) -> Capabilities;

    /// Applies one render's operations, in order.
    ///
    /// # Errors
    ///
    /// [`HostError::InvalidOp`] when an operation names a node the host does not hold.
    fn apply(&mut self, ops: &[Op]) -> Result<(), HostError>;

    /// The size of `text` at `font_size`, wrapped at `max_width` when given.
    fn measure_text(&self, text: &str, font_size: f32, max_width: Option<f32>) -> TextSize;

    /// The text on the clipboard, if any.
    ///
    /// # Errors
    ///
    /// [`HostError::Unsupported`] when the host has no clipboard.
    fn clipboard_text(&self) -> Result<Option<String>, HostError>;

    /// Puts `text` on the clipboard.
    ///
    /// # Errors
    ///
    /// [`HostError::Unsupported`] when the host has no clipboard.
    fn set_clipboard_text(&mut self, text: &str) -> Result<(), HostError>;

    /// Opens `url` outside the app.
    ///
    /// # Errors
    ///
    /// [`HostError::InvalidUrl`] for a URL that [`check_url`] turns down, and
    /// [`HostError::Unsupported`] when the host cannot open URLs.
    fn open_url(&mut self, url: &str) -> Result<(), HostError>;

    /// Plays `haptic`.
    ///
    /// # Errors
    ///
    /// [`HostError::Unsupported`] when the host has no haptics.
    fn haptic(&mut self, haptic: Haptic) -> Result<(), HostError>;

    fn safe_area(&self) -> Insets;

    /// Fails with [`HostError::Unsupported`] unless the host has `capability`.
    ///
    /// # Errors
    ///
    /// [`HostError::Unsupported`] when the host lacks `capability`.
    fn require(&self, capability: Capability) -> Result<(), HostError> {
        if self.capabilities().contains(capability) {
            Ok(())
        } else {
            Err(HostError::Unsupported(capability))
        }
    }
}

/// Checks that `url` is one a host may open: http, https, mailto or tel, with something after
/// the scheme and no whitespace.
///
/// # Errors
///
/// [`HostError::InvalidUrl`] for anything else.
pub fn check_url(url: &str) -> Result<(), HostError> {
    let valid = url.split_once(':').is_some_and(|(scheme, rest)| {
        let rest_ok = !rest.is_empty() && !rest.chars().any(char::is_whitespace);
        match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" => {
                rest.strip_prefix("//").is_some_and(|host| !host.is_empty()) && rest_ok
            }
            "mailto" | "tel" => rest_ok,
            _ => false,
        }
    });
    if valid {
        Ok(())
    } else {
        Err(HostError::InvalidUrl(url.to_owned()))
    }
}

/// A font-independent estimate of how big `text` is: each character a little over half the font
/// size wide, lines broken at spaces to fit `max_width`, and 1.25 times the font size apart.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "character counts on a line are far below f32's exact range"
)]
pub fn estimate_text(text: &str, font_size: f32, max_width: Option<f32>) -> TextSize {
    let advance = font_size * 0.55;
    let line_height = font_size * 1.25;
    let limit = max_width.filter(|w| w.is_finite() && *w > 0.);
    let mut lines = 0_usize;
    let mut widest = 0.0_f32;
    for paragraph in text.split('\n') {
        let mut line = 0_usize;
        for word in paragraph.split(' ') {
            let word_len = word.chars().count();
            let joined = if line == 0 {
                word_len
            } else {
                line + 1 + word_len
            };
            if line > 0 && limit.is_some_and(|limit| joined as f32 * advance > limit) {
                widest = widest.max(line as f32 * advance);
                lines += 1;
                line = word_len;
            } else {
                line = joined;
            }
        }
        widest = widest.max(line as f32 * advance);
        lines += 1;
    }
    let width = limit.map_or(widest, |limit| widest.min(limit));
    TextSize {
        width,
        height: lines as f32 * line_height,
    }
}

#[cfg(test)]
mod tests {
    use super::{HostError, Insets, check_url, estimate_text};

    #[test]
    fn only_web_mail_and_phone_urls_open() {
        assert_eq!(check_url("https://example.com/a"), Ok(()));
        assert_eq!(check_url("mailto:someone@example.com"), Ok(()));
        assert_eq!(check_url("tel:+15550100"), Ok(()));
        for url in [
            "javascript:alert(1)",
            "https://",
            "file:///etc",
            "http://a b",
            "nope",
        ] {
            assert_eq!(check_url(url), Err(HostError::InvalidUrl(url.to_owned())));
        }
    }

    #[test]
    fn text_wraps_at_spaces_to_fit() {
        let one = estimate_text("hello world", 10., None);
        assert!((one.height - 12.5).abs() < f32::EPSILON);
        assert!((one.width - 60.5).abs() < 0.01);
        let wrapped = estimate_text("hello world", 10., Some(40.));
        assert!((wrapped.height - 25.).abs() < f32::EPSILON);
        assert!(wrapped.width <= 40.);
        let lines = estimate_text("a\nb\nc", 10., None);
        assert!((lines.height - 37.5).abs() < f32::EPSILON);
    }

    #[test]
    fn insets_must_be_finite_and_non_negative() {
        assert!(Insets::default().is_valid());
        let bad = Insets {
            top: -1.,
            ..Insets::default()
        };
        assert!(!bad.is_valid());
    }
}
