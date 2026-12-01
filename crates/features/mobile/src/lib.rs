//! Patchwork's phone screens: pairing with a Patchwork, its projects, a project's chats, one chat,
//! the approvals waiting, and settings. Each is a view drawn from [`Session`](patchwork_client::Session) in
//! the shared theme and components, and asks the app to move between them with an event.

// Rust guideline compliant 2026-10-09

mod actions;
pub mod approvals;
pub mod archived;
pub mod chat;
pub mod chats;
mod compat;
pub mod drawer;
mod hold;
pub mod hud;
pub mod install;
pub mod overlay;
pub mod pairing;
pub mod prefs;
pub mod projects;
mod pull;
mod rail;
pub mod scan;
mod search;
pub mod settings;
pub mod sphere;
pub mod voice;

mod time;

pub use approvals::{ApprovalsEvent, ApprovalsScreen};
pub use archived::{ArchivedEvent, ArchivedScreen};
pub use chat::{ChatEvent, ChatScreen};
pub use chats::{ChatsEvent, ChatsScreen};
pub use drawer::{DrawerEvent, DrawerScreen};
pub use overlay::Overlay;
pub use pairing::{PairingEvent, PairingScreen};
pub use projects::{ProjectsEvent, ProjectsScreen};
pub use settings::{SettingsEvent, SettingsScreen};

use gpui::component::Sizable as _;
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::{h_flex, v_flex};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, FontWeight, Global, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, pulsating_between, px,
};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm};

/// The height of a field or a button a thumb taps: 44, the smallest a touch target should be.
const TOUCH: f32 = 44.;
/// The space between the buttons in a screen's top row.
const BUTTON_GAP: f32 = 8.;
/// How strongly a pressed round button lightens: the text color at this opacity.
const PRESSED: f32 = 0.16;
/// The corner radius of fields and buttons.
const CONTROL_RADIUS: f32 = 10.;
/// The size of the dot that marks an agent running a turn.
const DOT: f32 = 6.;
/// How long the live dot takes to fade and come back once.
const PULSE: Duration = Duration::from_millis(1400);
/// The size of a list row's mark.
const MARK: f32 = 44.;
/// The size of a screen's large title.
const TITLE: f32 = 32.;
/// How strongly a lit row (the open chat, or the row whose menu is up) shows: the text color at
/// this opacity, a light grey over the dark palettes and a soft one over the light.
const LIT: f32 = 0.14;

/// The light grey behind a lit row: the chat that is open, or the row a hold opened a menu for.
fn lit(t: &Theme) -> gpui::Hsla {
    t.text.opacity(LIT)
}

/// Whether this is the dev build, made by `scripts/cargo-android --dev` and installed beside the
/// release app.
pub const DEV_BUILD: bool = option_env!("PATCHWORK_ANDROID_DEV").is_some();

/// The "Dev" tag the dev build shows beside its name, so it is not mistaken for the release app.
/// None in the release app.
fn dev_tag(t: &Theme) -> Option<gpui::component::tag::Tag> {
    DEV_BUILD.then(|| {
        gpui::component::tag::Tag::custom(t.warning_soft, t.warning, t.warning)
            .xsmall()
            .rounded_full()
            .child("Dev")
    })
}

/// The box a field's text sits in, 44 tall, its border brighter while it has the keyboard.
fn field_box(focused: bool, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(TOUCH))
        .min_w_0()
        .overflow_hidden()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(if focused { t.accent } else { t.border })
        .bg(t.bg_panel)
        .px_3()
        .text_size(px(fs_md()))
        .text_color(t.text)
}

/// A round 44 button holding `icon`, named `label` for screen readers: the back, settings and
/// stop buttons at a screen's top.
///
/// It stays in the theme's greys: a press lightens it, and nothing tints it. gpui-kit's ghost
/// button would paint its accent on hover, which a touch screen leaves on after every tap.
fn round_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    t: &Theme,
    cx: &App,
) -> Button {
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(t.text)
                .hover(t.bg_hover)
                .active(t.text.opacity(PRESSED)),
        )
        .bg(t.bg_hover)
        .border_1()
        .border_color(t.border)
        .icon(icon)
        .large()
        .size(px(TOUCH))
        .rounded_full()
        .accessibility_label(label)
}

/// A back button with `id`: a round chevron, named "Back" for screen readers.
fn back_button(id: impl Into<ElementId>, t: &Theme, cx: &App) -> Button {
    round_button(id, IconName::CaretLeft, "Back", t, cx)
}

/// The button at a screen's top left: one that opens the app's menu when `menu`, as on the first
/// screen, else a back button.
fn lead_button(id: impl Into<ElementId>, menu: bool, t: &Theme, cx: &App) -> Button {
    if menu {
        round_button(id, IconName::TextAlignLeft, "Open menu", t, cx)
    } else {
        back_button(id, t, cx)
    }
}

