use gpui::{App, Global};
use patchwork_domain::projects::ProjectSort;
use patchwork_domain::themes::{Applied, Paint, Palette, TextSize};
use patchwork_domain::update_channel::UpdateChannel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ColorMode {
    System,
    Light,
    #[default]
    Dark,
}

impl ColorMode {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MobilePrefs {
    pub(crate) color_mode: ColorMode,
    pub(crate) oled: bool,
    pub(crate) text_size: TextSize,
    pub(crate) haptics: bool,
    /// Whether a live conversation hears the person only while they hold the microphone.
    pub(crate) hold_to_record: bool,
    /// The channel the person picked; until they pick one, the app follows the one it was built for.
    pub(crate) update_channel: Option<UpdateChannel>,
    /// How the projects list and drawer sort active projects.
    pub(crate) project_sort: ProjectSort,
}

impl Default for MobilePrefs {
    fn default() -> Self {
        Self {
            color_mode: ColorMode::Dark,
            oled: true,
            text_size: TextSize::Medium,
            haptics: true,
            hold_to_record: false,
            update_channel: None,
            project_sort: ProjectSort::Manual,
        }
    }
}

impl Global for MobilePrefs {}

impl MobilePrefs {
    #[must_use]
    pub(crate) fn get(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    pub(crate) fn set(prefs: Self, cx: &mut App) {
        cx.set_global(prefs);
    }

    #[must_use]
    pub(crate) fn applied(self) -> Applied {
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

    #[must_use]
    pub(crate) fn to_text(self) -> String {
        let size = match self.text_size {
            TextSize::Small => "small",
            TextSize::Medium => "medium",
            TextSize::Large => "large",
        };
        let mut text = format!(
            "color_mode={}\noled={}\ntext_size={size}\nhaptics={}\nhold_to_record={}\nproject_sort={}\n",
            self.color_mode.as_str(),
            self.oled,
            self.haptics,
            self.hold_to_record,
            self.project_sort.as_str(),
        );
        if let Some(channel) = self.update_channel {
            text.push_str("update_channel=");
            text.push_str(channel.as_str());
            text.push('\n');
        }
        text
    }

    #[must_use]
    pub(crate) fn from_text(text: &str) -> Self {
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
                "update_channel" => prefs.update_channel = UpdateChannel::from_name(value),
                "hold_to_record" => {
                    if let Ok(hold) = value.parse::<bool>() {
                        prefs.hold_to_record = hold;
                    }
                }
                "project_sort" => {
                    if let Some(sort) = ProjectSort::parse(value) {
                        prefs.project_sort = sort;
                    }
                }
                _ => {}
            }
        }
        prefs
    }
}
