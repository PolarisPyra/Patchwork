use std::fmt::Write as _;
use std::collections::BTreeMap;
use std::sync::Arc;
use gpui::{App, Global};
use patchwork_domain::projects::ProjectSort;
use patchwork_domain::themes::{ACCENTS, Applied, Color, DENSITIES, Density, Paint, Palette, TextSize};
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

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct ChatDefaults {
    pub agent: Option<String>,
    pub models: BTreeMap<String, String>,
    pub efforts: BTreeMap<String, BTreeMap<String, String>>,
}

impl ChatDefaults {
    pub fn effort(&self, agent: &str, model: Option<&str>) -> Option<String> {
        self.efforts
            .get(agent)?
            .get(model.unwrap_or_default())
            .cloned()
    }

    pub fn set_effort(&mut self, agent: String, model: String, effort: Option<String>) {
        let levels = self.efforts.entry(agent).or_default();
        if let Some(level) = effort {
            levels.insert(model, level);
        } else {
            levels.remove(&model);
        }
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent on/off preferences"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MobilePrefs {
    pub(crate) chats: Arc<ChatDefaults>,
    pub(crate) color_mode: ColorMode,
    pub(crate) oled: bool,
    pub(crate) accent: Option<Color>,
    pub(crate) density: Density,
    pub(crate) text_size: TextSize,
    pub(crate) speak_replies: bool,
    pub(crate) notify_asks: bool,
    pub(crate) notify_finished: bool,
    pub(crate) notify_failed: bool,
    pub(crate) notify_updates: bool,
    pub(crate) show_commands: bool,
    pub(crate) voice_chimes: bool,
    pub(crate) send_enter: bool,
    pub(crate) confirm_answers: bool,
    pub(crate) expand_tools: bool,
    pub(crate) show_tokens: bool,
    pub(crate) usage_warning: u8,
    pub(crate) pause_ms: u16,
    pub(crate) check_on_launch: bool,
    pub(crate) speech_rate: u8,
    pub(crate) speech_volume: u8,
    pub(crate) keep_listening: bool,
    pub(crate) offline_recognition: bool,
    pub(crate) haptics: bool,
    pub(crate) show_thoughts: bool,
    pub(crate) project_sort: ProjectSort,
    pub(crate) reduce_motion: bool,
    /// Android's system transition-animation setting, kept in memory and never persisted.
    pub(crate) system_reduce_motion: bool,
    /// Whether a live conversation hears the person only while they hold the microphone.
    pub(crate) hold_to_record: bool,
    /// The channel the person picked; until they pick one, the app follows the one it was built for.
    pub(crate) update_channel: Option<UpdateChannel>,
}

impl Default for MobilePrefs {
    fn default() -> Self {
        Self {
            chats: Arc::default(),
            color_mode: ColorMode::Dark,
            oled: true,
            accent: None,
            density: Density::default(),
            text_size: TextSize::Medium,
            speak_replies: true,
            notify_asks: true,
            notify_finished: true,
            notify_failed: true,
            notify_updates: true,
            show_commands: true,
            voice_chimes: true,
            send_enter: false,
            confirm_answers: false,
            expand_tools: false,
            show_tokens: false,
            usage_warning: 70,
            pause_ms: 0,
            check_on_launch: true,
            speech_rate: 100,
            speech_volume: 100,
            keep_listening: true,
            offline_recognition: false,
            haptics: true,
            show_thoughts: false,
            project_sort: ProjectSort::default(),
            reduce_motion: false,
            system_reduce_motion: false,
            hold_to_record: false,
            update_channel: None,
        }
    }
}

impl Global for MobilePrefs {}

impl MobilePrefs {
    #[must_use]
    pub(crate) fn get(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    pub(crate) fn set(prefs: Self, cx: &mut App) {
        cx.set_global(prefs);
    }

    #[must_use]
    pub(crate) fn motion_reduced(&self) -> bool {
        self.reduce_motion || self.system_reduce_motion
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
            accent: self.accent,
            density: self.density,
            text_size: self.text_size,
            reduce_motion: self.motion_reduced(),
            ..Applied::default()
        }
    }

