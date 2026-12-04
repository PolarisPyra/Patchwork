use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::base::TextSelection;
use gpui::{
    AnyElement, App, DispatchPhase, HitboxBehavior, IntoElement, ListState, ParentElement as _,
    ScrollEvent, ScrollSource, Styled as _, TouchPhase, Window, canvas, div, px,
};
use patchwork_design_theme::Theme;

const MAX_PULL: f32 = 40.;
const RESISTANCE_SPAN: f32 = 140.;
const SPRING_OMEGA: f32 = 13.;
const IDLE_RELAX: Duration = Duration::from_millis(220);
const SETTLE_PX: f32 = 0.2;
const SETTLE_VEL: f32 = 4.;
const ABSORB_MIN_DY: f32 = 4.;
const ABSORB_GAIN: f32 = 45.;
const ABSORB_MAX_VEL: f32 = 420.;

#[derive(Debug, Clone, Copy)]
struct Rebound {
    x0: f32,
    v0: f32,
    started: Instant,
}

impl Rebound {
    fn sample(&self, now: Instant) -> (f32, f32) {
        let t = now.saturating_duration_since(self.started).as_secs_f32();
        let decay = (-SPRING_OMEGA * t).exp();
        let a = self.v0 + SPRING_OMEGA * self.x0;
        let x = (self.x0 + a * t) * decay;
        let v = (self.v0 - SPRING_OMEGA * a * t) * decay;
        (x, v)
    }
}

#[derive(Debug, Default)]
struct State {
    touching: bool,
    raw: f32,
    ticked: bool,
    absorbed: bool,
    rebound: Option<Rebound>,
    last_pull: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepOutcome {
    Ignored,
    Absorbed,
    Pulled { consume: bool, haptic: bool },
    Released,
}

fn displaced(raw: f32) -> f32 {
    if raw == 0. || !raw.is_finite() {
        return 0.;
    }
    raw.signum() * MAX_PULL * (1. - (-raw.abs() / RESISTANCE_SPAN).exp())
}

fn inverse_displaced(offset: f32) -> f32 {
    if offset == 0. || !offset.is_finite() {
        return 0.;
    }
    let ratio = (offset.abs() / MAX_PULL).clamp(0., 0.99);
    offset.signum() * -RESISTANCE_SPAN * (1. - ratio).ln()
}

fn list_edges(list: &ListState) -> (bool, bool) {
    let count = list.item_count();
    if count == 0 {
        return (false, false);
    }
    let top_offset = list.logical_scroll_top();
    let at_top = top_offset.item_ix == 0 && f32::from(top_offset.offset_in_item) <= 0.5;
    let at_bottom = match list.is_scrolled_to_end() {
        Some(at_end) => at_end,
        None => {
            list.is_following_tail() || {
                let view = list.viewport_bounds();
                list.bounds_for_item(count - 1).is_some_and(|bounds| {
                    f32::from(bounds.bottom()) <= f32::from(view.bottom()) + 0.5
                })
            }
        }
    };
    (at_top, at_bottom)
}

#[derive(Debug, Default)]
pub(crate) struct Overscroll {
    state: Rc<RefCell<State>>,
}

impl Overscroll {
    pub(crate) fn clear(&self) {
        let mut state = self.state.borrow_mut();
        *state = State::default();
    }

    pub(crate) fn offset(&self, now: Instant) -> (f32, bool) {
        let mut state = self.state.borrow_mut();
        Self::relax_if_idle(&mut state, now);
        if state.raw != 0. {
            return (displaced(state.raw), false);
        }
        let Some(rebound) = state.rebound else {
            return (0., false);
        };
        let (x, v) = rebound.sample(now);
        if x.abs() < SETTLE_PX && v.abs() < SETTLE_VEL {
            state.rebound = None;
            return (0., false);
        }
        (x.clamp(-MAX_PULL, MAX_PULL), true)
    }

