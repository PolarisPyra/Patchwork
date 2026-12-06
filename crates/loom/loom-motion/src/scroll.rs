use crate::fling::Fling;
use crate::frame_dt;
use crate::spring::{Spring, SpringState};

/// How a scroll view coasts after a fling and gives at its edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollPhysics {
    /// How a fling coasts: Android's `OverScroller` physics.
    pub fling: Fling,
    /// How stiff the edges feel when dragged past: smaller gives less.
    pub rubber_band: f32,
    pub bounce: Spring,
}

impl Default for ScrollPhysics {
    fn default() -> Self {
        Self {
            fling: Fling::default(),
            rubber_band: 0.55,
            bounce: Spring::from_response(0.4, 1.),
        }
    }
}

/// Where a scroll is and how fast it is coasting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollState {
    pub offset: f32,
    pub velocity: f32,
}

impl ScrollPhysics {
    /// How far a drag of `overshoot` past an edge moves the content, in a view `extent` long.
    #[must_use]
    pub fn rubber_band(&self, overshoot: f32, extent: f32) -> f32 {
        if extent <= 0. {
            return 0.;
        }
        let x = overshoot.abs();
        let given = (1. - 1. / (x * self.rubber_band / extent + 1.)) * extent;
        given.copysign(overshoot)
    }

    /// Where a fling at `velocity` from `offset` comes to rest, unclamped.
    #[must_use]
    pub fn projected_end(&self, offset: f32, velocity: f32) -> f32 {
        offset + self.fling.distance(velocity)
    }

    /// Advances `state` by `dt` seconds within `0..=max`, coasting inside the bounds and
    /// springing back from outside them. Returns whether it is still moving.
    ///
    /// A `dt` outside 4 to 17.5 ms counts as one 60 Hz frame.
    pub fn step(&self, state: &mut ScrollState, max: f32, dt: f32) -> bool {
        let dt = frame_dt(dt);
        let max = max.max(0.);
        let edge = state.offset.clamp(0., max);
        if (state.offset - edge).abs() > f32::EPSILON {
            let mut spring = SpringState {
                value: state.offset,
                velocity: state.velocity,
                target: edge,
            };
            spring.step(&self.bounce, dt);
            if spring.is_settled(0.5) {
                spring.snap();
            }
            state.offset = spring.value;
            state.velocity = spring.velocity;
        } else {
            let (moved, velocity) = self.fling.coast(state.velocity, dt);
            state.offset += moved;
            state.velocity = velocity;
            if state.velocity.abs() < 1. {
                state.velocity = 0.;
            }
        }
        state.velocity != 0. || (state.offset - state.offset.clamp(0., max)).abs() > f32::EPSILON
    }
}
