// Rust guideline compliant 2026-10-09

pub mod animation;
pub mod drag;
pub mod fling;
pub mod keyframes;
pub mod pager;
pub mod presets;
pub mod reduced_motion;
pub mod scroll;
pub mod sheet;
pub mod spring;
pub mod transition;

/// The shortest frame a stepper takes as it is, in seconds.
const SHORTEST_FRAME: f32 = 0.004;
/// The longest frame a stepper takes as it is, in seconds.
const LONGEST_FRAME: f32 = 0.0175;
/// The frame a stepper takes in place of one outside its bounds, in seconds.
const NOMINAL_FRAME: f32 = 1. / 60.;

/// The frame time `dt`, in seconds, a stepper should advance by.
///
/// A frame shorter than 4 ms or longer than 17.5 ms counts as one nominal 60 Hz frame, so a
/// hitch or a resume moves motion on by one frame instead of jumping it ahead.
#[must_use]
pub fn frame_dt(dt: f32) -> f32 {
    if (SHORTEST_FRAME..=LONGEST_FRAME).contains(&dt) {
        dt
    } else {
        NOMINAL_FRAME
    }
}

/// A cubic ease-out over `x` from 0 to 1: fast at first, gentle as it lands.
fn ease_out(x: f32) -> f32 {
    1. - (1. - x.clamp(0., 1.)).powi(3)
}

/// Cubic bezier `(0.2, 0.0, 0.0, 1.0)`, the standard curve of Claude Android's page transition.
fn standard(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    if x <= 0. || x >= 1. {
        return x;
    }
    let mut t = x;
    for _ in 0..5 {
        let inv = 1. - t;
        let bx = 0.6 * t * inv * inv + t * t * t;
        let dx = 0.6 * (1. - 4. * t + 3. * t * t) + 3. * t * t;
        t = (t - (bx - x) / dx).clamp(0., 1.);
    }
    t * t * (3. - 2. * t)
}

#[cfg(test)]
mod tests {
    use super::frame_dt;

    #[test]
    fn frames_outside_four_to_seventeen_and_a_half_ms_count_as_one_nominal_frame() {
        assert!((frame_dt(0.008) - 0.008).abs() < f32::EPSILON);
        assert!((frame_dt(0.004) - 0.004).abs() < f32::EPSILON);
        assert!((frame_dt(0.0175) - 0.0175).abs() < f32::EPSILON);
        for dt in [0., 0.002, 0.018, 0.2, 5., -1., f32::NAN] {
            assert!((frame_dt(dt) - 1. / 60.).abs() < f32::EPSILON, "{dt}");
        }
    }
}
