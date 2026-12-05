//! Mobile appearance and interaction preferences: color mode, true-black OLED dark palette,
//! text size, and haptic feedback.
//!
//! Persisted as simple `key=value` lines via [`MobilePrefs::to_text`] and [`MobilePrefs::from_text`]
//! so unknown or future keys are ignored safely and missing keys fall back to defaults.

// Rust guideline compliant 2026-10-09

use gpui::{App, Global, Window};
use patchwork_model::themes::{Applied, Paint, Palette, TextSize};

/// Whether the app follows the phone's light/dark setting or stays in one scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMode {
    /// Follow Android's system dark/light theme.
    System,
    /// Always use the light palette.
    Light,
    /// Always use the dark palette (or OLED when [`MobilePrefs::oled`] is set).
    #[default]
    Dark,
}

impl ColorMode {
    /// Human-readable label shown in Settings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

/// Mobile-side preferences kept on disk and applied live to the GPUI theme and haptics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MobilePrefs {
    /// Light, Dark, or follow the phone's system setting.
    pub color_mode: ColorMode,
    /// Use true-black (`#000000`) surfaces in dark mode for OLED screens.
    pub oled: bool,
    /// Text scaling across the app.
    pub text_size: TextSize,
    /// Whether interactive controls vibrate via Android haptics.
    pub haptics: bool,
}

impl Default for MobilePrefs {
    fn default() -> Self {
        Self {
            color_mode: ColorMode::Dark,
            oled: true,
            text_size: TextSize::Medium,
            haptics: true,
        }
    }
}

impl Global for MobilePrefs {}

impl MobilePrefs {
    /// The current mobile preferences, or the defaults when none were set yet.
    #[must_use]
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// Updates the stored global without touching the window theme (used at startup before opening
    /// a window).
    pub fn set(prefs: Self, cx: &mut App) {
        cx.set_global(prefs);
    }

    /// Saves `prefs`, applies its theme and text scale to `window`, and refreshes open windows.
    pub fn apply(prefs: Self, window: &Window, cx: &mut App) {
        cx.set_global(prefs);
        patchwork_design_theme::apply(prefs.applied(), window.appearance(), cx);
        cx.refresh_windows();
    }

    /// Translates these preferences into the [`Applied`] theme configuration for
    /// [`patchwork_design_theme::apply`].
    #[must_use]
    pub fn applied(self) -> Applied {
        let dark = if self.oled {
            Palette::Oled
        } else {
            Palette::Dark
        };
        let paint = match self.color_mode {
            ColorMode::System => Paint::System {
                light: Palette::Light,
                dark,
            },
            ColorMode::Light => Paint::Fixed(Palette::Light),
            ColorMode::Dark => Paint::Fixed(dark),
        };
        Applied {
            paint,
            text_size: self.text_size,
            ..Applied::default()
        }
    }

    /// Encodes these preferences as line-delimited `key=value` pairs for disk persistence.
    #[must_use]
    pub fn to_text(self) -> String {
        let size = match self.text_size {
            TextSize::Small => "small",
            TextSize::Medium => "medium",
            TextSize::Large => "large",
        };
        format!(
            "color_mode={}\noled={}\ntext_size={size}\nhaptics={}\n",
            self.color_mode.as_str(),
            self.oled,
            self.haptics,
        )
    }

    /// Decodes preferences written by [`Self::to_text`]; missing or malformed entries keep their
    /// defaults.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut prefs = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "color_mode" => {
                    if let Some(mode) = ColorMode::parse(value) {
                        prefs.color_mode = mode;
                    }
                }
                "oled" => {
                    if let Ok(oled) = value.parse::<bool>() {
                        prefs.oled = oled;
                    }
                }
                "text_size" => match value {
                    "small" => prefs.text_size = TextSize::Small,
                    "medium" => prefs.text_size = TextSize::Medium,
                    "large" => prefs.text_size = TextSize::Large,
                    _ => {}
                },
                "haptics" => {
                    if let Ok(haptics) = value.parse::<bool>() {
                        prefs.haptics = haptics;
                    }
                }
                _ => {}
            }
        }
        prefs
    }
}

#[cfg(test)]
mod tests {
    use patchwork_model::themes::{Paint, Palette, TextSize};

    use super::{ColorMode, MobilePrefs};

    #[test]
    fn preferences_round_trip_through_text_and_ignore_unknown_keys() {
        let custom = MobilePrefs {
            color_mode: ColorMode::System,
            oled: false,
            text_size: TextSize::Large,
            haptics: false,
        };
        let encoded = format!("{}future_key=42\nmalformed_line\n", custom.to_text());
        assert_eq!(MobilePrefs::from_text(&encoded), custom);
        assert_eq!(MobilePrefs::from_text(""), MobilePrefs::default());
    }

    #[test]
    fn applied_maps_color_mode_oled_and_text_size() {
        let default = MobilePrefs::default().applied();
        assert_eq!(default.paint, Paint::Fixed(Palette::Oled));
        assert_eq!(default.text_size, TextSize::Medium);

        let dark_non_oled = MobilePrefs {
            color_mode: ColorMode::Dark,
            oled: false,
            text_size: TextSize::Small,
            haptics: true,
        }
        .applied();
        assert_eq!(dark_non_oled.paint, Paint::Fixed(Palette::Dark));
        assert_eq!(dark_non_oled.text_size, TextSize::Small);

        let system_oled = MobilePrefs {
            color_mode: ColorMode::System,
            oled: true,
            text_size: TextSize::Large,
            haptics: true,
        }
        .applied();
        assert_eq!(
            system_oled.paint,
            Paint::System {
                light: Palette::Light,
                dark: Palette::Oled,
            }
        );
        assert_eq!(system_oled.text_size, TextSize::Large);

        let light = MobilePrefs {
            color_mode: ColorMode::Light,
            oled: true,
            text_size: TextSize::Medium,
            haptics: true,
        }
        .applied();
        assert_eq!(light.paint, Paint::Fixed(Palette::Light));
    }
}
