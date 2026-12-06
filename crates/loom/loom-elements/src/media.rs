use std::time::Duration;

use loom_core::{Element, ElementKind, names};

/// Where playback stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaState {
    pub position: Duration,
    pub duration: Duration,
    pub playing: bool,
}

impl MediaState {
    /// How far through, from 0 to 1.
    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.duration.is_zero() {
            return 0.;
        }
        (self.position.as_secs_f32() / self.duration.as_secs_f32()).min(1.)
    }

    /// Moves to `fraction` of the way through.
    pub fn seek(&mut self, fraction: f32) {
        self.position = self.duration.mul_f32(fraction.clamp(0., 1.));
    }

    /// Plays on by `elapsed`, stopping at the end.
    pub fn advance(&mut self, elapsed: Duration) {
        if self.playing {
            self.position = (self.position + elapsed).min(self.duration);
            self.playing = self.position < self.duration;
        }
    }
}

/// `m:ss`, or `h:mm:ss` from an hour up.
#[must_use]
pub fn format_timestamp(time: Duration) -> String {
    let total = time.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[must_use]
pub fn media(src: &str, state: &MediaState) -> Element {
    Element::new(ElementKind::Media)
        .with_prop(names::SRC, src)
        .with_prop("playing", state.playing)
        .with_prop("progress", state.progress())
        .with_prop(
            names::LABEL,
            format!(
                "{} of {}",
                format_timestamp(state.position),
                format_timestamp(state.duration)
            ),
        )
}