    #[must_use]
    pub(crate) fn to_text(&self) -> String {
        let size = match self.text_size {
            TextSize::Small => "small",
            TextSize::Medium => "medium",
            TextSize::Large => "large",
        };
        let mut text = format!(
            "color_mode={}\noled={}\ntext_size={size}\nhaptics={}\nhold_to_record={}\nshow_thoughts={}\nproject_sort={}\nreduce_motion={}\n",
            self.color_mode.as_str(),
            self.oled,
            self.haptics,
            self.hold_to_record,
            self.show_thoughts,
            self.project_sort.as_str(),
            self.reduce_motion,
        );
        let _ = writeln!(text, "keep_listening={}", self.keep_listening);
        let _ = writeln!(text, "offline_recognition={}", self.offline_recognition);
        let _ = writeln!(text, "send_enter={}", self.send_enter);
        let _ = writeln!(text, "confirm_answers={}", self.confirm_answers);
        let _ = writeln!(text, "expand_tools={}", self.expand_tools);
        let _ = writeln!(text, "show_tokens={}", self.show_tokens);
        let _ = writeln!(text, "speak_replies={}", self.speak_replies);
        let _ = writeln!(text, "notify_asks={}", self.notify_asks);
        let _ = writeln!(text, "notify_finished={}", self.notify_finished);
        let _ = writeln!(text, "notify_failed={}", self.notify_failed);
        let _ = writeln!(text, "notify_updates={}", self.notify_updates);
        let _ = writeln!(text, "show_commands={}", self.show_commands);
        let _ = writeln!(text, "voice_chimes={}", self.voice_chimes);
        let _ = writeln!(text, "usage_warning={}", self.usage_warning);
        let _ = writeln!(text, "pause_ms={}", self.pause_ms);
        let _ = writeln!(text, "check_on_launch={}", self.check_on_launch);
        let _ = writeln!(text, "speech_rate={}", self.speech_rate);
        let _ = writeln!(text, "speech_volume={}", self.speech_volume);
        if let Some((name, _)) = ACCENTS
            .iter()
            .find(|(_, rgb)| self.accent == Some(Color(*rgb)))
        {
            let _ = writeln!(text, "accent={name}");
        }
        if let Some((_, name)) = DENSITIES
            .iter()
            .find(|(density, _)| self.density == *density)
        {
            let _ = writeln!(text, "density={name}");
        }
        if let Ok(json) = serde_json::to_string(self.chats.as_ref()) {
            text.push_str("chats=");
            text.push_str(&json);
            text.push('\n');
        }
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
                "chats" => {
                    if let Ok(defaults) = serde_json::from_str(value) {
                        prefs.chats = Arc::new(defaults);
                    }
                }
                "color_mode" => {
                    if let Some(mode) = ColorMode::parse(value) {
                        prefs.color_mode = mode;
                    }
                }
                "accent" => {
                    prefs.accent = ACCENTS
                        .iter()
                        .find(|(name, _)| *name == value)
                        .map(|(_, rgb)| Color(*rgb));
                }
                "density" => {
                    prefs.density = DENSITIES
                        .iter()
                        .find(|(_, name)| *name == value)
                        .map(|(density, _)| *density)
                        .unwrap_or_default();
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
                "speak_replies" => prefs.speak_replies = value.parse().unwrap_or(true),
                "notify_asks" => prefs.notify_asks = value.parse().unwrap_or(true),
                "notify_finished" => prefs.notify_finished = value.parse().unwrap_or(true),
                "notify_failed" => prefs.notify_failed = value.parse().unwrap_or(true),
                "notify_updates" => prefs.notify_updates = value.parse().unwrap_or(true),
                "show_commands" => prefs.show_commands = value.parse().unwrap_or(true),
                "voice_chimes" => prefs.voice_chimes = value.parse().unwrap_or(true),
                "send_enter" => prefs.send_enter = value.parse().unwrap_or_default(),
                "confirm_answers" => prefs.confirm_answers = value.parse().unwrap_or_default(),
                "expand_tools" => prefs.expand_tools = value.parse().unwrap_or_default(),
                "show_tokens" => prefs.show_tokens = value.parse().unwrap_or_default(),
                "usage_warning" => {
                    prefs.usage_warning = value.parse::<u8>().unwrap_or(70).clamp(1, 90);
                }
                "pause_ms" => {
                    prefs.pause_ms = value.parse::<u16>().unwrap_or_default().min(5000);
                }
                "check_on_launch" => prefs.check_on_launch = value.parse().unwrap_or(true),
                "speech_rate" => {
                    prefs.speech_rate = value.parse::<u8>().unwrap_or(100).clamp(50, 200);
                }
                "speech_volume" => {
                    prefs.speech_volume = value.parse::<u8>().unwrap_or(100).clamp(0, 100);
                }
                "keep_listening" => prefs.keep_listening = value.parse().unwrap_or(true),
                "offline_recognition" => prefs.offline_recognition = value.parse().unwrap_or(false),
                "haptics" => {
                    if let Ok(haptics) = value.parse::<bool>() {
                        prefs.haptics = haptics;
                    }
                }
                "show_thoughts" => prefs.show_thoughts = value.parse().unwrap_or_default(),
                "project_sort" => {
                    prefs.project_sort = ProjectSort::parse(value).unwrap_or_default();
                }
                "reduce_motion" => prefs.reduce_motion = value.parse().unwrap_or_default(),
                "update_channel" => prefs.update_channel = UpdateChannel::from_name(value),
                "hold_to_record" => {
                    if let Ok(hold) = value.parse::<bool>() {
                        prefs.hold_to_record = hold;
                    }
                }
                _ => {}
            }
        }
        prefs
    }
}
