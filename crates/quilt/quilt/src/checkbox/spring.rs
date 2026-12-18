//! A value that springs toward its target while a control renders, as a checkbox's mark fades
//! and a switch's thumb slides. Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui::{App, ElementId, SpringConfig, SpringState, Window};

/// How a spring moves: how fast it responds, how much it bounces and when it counts as settled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spring {
    response: Duration,
    damping: f32,
    epsilon: f32,
    travel: bool,
}

impl Spring {
    /// A control's small state change, such as a check mark fading: 180ms, no bounce.
    pub(crate) const CONTROL: Self = Self {
        response: Duration::from_millis(180),
        damping: 1.0,
        epsilon: 0.001,
        travel: true,
    };

    /// Something sliding across a control, in pixels: 280ms, a little bounce.
    pub(crate) const MOVE: Self = Self {
        response: Duration::from_millis(280),
        damping: 0.85,
        epsilon: 0.1,
        travel: true,
    };

    /// Whether the value moves at all; when it does not, it jumps to its target.
    pub(crate) const fn with_travel(mut self, travel: bool) -> Self {
        self.travel = travel;
        self
    }

    fn config(self) -> SpringConfig {
        let frequency = TAU / self.response.as_secs_f32();
        SpringConfig::new(frequency * frequency, 2.0 * self.damping * frequency, 1.0)
    }
}

#[derive(Clone, Copy)]
struct Motion {
    state: SpringState,
    target: f32,
    updated_at: Instant,
}

/// The value, keyed by `id`, as it springs toward `target`.
///
/// The first value is the target. A later target is reached from wherever the value is, keeping
/// its velocity, and the window is asked for frames until it settles. With reduced motion, or a
/// spring that does not travel, the value is the target at once.
pub(crate) fn spring(
    id: ElementId,
    target: f32,
    spring: Spring,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let now = cx.background_executor().now();
    let motion = window.use_keyed_state(id, cx, |_, _| Motion {
        state: SpringState {
            position: target,
            velocity: 0.0,
        },
        target,
        updated_at: now,
    });
    let snapshot = *motion.read(cx);
    #[expect(
        clippy::float_cmp,
        reason = "a settled spring holds its target exactly, as it was written"
    )]
    let at_rest = snapshot.state.position == target && snapshot.state.velocity == 0.0;
    if at_rest {
        return target;
    }

    let settle = |motion: &mut Motion| {
        motion.state = SpringState {
            position: target,
            velocity: 0.0,
        };
        motion.target = target;
        motion.updated_at = now;
    };
    if cx.reduce_motion() || !spring.travel {
        motion.update(cx, |motion, _| settle(motion));
        return target;
    }

    // Step over the frame that just passed under the old target, then aim at the new one.
    let elapsed = now
        .saturating_duration_since(snapshot.updated_at)
        .as_secs_f32();
    let config = spring.config();
    let stepped = config.step(snapshot.state, snapshot.target, elapsed);
    if config.is_settled(stepped, target, spring.epsilon) {
        motion.update(cx, |motion, _| settle(motion));
        return target;
    }

    motion.update(cx, |motion, _| {
        motion.state = stepped;
        motion.target = target;
        motion.updated_at = now;
    });
    window.request_animation_frame();
    stepped.position
}
