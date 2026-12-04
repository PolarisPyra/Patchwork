//! The app's menu sliding in from the left: opening and shutting it, the swipe that draws it
//! out, and the layer it stands in.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;
use std::time::Instant;

use gpui::base::TextSelection;
use gpui::{
    App, Context, DispatchPhase, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    ScrollEvent, ScrollSource, StatefulInteractiveElement as _, Styled as _, TouchPhase, Window,
    canvas, div, px,
};
use loom_input::drawer::Step;
use loom_motion::sheet::reach;
use patchwork_design_theme::theme;

use super::touch::{clear_gesture_exclusion, finger, finger_samples, touch_slop};
use super::{Nav, Screen, full};

/// How dark the page under the open menu turns.
const DRAWER_SCRIM: f32 = 0.45;

impl Nav {
    /// Slides the app's menu open, putting the keyboard away.
    pub(super) fn open_drawer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.can_open_drawer(cx) {
            return;
        }
        TextSelection::clear(window, cx);
        window.blur(cx);
        window.dismiss_virtual_keyboard();
        self.slide.open(f32::from(window.viewport_size().width));
        cx.notify();
    }

    /// Slides the app's menu shut, its search cleared.
    pub(super) fn close_drawer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.slide.close();
        self.drawer
            .update(cx, |drawer, cx| drawer.reset(window, cx));
        cx.notify();
    }

    /// Whether the menu can come out: on a first screen, past pairing, and not inside a Settings
    /// sub-page.
    pub(super) fn can_open_drawer(&self, cx: &App) -> bool {
        self.shown != Screen::Pairing
            && !self.history.any()
            && !(self.shown == Screen::Settings && self.settings.read(cx).in_subpage())
    }

    /// Watches the pans over a first screen for a swipe sideways, which moves the app's menu with
    /// the finger, out from shut or back from open, and lets it go open or shut. Other pans go on
    /// to the page or the menu.
    pub(super) fn swipe_listener(&self, cx: &mut Context<'_, Self>) -> gpui::AnyElement {
        let (nav, swipe, slide) = (
            cx.entity().downgrade(),
            Rc::clone(&self.swipe),
            self.slide.clone(),
        );
        // Where the pan has carried the finger, from where it began and the steps since. It
        // outlives the frame, as the pan does.
        let trail = Rc::clone(&self.trail);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let (nav, swipe, slide, trail) = (
                    nav.clone(),
                    Rc::clone(&swipe),
                    slide.clone(),
                    Rc::clone(&trail),
                );
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    if TextSelection::touch_selection(window, cx)
                        .is_some_and(|selection| selection.dragging().is_some())
                    {
                        return;
                    }
                    let width = f32::from(bounds.size.width);
                    if event.touch_phase == TouchPhase::Started {
                        trail.set(event.position);
                    }
                    trail.set(trail.get() + event.delta.pixel_delta(px(1.)));
                    let at = finger(event, trail.get()).map(|p| (f32::from(p.x), f32::from(p.y)));
                    let samples = finger_samples();
                    let now = Instant::now();
                    let (menu, moving) = slide.frame(now);
                    let mut swipe_guard = swipe.borrow_mut();
                    swipe_guard.set_slop(touch_slop());
                    let step = swipe_guard.pan_with_samples(
                        match event.touch_phase {
                            TouchPhase::Started => loom_input::TouchPhase::Started,
                            TouchPhase::Moved => loom_input::TouchPhase::Moved,
                            TouchPhase::Ended => loom_input::TouchPhase::Ended,
                            TouchPhase::Cancelled => loom_input::TouchPhase::Cancelled,
                        },
                        at,
                        &samples,
                        menu,
                        reach(width),
                        now,
                    );
                    drop(swipe_guard);
                    match step {
                        Step::Pass => return,
                        Step::Swallow => {
                            cx.stop_propagation();
                            return;
                        }
                        Step::Hold(offset) => {
                            if !slide.is_open() {
                                TextSelection::clear(window, cx);
                                window.blur(cx);
                                window.dismiss_virtual_keyboard();
                            }
                            slide.hold(offset);
                            if offset.to_bits() == menu.to_bits() && !moving {
                                cx.stop_propagation();
                                return;
                            }
                        }
                        Step::LetGo { open, speed } => {
                            slide.let_go(open, width, speed);
                            // The fling after the swipe moves nothing, so a tap needn't wait it out.
                            #[cfg(target_os = "android")]
                            patchwork_android_platform::absorb_fling();
                            if !open {
                                let _ = nav.update(cx, |nav, cx| {
                                    nav.drawer.update(cx, |drawer, cx| drawer.reset(window, cx));
                                });
                            }
                        }
                    }
                    cx.stop_propagation();
                    let _ = nav.update(cx, |_, cx| cx.notify());
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// The app's menu standing `offset` out from the left edge of a window `width` wide, over a
    /// scrim that darkens the page as it comes and shuts it when tapped.
    pub(super) fn drawer_layer(
        &self,
        offset: f32,
        width: f32,
        top: Pixels,
        cx: &mut Context<'_, Self>,
    ) -> gpui::AnyElement {
        let t = theme(cx);
        let reach = reach(width);
        let share = (offset / reach.max(1.)).clamp(0., 1.);
        let panel = div()
            .id("drawer")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(offset - reach))
            .w(px(reach))
            .pt(top)
            .occlude()
            .bg(t.bg_panel)
            .border_r_1()
            .border_color(t.border)
            .child(self.drawer.clone().cached(full()));
        if offset <= 0. {
            return panel.into_any_element();
        }
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("drawer-scrim")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::black().opacity(DRAWER_SCRIM * share))
                    .on_click(cx.listener(|nav, _, window, cx| nav.close_drawer(window, cx))),
            )
            .child(panel)
            .child(canvas(
                |_, _, _| {},
                |_, (), _, _| clear_gesture_exclusion(),
            ))
            .into_any_element()
    }
}