/// The top of a list screen: a row with `left`'s button at the start and `right`'s buttons at the
/// end, then the screen's large title under it. `search` is the search pill, which grows out of
/// the first of `right`, the search button, and stretches leftward from it toward `left`.
fn list_head(
    left: impl IntoElement,
    search: Option<AnyElement>,
    right: Vec<Button>,
    title: impl Into<SharedString>,
    t: &Theme,
) -> Div {
    // The pill's right edge is the search button's: past the buttons after it.
    let after_search =
        f32::from(u16::try_from(right.len().saturating_sub(1)).unwrap_or(0)) * (TOUCH + BUTTON_GAP);
    let track = search.map(|pill| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right(px(after_search))
            .flex()
            .justify_end()
            .child(pill)
    });
    v_flex()
        .flex_none()
        .px_4()
        .pt_3()
        .pb_2()
        .gap_3()
        .child(
            h_flex()
                .h(px(TOUCH))
                .items_center()
                .gap(px(BUTTON_GAP))
                .child(left)
                .child(
                    // The buttons draw after the pill, so the search button sits at its end.
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .relative()
                        .children(track)
                        .child(
                            h_flex()
                                .absolute()
                                .top_0()
                                .right_0()
                                .h_full()
                                .gap(px(BUTTON_GAP))
                                .children(right),
                        ),
                ),
        )
        .child(
            div()
                .truncate()
                .text_size(px(TITLE))
                .line_height(px(TITLE + 8.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.text)
                .child(title.into()),
        )
}

/// gpui-kit's [`Empty`] with `title` as the reason a screen's list has nothing in it.
fn empty_state(title: &'static str, t: &Theme) -> Empty {
    Empty::new().p_6().header(
        EmptyHeader::new().title(
            EmptyTitle::new()
                .font_weight(FontWeight::NORMAL)
                .text_color(t.text_muted)
                .child(title),
        ),
    )
}

/// A still accent dot, as the one that marks a live connection.
fn dot(t: &Theme) -> Div {
    div().flex_none().size(px(DOT)).rounded_full().bg(t.accent)
}

/// The dot that marks an agent running a turn, the one place the accent shows in a list. It
/// breathes, fading and coming back, while the agent works; `id` keeps its place in the pulse.
fn live_dot(id: impl Into<ElementId>, t: &Theme) -> impl IntoElement {
    dot(t).with_animation(
        id,
        Animation::new(PULSE)
            .repeat()
            .with_easing(pulsating_between(0.3, 1.)),
        gpui::Styled::opacity,
    )
}

/// How the app taps the phone's vibration motor.
struct Haptic(Rc<dyn Fn()>);

impl Global for Haptic {}

/// Tells the screens how to tap the phone's vibration motor, which a press on send or on a swiped
/// row's action does. Without it they stay silent.
pub fn set_haptic(tick: impl Fn() + 'static, cx: &mut App) {
    cx.set_global(Haptic(Rc::new(tick)));
}

/// Taps the vibration motor once, as a pressed button does, when the app gave a way to.
fn tick(cx: &App) {
    if let Some(haptic) = cx.try_global::<Haptic>() {
        (haptic.0)();
    }
}

/// A list row's mark `size` across: `glyph` in a round tile, in the theme's greys, so the
/// title beside it is what the eye reads.
fn mark(glyph: IconName, size: f32, t: &Theme) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.bg_hover)
        .border_1()
        .border_color(t.border)
        .child(icon(glyph, (size * 0.5).round()).text_color(t.text_muted))
}

/// One row of a list: the mark, the title with the time at its right and a live dot before the
/// time when running, and a quiet line under them.
fn list_row(
    mark: Div,
    title: impl Into<SharedString>,
    time: impl Into<SharedString>,
    preview: impl IntoElement,
    live: bool,
    t: &Theme,
) -> Div {
    h_flex().w_full().min_w_0().gap_3().child(mark).child(
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(title.into()),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_1p5()
                            .children(live.then(|| live_dot("live", t)))
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .text_color(t.text_muted)
                                    .child(time.into()),
                            ),
                    ),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(preview),
            ),
    )
}

/// The round search button at a list's top right, which the search pill grows out of.
///
/// While the pill is `open` the button draws no circle of its own, so the pill's outline runs
/// around the magnifying glass at its end.
fn search_button(id: &'static str, open: bool, t: &Theme, cx: &App) -> Button {
    let button = round_button(id, IconName::MagnifyingGlass, "Search", t, cx);
    if open {
        button
            .bg(gpui::transparent_black())
            .border_color(gpui::transparent_black())
    } else {
        button
    }
}

/// Whether `name` holds `query`, ignoring case. An empty query matches every name.
fn matches(name: &str, query: &str) -> bool {
    let query = query.trim();
    query.is_empty() || name.to_lowercase().contains(&query.to_lowercase())
}

/// `n` with `one` or `many` after it, as in "1 chat" or "12 chats".
fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

#[cfg(test)]
mod tests {
    use super::{count, matches};

    #[test]
    fn one_takes_the_singular_and_every_other_count_the_plural() {
        assert_eq!(count(0, "chat", "chats"), "0 chats");
        assert_eq!(count(1, "chat", "chats"), "1 chat");
        assert_eq!(count(12, "chat", "chats"), "12 chats");
    }

    #[test]
    fn search_ignores_case_and_an_empty_query_matches_all() {
        assert!(matches("Patchwork", "patch"));
        assert!(matches("Patchwork", "  "));
        assert!(!matches("Patchwork", "viper"));
    }
}
