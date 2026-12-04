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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use loom_core::names;

    use super::{MediaState, format_timestamp, media};

    #[test]
    fn timestamps_grow_an_hour_field_when_needed() {
        assert_eq!(format_timestamp(Duration::from_secs(65)), "1:05");
        assert_eq!(format_timestamp(Duration::from_secs(3723)), "1:02:03");
    }

    #[test]
    fn playback_advances_and_stops_at_the_end() {
        let mut state = MediaState {
            duration: Duration::from_secs(10),
            playing: true,
            ..MediaState::default()
        };
        state.seek(0.5);
        state.advance(Duration::from_secs(8));
        assert!(!state.playing);
        assert!((state.progress() - 1.).abs() < f32::EPSILON);
        assert_eq!(
            media("a.mp3", &state).props().text(names::LABEL),
            Some("0:10 of 0:10")
        );
        assert!(MediaState::default().progress().abs() < f32::EPSILON);
    }
}
