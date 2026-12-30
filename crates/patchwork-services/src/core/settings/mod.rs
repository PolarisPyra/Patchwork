//! The app's settings: their shape ([`types`]), saving them ([`save`]), and keeping the
//! terminal's and the agent CLIs' variables' values in the vault ([`seal`]).

mod connect;
mod save;
mod seal;
mod types;

pub(crate) use save::follow;
pub(crate) use seal::{forget, unseal};
#[doc(inline)]
pub use crate::core::notifications::NotificationSettings;
#[doc(inline)]
pub use types::{
    AgentVar, CheckSettings, CursorStyle, DetectLocale, DictationAlias, Integrations,
    LoggingSettings, LogLevel, LOG_LEVELS, ReplyVoice, ResumeAtLaunch, RightClickBehavior,
    Settings, TerminalSettings, Theme, TokenSettings, UpdateSettings, VisionModel, VoiceCadence,
    VoiceEngine, VoiceGender, VoiceSettings, KeepWorktrees, WorktreeCleanup, WorktreeSettings,
    WindowState,
};
