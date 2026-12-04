//! The frame-rate HUD's setting: whether it shows over the screens, and where it was dragged to.
//!
//! The app keeps it between launches as two lines of text, [`Hud::to_text`] and
//! [`Hud::from_text`].

// Rust guideline compliant 2026-10-09

use gpui::{App, Global, Pixels, Point, point, px};

/// Whether the frame-rate HUD shows, and where its top left corner sits once dragged.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hud {
    /// Whether the HUD shows over the screens. Off until turned on in Settings.
    pub shown: bool,
    /// Its top left corner in the window, once dragged; `None` keeps it in the bottom left.
    pub at: Option<Point<Pixels>>,
}

impl Global for Hud {}

impl Hud {
    /// The HUD's setting, or the default when the app set none.
    #[must_use]
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Changes the HUD's setting; observers of the global, such as the app saving it, hear it.
    pub fn set(hud: Self, cx: &mut App) {
        cx.set_global(hud);
    }

    /// The setting as kept on disk: `shown` or `hidden`, then the corner as `x y` when set.
    #[must_use]
    pub fn to_text(self) -> String {
        let shown = if self.shown { "shown" } else { "hidden" };
        match self.at {
            Some(at) => format!("{shown}\n{} {}\n", f32::from(at.x), f32::from(at.y)),
            None => format!("{shown}\n"),
        }
    }

    /// Reads a setting written by [`Self::to_text`]; anything it cannot read is the default.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut lines = text.lines();
        let shown = lines.next().map(str::trim) == Some("shown");
        let at = lines.next().and_then(|line| {
            let mut parts = line.split_whitespace().map(str::parse::<f32>);
            match (parts.next(), parts.next()) {
                (Some(Ok(x)), Some(Ok(y))) if x.is_finite() && y.is_finite() => {
                    Some(point(px(x), px(y)))
                }
                _ => None,
            }
        });
        Self { shown, at }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px};

    use super::Hud;

    #[test]
    fn a_setting_reads_back_as_written() {
        let moved = Hud {
            shown: true,
            at: Some(point(px(12.5), px(300.))),
        };
        assert_eq!(Hud::from_text(&moved.to_text()), moved);
        assert_eq!(Hud::from_text(&Hud::default().to_text()), Hud::default());
    }

    #[test]
    fn an_unreadable_setting_is_the_default_hidden() {
        assert_eq!(Hud::from_text(""), Hud::default());
        assert_eq!(
            Hud::from_text("shown\nleft top\n"),
            Hud {
                shown: true,
                at: None
            }
        );
    }
}
