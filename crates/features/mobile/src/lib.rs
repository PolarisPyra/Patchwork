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
mod overscroll;
pub mod pairing;
pub mod prefs;
pub mod projects;
mod pull;
mod rail;
pub mod scan;
mod search;
pub mod settings;
pub mod sphere;
mod usage;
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

use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, ClickEvent, DispatchPhase, Div,
    ElementId, FontWeight, Global, HitboxBehavior, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Point, RenderOnce, ScrollEvent, ScrollSource, SharedString,
    Styled as _, TouchClickEvent, TouchPhase, Window, canvas, div, pulsating_between, px,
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

/// How far past a round button's edge a thumb may roll and still activate it when lifted.
const TAP_FORGIVE: f32 = 8.;

/// Click handler shared between a [`RoundButton`]'s normal click path and its touch-scroll
/// fallback.
type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Where a touch scroll over a [`RoundButton`] began and how far it has moved so far.
#[derive(Clone, Copy)]
struct TouchSpan {
    start: Point<Pixels>,
    travel: Point<Pixels>,
}

/// Tracks a touch scroll gesture that started on a [`RoundButton`] so a tap that caught a
/// window-wide fling or rolled slightly past touch slop still activates the button on release.
#[derive(Default)]
struct TouchTap {
    /// Active touch span while the touch stays within the button's forgiven bounds; `None` once
    /// it leaves, ends, or is cancelled.
    pressed: Rc<Cell<Option<TouchSpan>>>,
}

/// A round 44 button built from gpui-kit's [`Button`] that also activates when a touch over it
/// turns into a short touch scroll — either because it caught a window-wide list fling or because
/// a thumb rolled slightly past touch slop before lifting.
#[derive(IntoElement)]
pub(crate) struct RoundButton {
    id: ElementId,
    button: Button,
    on_click: Option<ClickHandler>,
    disabled: bool,
}

impl RoundButton {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        let handler: ClickHandler = Rc::new(handler);
        self.button = self.button.on_click({
            let handler = Rc::clone(&handler);
            move |event, window, cx| handler(event, window, cx)
        });
        self.on_click = Some(handler);
        self
    }

    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self.button = self.button.disabled(disabled);
        self
    }

    fn debug_selector(mut self, f: impl FnOnce() -> String) -> Self {
        self.button = self.button.debug_selector(f);
        self
    }
}

impl RenderOnce for RoundButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(handler) = self.on_click.filter(|_| !self.disabled) else {
            return self.button.into_any_element();
        };
        let state_id = ElementId::NamedChild(Arc::new(self.id), SharedString::from("touch"));
        let pressed = Rc::clone(
            &window
                .use_keyed_state(state_id, cx, |_, _| TouchTap::default())
                .read(cx)
                .pressed,
        );
        let watcher = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_bounds, hitbox, window, _| {
                let pending_fire: Rc<Cell<Option<Point<Pixels>>>> = Rc::new(Cell::new(None));
                let allowed = hitbox.bounds.dilate(px(TAP_FORGIVE));
                window.on_mouse_event({
                    let pressed = Rc::clone(&pressed);
                    let pending_fire = Rc::clone(&pending_fire);
                    let handler = Rc::clone(&handler);
                    move |event: &ScrollEvent, phase, window, cx| {
                        if event.source != ScrollSource::Touch {
                            return;
                        }
                        let step = event.delta.pixel_delta(px(1.));
                        match phase {
                            DispatchPhase::Capture => {
                                pending_fire.set(None);
                                match event.touch_phase {
                                    TouchPhase::Started => {
                                        let pos = event.position + step;
                                        if hitbox.is_hovered_at(event.position, window)
                                            && allowed.contains(&pos)
                                        {
                                            pressed.set(Some(TouchSpan {
                                                start: event.position,
                                                travel: step,
                                            }));
                                        } else {
                                            pressed.set(None);
                                        }
                                    }
                                    TouchPhase::Moved => {
                                        if let Some(span) = pressed.get() {
                                            let next = span.travel + step;
                                            if event.position == span.start
                                                && allowed.contains(&(span.start + next))
                                            {
                                                pressed.set(Some(TouchSpan {
                                                    start: span.start,
                                                    travel: next,
                                                }));
                                            } else {
                                                pressed.set(None);
                                            }
                                        }
                                    }
                                    TouchPhase::Ended => {
                                        if let Some(span) = pressed.take() {
                                            let end = span.start + span.travel + step;
                                            if event.position == span.start
                                                && allowed.contains(&end)
                                            {
                                                pending_fire.set(Some(end));
                                            }
                                        }
                                    }
                                    TouchPhase::Cancelled => {
                                        pressed.set(None);
                                    }
                                }
                            }
                            DispatchPhase::Bubble => {
                                if let Some(position) = pending_fire.take() {
                                    absorb_fling(cx);
                                    cx.stop_propagation();
                                    let click = ClickEvent::Touch(TouchClickEvent {
                                        position,
                                        tap_count: 1,
                                        long_press: false,
                                    });
                                    handler(&click, window, cx);
                                }
                            }
                        }
                    }
                });
            },
        )
        .size_full();
        div()
            .relative()
            .flex_none()
            .size(px(TOUCH))
            .child(self.button)
            .child(div().absolute().inset_0().child(watcher))
            .into_any_element()
    }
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
) -> RoundButton {
    let id = id.into();
    let button = Button::new(id.clone())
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
        .accessibility_label(label);
    RoundButton {
        id,
        button,
        on_click: None,
        disabled: false,
    }
}