    fn relax_if_idle(state: &mut State, now: Instant) {
        if state.raw == 0. {
            return;
        }
        let idle = state
            .last_pull
            .is_none_or(|last| now.saturating_duration_since(last) >= IDLE_RELAX);
        if !idle {
            return;
        }
        let current = displaced(state.raw);
        state.raw = 0.;
        state.last_pull = None;
        if current.abs() >= SETTLE_PX {
            state.rebound = Some(Rebound {
                x0: current,
                v0: 0.,
                started: now,
            });
        }
    }

    fn step_state(
        state: &mut State,
        phase: TouchPhase,
        dx: f32,
        dy: f32,
        at_top: bool,
        at_bottom: bool,
        now: Instant,
    ) -> StepOutcome {
        match phase {
            TouchPhase::Started => {
                state.touching = true;
                state.ticked = false;
                state.absorbed = false;
                if let Some(rebound) = state.rebound.take() {
                    let (x, _) = rebound.sample(now);
                    state.raw = if x.abs() >= SETTLE_PX {
                        inverse_displaced(x)
                    } else {
                        0.
                    };
                }
                StepOutcome::Ignored
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if !state.touching {
                    return StepOutcome::Ignored;
                }
                state.touching = false;
                let current = displaced(state.raw);
                state.raw = 0.;
                if current.abs() >= SETTLE_PX {
                    state.rebound = Some(Rebound {
                        x0: current,
                        v0: 0.,
                        started: now,
                    });
                    StepOutcome::Released
                } else {
                    StepOutcome::Ignored
                }
            }
            TouchPhase::Moved => {
                if !state.touching {
                    if !state.absorbed
                        && state.rebound.is_none()
                        && dy.abs() >= ABSORB_MIN_DY
                        && dy.abs() >= dx.abs()
                        && ((at_top && dy > 0.) || (at_bottom && dy < 0.))
                    {
                        state.absorbed = true;
                        let v0 = (dy * ABSORB_GAIN).clamp(-ABSORB_MAX_VEL, ABSORB_MAX_VEL);
                        state.rebound = Some(Rebound {
                            x0: 0.,
                            v0,
                            started: now,
                        });
                        return StepOutcome::Absorbed;
                    }
                    return StepOutcome::Ignored;
                }

                state.last_pull = Some(now);

                if state.raw == 0. && dx.abs() > dy.abs() {
                    return StepOutcome::Ignored;
                }

                if state.raw > 0. {
                    let next = (state.raw + dy).max(0.);
                    let changed = (next - state.raw).abs() > f32::EPSILON;
                    state.raw = next;
                    return if changed || next > 0. {
                        StepOutcome::Pulled {
                            consume: true,
                            haptic: false,
                        }
                    } else {
                        StepOutcome::Ignored
                    };
                }

                if state.raw < 0. {
                    let next = (state.raw + dy).min(0.);
                    let changed = (next - state.raw).abs() > f32::EPSILON;
                    state.raw = next;
                    return if changed || next < 0. {
                        StepOutcome::Pulled {
                            consume: true,
                            haptic: false,
                        }
                    } else {
                        StepOutcome::Ignored
                    };
                }

                if (at_top && dy > 0.) || (at_bottom && dy < 0.) {
                    let resumed = state
                        .rebound
                        .take()
                        .map(|rebound| rebound.sample(now).0)
                        .filter(|x| x.abs() >= SETTLE_PX && x.signum() == dy.signum())
                        .map_or(0., inverse_displaced);
                    state.raw = resumed + dy;
                    let haptic = !state.ticked;
                    state.ticked = true;
                    return StepOutcome::Pulled {
                        consume: true,
                        haptic,
                    };
                }

                StepOutcome::Ignored
            }
        }
    }

