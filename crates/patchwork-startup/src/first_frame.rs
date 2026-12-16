//! Saved colors and geometry for the GPUI loading view.

// Rust guideline compliant 2026-10-09

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
/// Names the saved format, so a later one is never misread.
const LOOK_VERSION: &str = "look1";

/// The kit's two window shadows: opacity, blur, spread and downward offset, in pixels.
/// They match `frame_shadow` in gpui-component, which draws the same frame on the GPU.
pub const SHADOWS: [Shadow; 2] = [
    Shadow {
        alpha: 0.18,
        blur: 10.,
        spread: -1.,
        offset: 2.,
    },
    Shadow {
        alpha: 0.18,
        blur: 3.,
        spread: 0.,
        offset: 1.,
    },
];

/// One of the window's drop shadows.
#[derive(Debug, Clone, Copy)]
pub struct Shadow {
    pub alpha: f32,
    /// The standard deviation of the blur, as GPUI's shader reads it.
    pub blur: f32,
    pub spread: f32,
    pub offset: f32,
}

/// A color with straight alpha: red, green, blue, alpha.
pub type Color = [u8; 4];

/// The colors the window had last time, known before any setting or database is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Whether the desktop, not the app's theme, was dark.
    pub system_dark: bool,
    pub app: Color,
    pub panel: Color,
    pub editor: Color,
    pub border: Color,
}

impl Look {
    /// Reads the saved look. A missing, partial or unknown file gives `None`.
    #[must_use]
    pub fn load(path: &Path) -> Option<Self> {
        Self::parse(&std::fs::read_to_string(path).ok()?)
    }

    /// Saves the look for the next start.
    ///
    /// # Errors
    ///
    /// When the folder cannot be created or the file cannot be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, self.text())
    }

    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_ascii_whitespace();
        if words.next()? != LOOK_VERSION {
            return None;
        }
        let system_dark = match words.next()? {
            "dark" => true,
            "light" => false,
            _ => return None,
        };
        let mut color = || {
            let word = words.next().filter(|word| word.len() == 8)?;
            u32::from_str_radix(word, 16).ok().map(u32::to_be_bytes)
        };
        let look = Self {
            system_dark,
            app: color()?,
            panel: color()?,
            editor: color()?,
            border: color()?,
        };
        words.next().is_none().then_some(look)
    }

    fn text(&self) -> String {
        let scheme = if self.system_dark { "dark" } else { "light" };
        let [app, panel, editor, border] =
            [self.app, self.panel, self.editor, self.border].map(u32::from_be_bytes);
        format!("{LOOK_VERSION} {scheme} {app:08x} {panel:08x} {editor:08x} {border:08x}\n")
    }
}

/// What the first frame shows, in logical pixels.
#[derive(Debug, Clone, Copy)]
pub struct FirstFrame {
    pub look: Look,
    /// The transparent band around the window that holds its shadow.
    pub inset: u32,
    pub radius: u32,
    pub toolbar: u32,
    pub status_bar: u32,
    pub activity_bar: u32,
    pub sidebar: u32,
}

static SYSTEM_DARK: AtomicBool = AtomicBool::new(false);

/// Keeps whether the desktop was dark last time, until the desktop says what it is now.
pub fn assume_system_dark(dark: bool) {
    SYSTEM_DARK.store(dark, Ordering::Relaxed);
}

/// Whether the desktop was dark last time.
#[must_use]
pub fn system_was_dark() -> bool {
    SYSTEM_DARK.load(Ordering::Relaxed)
}
#[cfg(test)]
mod tests {
    use super::Look;

    const LOOK: Look = Look {
        system_dark: true,
        app: [10, 20, 30, 255],
        panel: [40, 50, 60, 255],
        editor: [70, 80, 90, 255],
        border: [255, 255, 255, 51],
    };

    #[test]
    fn a_look_survives_being_saved() {
        let folder = std::env::temp_dir().join(format!("patchwork-look-{}", std::process::id()));
        let path = folder.join("nested/look");
        LOOK.save(&path).unwrap();
        assert_eq!(Look::load(&path), Some(LOOK));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_look_is_ignored() {
        let text = LOOK.text();
        for bad in [
            "",
            "look0 dark",
            &text[..text.len() - 4],
            &text.replace("dark", "dusk"),
            &format!("{text} more"),
            &text.replace("0a141eff", "zz141eff"),
        ] {
            assert_eq!(Look::parse(bad), None, "{bad:?}");
        }
    }
}
