pub(crate) mod channel;
pub(crate) mod compat;
pub(crate) mod host;
pub(crate) mod install;
pub(crate) mod keyboard;
pub(crate) mod lists;
pub(crate) mod motion;
pub(crate) mod prefs;
pub(crate) mod scan;
pub(crate) mod time;

use std::rc::Rc;

use gpui::{App, Global};
use patchwork_ui::Theme;
use patchwork_protocol::chats::{Chat, ChatStatus};

pub(crate) const TOUCH: f32 = 44.;
pub(crate) const MARK: f32 = 44.;
pub(crate) const CHECK: f32 = 20.;
const LIT: f32 = 0.14;
pub(crate) const DEV_BUILD: bool = option_env!("PATCHWORK_ANDROID_DEV").is_some();
pub(crate) const UNTITLED: &str = "New chat";

#[must_use]
pub(crate) fn lit(t: &Theme) -> gpui::Hsla {
    t.text.opacity(LIT)
}

#[must_use]
pub(crate) fn title_of(chat: &Chat) -> String {
    if chat.title.trim().is_empty() {
        UNTITLED.to_string()
    } else {
        chat.title.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ModelTarget {
    Draft,
    Chat(String),
}

#[allow(
    dead_code,
    reason = "haptic variant ordinals match Android bridge codes"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Haptic {
    ImpactLight,
    ImpactMedium,
    ImpactHeavy,
    Soft,
    Rigid,
    Selection,
    NotificationSuccess,
    NotificationWarning,
    NotificationError,
    LongPress,
    ContextClick,
    KeyboardTap,
    KeyboardPress,
    KeyboardRelease,
    VirtualKey,
    VirtualKeyRelease,
    TextHandleMove,
    ToggleOn,
    ToggleOff,
    Confirm,
    Reject,
    GestureStart,
    GestureEnd,
    GestureThresholdActivate,
    GestureThresholdDeactivate,
    DragStart,
    SegmentTick,
    SegmentFrequentTick,
    ClockTick,
    EffectClick,
    EffectDoubleClick,
    EffectTick,
    EffectHeavyClick,
}

impl Haptic {
    #[must_use]
    pub(crate) fn code(self) -> i32 {
        self as i32
    }
}

struct HapticMotor(Rc<dyn Fn(Haptic)>);

impl Global for HapticMotor {}

pub(crate) fn set_haptic(play: impl Fn(Haptic) + 'static, cx: &mut App) {
    cx.set_global(HapticMotor(Rc::new(play)));
}

pub(crate) fn haptic(kind: Haptic, cx: &App) {
    if !prefs::MobilePrefs::get(cx).haptics {
        return;
    }
    if let Some(motor) = cx.try_global::<HapticMotor>() {
        (motor.0)(kind);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowStatus {
    Waiting,
    Working,
    Failed,
    Unread,
    Idle,
}

impl RowStatus {
    #[must_use]
    pub(crate) fn of(chat: &Chat, pending_approvals: usize, open: bool) -> Self {
        if pending_approvals > 0 {
            Self::Waiting
        } else if chat.status == ChatStatus::Running {
            Self::Working
        } else if chat.archived_at.is_none()
            && chat.unread
            && !open
            && chat.status == ChatStatus::Error
        {
            Self::Failed
        } else if chat.archived_at.is_none() && chat.unread && !open {
            Self::Unread
        } else {
            Self::Idle
        }
    }

    #[must_use]
    pub(crate) fn highest(statuses: impl IntoIterator<Item = Self>) -> Self {
        let mut best = Self::Idle;
        for status in statuses {
            if status.rank() < best.rank() {
                best = status;
            }
        }
        best
    }

    const fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Working => 1,
            Self::Failed => 2,
            Self::Unread => 3,
            Self::Idle => 4,
        }
    }
}

#[must_use]
pub(crate) fn matches(name: &str, query: &str) -> bool {
    let query = query.trim();
    query.is_empty() || name.to_lowercase().contains(&query.to_lowercase())
}

#[must_use]
pub(crate) fn agent_kind(id: &str) -> Option<patchwork_domain::provider::AgentKind> {
    patchwork_domain::provider::AgentKind::ALL
        .into_iter()
        .find(|kind| kind.identity().id == id)
}

#[must_use]
pub(crate) fn agent_name(agent: &str) -> String {
    let mut chars = agent.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[must_use]
pub(crate) fn model_name(agent: &str, model: Option<&str>) -> String {
    let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return agent_name(agent);
    };
    let model = model.rsplit_once('/').map_or(model, |(_, tail)| tail);
    let Some(rest) = model.strip_prefix("claude-") else {
        return model.to_owned();
    };
    let mut words = Vec::new();
    let mut version = Vec::new();
    for part in rest.split('-').filter(|part| !part.is_empty()) {
        if part.chars().all(|c| c.is_ascii_digit()) {
            if part.len() <= 2 {
                version.push(part);
            }
        } else {
            words.push(agent_name(part));
        }
    }
    if !version.is_empty() {
        words.push(version.join("."));
    }
    if words.is_empty() {
        model.to_owned()
    } else {
        words.join(" ")
    }
}

#[must_use]
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}