    pub(crate) fn listener(
        &self,
        list: ListState,
        on_change: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let state = Rc::clone(&self.state);
        let on_change = Rc::new(on_change);
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let state = Rc::clone(&state);
                let list = list.clone();
                let on_change = Rc::clone(&on_change);
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    if TextSelection::touch_selection(window, cx)
                        .is_some_and(|selection| selection.dragging().is_some())
                    {
                        return;
                    }
                    if event.touch_phase == TouchPhase::Started
                        && (!bounds.contains(&event.position)
                            || !hitbox.is_hovered_at(event.position, window))
                    {
                        return;
                    }
                    let delta = event.delta.pixel_delta(px(1.));
                    let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                    let mut state = state.borrow_mut();
                    let needs_edges = event.touch_phase == TouchPhase::Moved
                        && dy != 0.
                        && dy.abs() >= dx.abs()
                        && if state.touching {
                            state.raw == 0.
                        } else {
                            !state.absorbed && state.rebound.is_none() && dy.abs() >= ABSORB_MIN_DY
                        };
                    let (at_top, at_bottom) = if needs_edges {
                        list_edges(&list)
                    } else {
                        (false, false)
                    };
                    let outcome = Self::step_state(
                        &mut state,
                        event.touch_phase,
                        dx,
                        dy,
                        at_top,
                        at_bottom,
                        Instant::now(),
                    );
                    drop(state);
                    match outcome {
                        StepOutcome::Ignored => {}
                        StepOutcome::Absorbed => {
                            on_change(window, cx);
                            window.refresh();
                        }
                        StepOutcome::Pulled { consume, haptic } => {
                            if haptic {
                                patchwork_mobile_shared::haptic(
                                    patchwork_mobile_shared::Haptic::GestureThresholdActivate,
                                    cx,
                                );
                            }
                            if consume {
                                cx.stop_propagation();
                            }
                            on_change(window, cx);
                            window.refresh();
                        }
                        StepOutcome::Released => {
                            patchwork_mobile_shared::absorb_fling(cx);
                            cx.stop_propagation();
                            on_change(window, cx);
                            window.refresh();
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(crate) fn edge_band(offset: f32, t: &Theme) -> Option<AnyElement> {
        let abs = offset.abs();
        if abs < SETTLE_PX {
            return None;
        }
        let intensity = (abs / MAX_PULL).clamp(0., 1.);
        let pill_w = 36. + 52. * intensity;
        let band = div()
            .absolute()
            .left_0()
            .right_0()
            .h(px(abs))
            .flex()
            .justify_center()
            .items_center()
            .bg(t.text.opacity(0.03 * intensity))
            .child(
                div()
                    .w(px(pill_w))
                    .h(px(2.5))
                    .rounded_full()
                    .bg(t.text_muted.opacity(0.28 * intensity)),
            );
        let positioned = if offset > 0. {
            band.top_0()
        } else {
            band.bottom_0()
        };
        Some(positioned.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::TouchPhase;

    use super::{MAX_PULL, Overscroll, StepOutcome, displaced, inverse_displaced};

    #[test]
    fn displacement_is_monotonic_asymptotic_and_invertible() {
        let small = displaced(20.);
        let large = displaced(400.);
        assert!(small > 0. && small < large && large < MAX_PULL);
        assert!((displaced(inverse_displaced(small)) - small).abs() < 1e-3);
        assert!((displaced(inverse_displaced(-small)) + small).abs() < 1e-3);
    }

    #[test]
    fn active_pull_unwinds_without_edge_information() {
        let overscroll = Overscroll::default();
        let now = Instant::now();
        let mut state = overscroll.state.borrow_mut();
        let _ = Overscroll::step_state(&mut state, TouchPhase::Started, 0., 0., false, false, now);
        let _ = Overscroll::step_state(&mut state, TouchPhase::Moved, 0., 40., true, false, now);
        assert_eq!(
            Overscroll::step_state(&mut state, TouchPhase::Moved, 0., -20., false, false, now),
            StepOutcome::Pulled {
                consume: true,
                haptic: false,
            }
        );
        assert_eq!(state.raw, 20.);
        let _ = Overscroll::step_state(&mut state, TouchPhase::Moved, 0., -20., false, false, now);
        assert_eq!(state.raw, 0.);
        assert_eq!(
            Overscroll::step_state(&mut state, TouchPhase::Moved, 0., 10., true, false, now),
            StepOutcome::Pulled {
                consume: true,
                haptic: false,
            }
        );
    }

    #[test]
    fn top_boundary_pull_stretches_haptics_once_and_springs_back() {
        let overscroll = Overscroll::default();
        let t0 = Instant::now();

        let _ = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Started,
            0.,
            0.,
            true,
            false,
            t0,
        );
        let first = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            40.,
            true,
            false,
            t0,
        );
        assert_eq!(
            first,
            StepOutcome::Pulled {
                consume: true,
                haptic: true,
            }
        );

        let second = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            60.,
            true,
            false,
            t0,
        );
        assert_eq!(
            second,
            StepOutcome::Pulled {
                consume: true,
                haptic: false,
            }
        );
        let (pulled, animating) = overscroll.offset(t0);
        assert!(pulled > 10. && pulled < MAX_PULL);
        assert!(!animating);

        let release = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Ended,
            0.,
            0.,
            true,
            false,
            t0,
        );
        assert_eq!(release, StepOutcome::Released);

        let (mid, still_moving) = overscroll.offset(t0 + Duration::from_millis(80));
        assert!(still_moving);
        assert!(mid > 0. && mid < pulled);

        let (end, moving_at_end) = overscroll.offset(t0 + Duration::from_millis(600));
        assert!(!moving_at_end);
        assert_eq!(end, 0.);
    }

    #[test]
    fn bottom_boundary_pull_and_unwind_before_scrolling() {
        let overscroll = Overscroll::default();
        let t0 = Instant::now();

        let _ = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Started,
            0.,
            0.,
            false,
            true,
            t0,
        );
        let pull = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            -50.,
            false,
            true,
            t0,
        );
        assert_eq!(
            pull,
            StepOutcome::Pulled {
                consume: true,
                haptic: true,
            }
        );
        assert!(overscroll.offset(t0).0 < 0.);