/// A back button with `id`: a round chevron, named "Back" for screen readers.
fn back_button(id: impl Into<ElementId>, t: &Theme, cx: &App) -> RoundButton {
    round_button(id, IconName::CaretLeft, "Back", t, cx)
}

/// The button at a screen's top left: one that opens the app's menu when `menu`, as on the first
/// screen, else a back button.
fn lead_button(id: impl Into<ElementId>, menu: bool, t: &Theme, cx: &App) -> RoundButton {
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
    right: Vec<RoundButton>,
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

/// Taps the vibration motor once, as a pressed button does, when the app gave a way to and
/// haptic feedback is enabled in preferences.
fn tick(cx: &App) {
    if !crate::prefs::MobilePrefs::get(cx).haptics {
        return;
    }
    if let Some(haptic) = cx.try_global::<Haptic>() {
        (haptic.0)();
    }
}

/// How the app asks the platform layer to cancel GPUI's window-wide scroll fling after a gesture
/// that does not scroll a list (such as a row swipe, pull-to-refresh, or button tap).
struct AbsorbFling(Rc<dyn Fn()>);

impl Global for AbsorbFling {}

/// Tells the screens how to cancel a scroll fling that a non-scrolling gesture should absorb.
pub fn set_absorb_fling(absorb: impl Fn() + 'static, cx: &mut App) {
    cx.set_global(AbsorbFling(Rc::new(absorb)));
}

/// Cancels GPUI's pending scroll fling if the app registered an absorber. Returns whether one was
/// registered.
pub(crate) fn absorb_fling(cx: &App) -> bool {
    let Some(absorber) = cx.try_global::<AbsorbFling>() else {
        return false;
    };
    (absorber.0)();
    true
}

struct GestureExclusion(Rc<dyn Fn(Option<Bounds<Pixels>>)>);

impl Global for GestureExclusion {}

pub fn set_gesture_exclusion(handler: impl Fn(Option<Bounds<Pixels>>) + 'static, cx: &mut App) {
    cx.set_global(GestureExclusion(Rc::new(handler)));
}

pub(crate) fn exclude_system_gesture(rect: Option<Bounds<Pixels>>, cx: &App) {
    if let Some(exclusion) = cx.try_global::<GestureExclusion>() {
        (exclusion.0)(rect);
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
fn search_button(id: &'static str, open: bool, t: &Theme, cx: &App) -> RoundButton {
    let mut button = round_button(id, IconName::MagnifyingGlass, "Search", t, cx);
    if open {
        button.button = button
            .button
            .bg(gpui::transparent_black())
            .border_color(gpui::transparent_black());
    }
    button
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
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        AppContext as _, Bounds, Context, DispatchPhase, InputEvent as _, InteractiveElement as _,
        IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _,
        Point, Render, ScrollDelta, ScrollEvent, ScrollSource, Styled as _, TouchPhase, Window,
        WindowBounds, WindowOptions, canvas, div, point, px, size,
    };
    use patchwork_design_icons::IconName;
    use patchwork_design_theme::Theme;

    use super::{count, matches, round_button, set_absorb_fling};

    struct ButtonHarness {
        taps: Rc<Cell<usize>>,
        disabled: bool,
        occluded: bool,
        swallow_scroll_in_capture: bool,
    }

    impl Render for ButtonHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
            let t = Theme::dark();
            let taps = Rc::clone(&self.taps);
            let button = round_button("test.round", IconName::TextAlignLeft, "Menu", &t, cx)
                .disabled(self.disabled)
                .on_click(move |_, _, _| taps.set(taps.get() + 1));
            let swallow = self.swallow_scroll_in_capture;
            div()
                .relative()
                .size_full()
                .child(div().p(px(20.)).child(button))
                .children(self.occluded.then(|| div().absolute().inset_0().occlude()))
                .children(swallow.then(|| {
                    div().absolute().inset_0().child(
                        canvas(
                            |_, _, _| {},
                            |_, (), window, _| {
                                window.on_mouse_event(|event: &ScrollEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.source == ScrollSource::Touch
                                    {
                                        cx.stop_propagation();
                                    }
                                });
                            },
                        )
                        .size_full(),
                    )
                }))
        }
    }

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

    #[gpui::test]
    fn round_button_activates_on_normal_tap_caught_fling_and_thumb_roll(
        cx: &mut gpui::TestAppContext,
    ) {
        let taps = Rc::new(Cell::new(0usize));
        let absorbed = Rc::new(Cell::new(0usize));
        let (window, view) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let absorbed = Rc::clone(&absorbed);
            set_absorb_fling(move || absorbed.set(absorbed.get() + 1), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(200.)),
                })),
                ..WindowOptions::default()
            };
            let taps = Rc::clone(&taps);
            gpui::open_window(options, cx, |_, cx| {
                cx.new(|_| ButtonHarness {
                    taps,
                    disabled: false,
                    occluded: false,
                    swallow_scroll_in_capture: false,
                })
            })
            .expect("a test window")
        });
        let draw = |cx: &mut gpui::TestAppContext| {
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
            cx.run_until_parked();
        };
        let scroll = |cx: &mut gpui::TestAppContext,
                      position: Point<gpui::Pixels>,
                      phase: TouchPhase,
                      dx: f32,
                      dy: f32| {
            cx.update_window(window, |_, window, cx| {
                let event = ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                    modifiers: Modifiers::none(),
                    touch_phase: phase,
                    source: ScrollSource::Touch,
                };
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .expect("the window is open");
            draw(cx);
        };

        draw(cx);
        // Button is at (20..64, 20..64), center is (42, 42).
        let center = point(px(42.), px(42.));

        // 1. Normal tap (MouseDown + MouseUp) activates once.
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: center,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: center,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
        })
        .expect("the window is open");
        draw(cx);
        assert_eq!(taps.get(), 1);

        // 2. Tap that caught a fling (ScrollEvent Started -> small jitter -> Ended) activates
        //    once and absorbs any residual fling.
        scroll(cx, center, TouchPhase::Started, 0., 0.);
        scroll(cx, center, TouchPhase::Moved, 2., -1.);
        scroll(cx, center, TouchPhase::Ended, 0., 0.);
        assert_eq!(taps.get(), 2);
        assert_eq!(absorbed.get(), 1);

        // 3. Thumb roll past GPUI touch slop that stays within the button's forgiven bounds
        //    still activates on release.
        scroll(cx, center, TouchPhase::Started, 14., 4.);
        scroll(cx, center, TouchPhase::Ended, 0., 0.);
        assert_eq!(taps.get(), 3);
        assert_eq!(absorbed.get(), 2);

        // 4. Dragging well outside the button does NOT activate it.
        scroll(cx, center, TouchPhase::Started, 0., 0.);
        scroll(cx, center, TouchPhase::Moved, 48., 0.);
        scroll(cx, center, TouchPhase::Ended, 0., 0.);
        assert_eq!(taps.get(), 3);

        // 5. Disabled buttons do not activate through the touch-scroll fallback.
        cx.update(|cx| {
            view.update(cx, |h, cx| {
                h.disabled = true;
                cx.notify();
            });
        });
        draw(cx);
        scroll(cx, center, TouchPhase::Started, 0., 0.);
        scroll(cx, center, TouchPhase::Ended, 0., 0.);
        assert_eq!(taps.get(), 3);
    }

    #[gpui::test]
    fn round_button_does_not_activate_when_occluded_or_stopped_in_capture(
        cx: &mut gpui::TestAppContext,
    ) {
        let taps = Rc::new(Cell::new(0usize));
        let (window, view) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(200.)),
                })),
                ..WindowOptions::default()
            };
            let taps = Rc::clone(&taps);
            gpui::open_window(options, cx, |_, cx| {
                cx.new(|_| ButtonHarness {
                    taps,
                    disabled: false,
                    occluded: true,
                    swallow_scroll_in_capture: false,
                })
            })
            .expect("a test window")
        });
        let draw = |cx: &mut gpui::TestAppContext| {
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
            cx.run_until_parked();
        };
        let scroll = |cx: &mut gpui::TestAppContext, phase: TouchPhase| {
            cx.update_window(window, |_, window, cx| {
                let event = ScrollEvent {
                    position: point(px(42.), px(42.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(0.))),
                    modifiers: Modifiers::none(),
                    touch_phase: phase,
                    source: ScrollSource::Touch,
                };
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .expect("the window is open");
            draw(cx);
        };

        draw(cx);
        // Occluded by scrim/overlay: must NOT fire.
        scroll(cx, TouchPhase::Started);
        scroll(cx, TouchPhase::Ended);
        assert_eq!(taps.get(), 0);

        // Unoccluded, but a Capture gesture handler (like DrawerSwipe) stops propagation:
        // must NOT fire, nor on a follow-up Ended event.
        cx.update(|cx| {
            view.update(cx, |h, cx| {
                h.occluded = false;
                h.swallow_scroll_in_capture = true;
                cx.notify();
            });
        });
        draw(cx);
        scroll(cx, TouchPhase::Started);
        scroll(cx, TouchPhase::Ended);
        scroll(cx, TouchPhase::Ended);
        assert_eq!(taps.get(), 0);
    }
}
