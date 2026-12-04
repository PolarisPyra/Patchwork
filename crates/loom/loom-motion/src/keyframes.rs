use crate::animation::{Easing, lerp};

/// Why keyframes were turned down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyframeError {
    Empty,
    /// An offset lies outside 0 to 1 or is not a number.
    OutOfRange,
    /// Offsets do not rise from one frame to the next.
    Unordered,
}

impl std::fmt::Display for KeyframeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "no keyframes",
            Self::OutOfRange => "keyframe offset outside 0..=1",
            Self::Unordered => "keyframe offsets out of order",
        })
    }
}

impl std::error::Error for KeyframeError {}

/// A value at one point of an animation, eased into from the frame before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    pub offset: f32,
    pub value: f32,
    pub easing: Easing,
}

impl Keyframe {
    #[must_use]
    pub fn new(offset: f32, value: f32) -> Self {
        Self {
            offset,
            value,
            easing: Easing::Linear,
        }
    }

    #[must_use]
    pub fn eased(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self
    }
}

/// Values set at points along an animation, with what lies between filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyframes {
    frames: Vec<Keyframe>,
}

impl Keyframes {
    /// # Errors
    ///
    /// Fails when there are no frames, an offset is outside 0 to 1, or offsets do not rise.
    pub fn new(frames: Vec<Keyframe>) -> Result<Self, KeyframeError> {
        if frames.is_empty() {
            return Err(KeyframeError::Empty);
        }
        if frames.iter().any(|f| !(0. ..=1.).contains(&f.offset)) {
            return Err(KeyframeError::OutOfRange);
        }
        if frames
            .windows(2)
            .any(|pair| pair[1].offset < pair[0].offset)
        {
            return Err(KeyframeError::Unordered);
        }
        Ok(Self { frames })
    }

    #[must_use]
    pub fn frames(&self) -> &[Keyframe] {
        &self.frames
    }

    /// The value at `progress`, held flat before the first frame and after the last.
    #[must_use]
    pub fn sample(&self, progress: f32) -> f32 {
        let progress = progress.clamp(0., 1.);
        let next = self.frames.partition_point(|f| f.offset <= progress);
        let (Some(before), Some(after)) = (
            next.checked_sub(1).and_then(|i| self.frames.get(i)),
            self.frames.get(next),
        ) else {
            return self
                .frames
                .get(next.saturating_sub(1))
                .map_or(0., |f| f.value);
        };
        let span = after.offset - before.offset;
        let local = if span > 0. {
            (progress - before.offset) / span
        } else {
            1.
        };
        lerp(before.value, after.value, after.easing.apply(local))
    }
}

#[cfg(test)]
mod tests {
    use super::{Keyframe, KeyframeError, Keyframes};
    use crate::animation::Easing;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn samples_between_frames_and_holds_at_the_ends() {
        let Ok(frames) = Keyframes::new(vec![
            Keyframe::new(0.2, 0.),
            Keyframe::new(0.6, 1.),
            Keyframe::new(1., 0.).eased(Easing::EaseIn),
        ]) else {
            panic!("rejected good keyframes");
        };
        assert!(near(frames.sample(0.), 0.));
        assert!(near(frames.sample(0.4), 0.5));
        assert!(near(frames.sample(0.6), 1.));
        assert!(near(frames.sample(0.8), 0.875));
        assert!(near(frames.sample(2.), 0.));
        assert_eq!(frames.frames().len(), 3);
    }

    #[test]
    fn bad_frames_are_turned_down() {
        assert_eq!(Keyframes::new(Vec::new()), Err(KeyframeError::Empty));
        assert_eq!(
            Keyframes::new(vec![Keyframe::new(1.5, 0.)]),
            Err(KeyframeError::OutOfRange)
        );
        assert_eq!(
            Keyframes::new(vec![Keyframe::new(0.5, 0.), Keyframe::new(0.1, 0.)]),
            Err(KeyframeError::Unordered)
        );
        let Ok(single) = Keyframes::new(vec![Keyframe::new(0.5, 7.)]) else {
            panic!("rejected one keyframe");
        };
        assert!(near(single.sample(0.), 7.) && near(single.sample(1.), 7.));
    }
}