        let unwind = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            50.,
            false,
            true,
            t0,
        );
        assert_eq!(
            unwind,
            StepOutcome::Pulled {
                consume: true,
                haptic: false,
            }
        );
        assert_eq!(overscroll.offset(t0).0, 0.);

        let scroll = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            30.,
            false,
            true,
            t0,
        );
        assert_eq!(scroll, StepOutcome::Ignored);
    }

    #[test]
    fn mid_list_and_horizontal_swipes_are_ignored() {
        let overscroll = Overscroll::default();
        let t0 = Instant::now();
        let _ = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Started,
            0.,
            0.,
            false,
            false,
            t0,
        );
        let mid = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            40.,
            false,
            false,
            t0,
        );
        assert_eq!(mid, StepOutcome::Ignored);

        let horizontal = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            -30.,
            10.,
            true,
            false,
            t0,
        );
        assert_eq!(horizontal, StepOutcome::Ignored);
    }

    #[test]
    fn fling_hitting_edge_produces_absorb_bounce() {
        let overscroll = Overscroll::default();
        let t0 = Instant::now();
        let hit = Overscroll::step_state(
            &mut overscroll.state.borrow_mut(),
            TouchPhase::Moved,
            0.,
            12.,
            true,
            false,
            t0,
        );
        assert_eq!(hit, StepOutcome::Absorbed);
        let (peak, moving) = overscroll.offset(t0 + Duration::from_millis(55));
        assert!(moving && peak > 1. && peak < MAX_PULL);
        let (settled, still_moving) = overscroll.offset(t0 + Duration::from_millis(600));
        assert!(!still_moving && settled == 0.);
    }

    #[test]
    fn held_pull_relaxes_after_going_idle() {
        let overscroll = Overscroll::default();
        let t0 = Instant::now();
        for (phase, dy) in [(TouchPhase::Started, 0.), (TouchPhase::Moved, 40.)] {
            let _ = Overscroll::step_state(
                &mut overscroll.state.borrow_mut(),
                phase,
                0.,
                dy,
                true,
                false,
                t0,
            );
        }
        let (held, _) = overscroll.offset(t0 + Duration::from_millis(100));
        assert!(held > 1.);
        let (relaxing, moving) = overscroll.offset(t0 + Duration::from_millis(300));
        assert!(moving && relaxing > 0. && relaxing <= held);
        let (gone, still_moving) = overscroll.offset(t0 + Duration::from_millis(1000));
        assert!(!still_moving);
        assert_eq!(gone, 0.);
    }
}
