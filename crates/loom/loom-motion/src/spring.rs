use std::f32::consts::TAU;

use crate::frame_dt;

/// A damped spring pulling a value toward a target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

impl Default for Spring {
    fn default() -> Self {
        Self::from_response(0.35, 0.85)
    }
}

impl Spring {
    /// A spring that settles over about `response` seconds, with `damping_ratio` 1 for no
    /// overshoot and less for some bounce.
    #[must_use]
    pub fn from_response(response: f32, damping_ratio: f32) -> Self {
        let response = response.max(0.01);
        let stiffness = (TAU / response).powi(2);
        Self {
            stiffness,
            damping: 4. * std::f32::consts::PI * damping_ratio.max(0.) / response,
            mass: 1.,
        }
    }

    #[must_use]
    pub fn damping_ratio(&self) -> f32 {
        self.damping / (2. * (self.stiffness * self.mass).sqrt())
    }
}

/// Where a spring-driven value is and how fast it moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

const SUBSTEP: f32 = 1. / 240.;

impl SpringState {
    #[must_use]
    pub fn new(value: f32, target: f32) -> Self {
        Self {
            value,
            velocity: 0.,
            target,
        }
    }

    /// Advances `dt` seconds, in small semi-implicit Euler steps so large frames stay stable.
    ///
    /// A `dt` outside 4 to 17.5 ms counts as one 60 Hz frame, so a hitch does not jump ahead.
    pub fn step(&mut self, spring: &Spring, dt: f32) {
        let mut left = frame_dt(dt);
        let mass = spring.mass.max(f32::EPSILON);
        while left > 0. {
            let h = left.min(SUBSTEP);
            let force =
                -spring.stiffness * (self.value - self.target) - spring.damping * self.velocity;
            self.velocity += force / mass * h;
            self.value += self.velocity * h;
            left -= h;
        }
    }

    /// Whether the value has come to rest on its target, within `tolerance`.
    #[must_use]
    pub fn is_settled(&self, tolerance: f32) -> bool {
        (self.value - self.target).abs() <= tolerance && self.velocity.abs() <= tolerance
    }

    /// Jumps to the target and stops.
    pub fn snap(&mut self) {
        self.value = self.target;
        self.velocity = 0.;
    }
}
