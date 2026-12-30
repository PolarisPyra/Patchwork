//! The short sounds a live voice conversation makes as it starts, ends, drops or needs a hand.
//!
//! Each one is a few soft bell notes made from sine waves when it plays, so no sound files ship.

// Rust guideline compliant 2026-10-09

use std::f32::consts::TAU;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use patchwork_client::local::core::settings::VoiceSettings;
use rodio::{Player, buffer::SamplesBuffer};

/// How many samples a second the sounds are made at.
const RATE: u32 = 48_000;
/// How loud one note is at its start, before the volume set in Settings > Voice.
const PEAK: f32 = 0.2;
/// How long a note takes to swell in, in seconds, so it starts without a click.
const ATTACK: f32 = 0.006;
/// How long after its last note starts a sound keeps ringing, in seconds.
const TAIL: f32 = 0.9;

/// A sound the call makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chime {
    /// The call is ready to listen: two notes going up.
    Start,
    /// The user ended the call: the same two notes going down.
    End,
    /// The call stopped on an error: two low notes going down.
    Lost,
    /// The agent asks for approval, which pauses the call: three bright notes.
    Approval,
}

/// One note of a sound.
struct Note {
    /// Its pitch, in hertz.
    pitch: f32,
    /// When it starts, in seconds from the start of the sound.
    at: f32,
    /// How fast it fades, in seconds to fall to about a third.
    fade: f32,
}

impl Chime {
    fn notes(self) -> &'static [Note] {
        const D5: f32 = 587.33;
        const A5: f32 = 880.;
        const G5: f32 = 783.99;
        const C6: f32 = 1046.5;
        const A4: f32 = 440.;
        const FS4: f32 = 369.99;
        match self {
            Self::Start => &[
                Note {
                    pitch: D5,
                    at: 0.,
                    fade: 0.16,
                },
                Note {
                    pitch: A5,
                    at: 0.09,
                    fade: 0.22,
                },
            ],
            Self::End => &[
                Note {
                    pitch: A5,
                    at: 0.,
                    fade: 0.16,
                },
                Note {
                    pitch: D5,
                    at: 0.09,
                    fade: 0.22,
                },
            ],
            Self::Lost => &[
                Note {
                    pitch: A4,
                    at: 0.,
                    fade: 0.2,
                },
                Note {
                    pitch: FS4,
                    at: 0.15,
                    fade: 0.3,
                },
            ],
            Self::Approval => &[
                Note {
                    pitch: G5,
                    at: 0.,
                    fade: 0.1,
                },
                Note {
                    pitch: G5,
                    at: 0.11,
                    fade: 0.1,
                },
                Note {
                    pitch: C6,
                    at: 0.22,
                    fade: 0.2,
                },
            ],
        }
    }

    /// The sound as mono samples at `RATE`.
    fn samples(self) -> Vec<f32> {
        let notes = self.notes();
        let length = notes.iter().map(|n| n.at).fold(0., f32::max) + TAIL;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a sound about a second long"
        )]
        let count = (length * RATE as f32) as usize;
        #[expect(
            clippy::cast_precision_loss,
            reason = "sample indices stay far below 2^24"
        )]
        let seconds = |i: usize| i as f32 / RATE as f32;
        (0..count)
            .map(|i| {
                let now = seconds(i);
                notes
                    .iter()
                    .filter(|note| now >= note.at)
                    .map(|note| {
                        let t = now - note.at;
                        let swell = (t / ATTACK).min(1.);
                        let fade = (-t / note.fade).exp();
                        // A bell: the pitch with a little of its octave and twelfth above it.
                        let tone = (TAU * note.pitch * t).sin()
                            + 0.3
                                * (TAU * note.pitch * 2. * t).sin()
                                * (-t / (note.fade * 0.5)).exp()
                            + 0.1
                                * (TAU * note.pitch * 3. * t).sin()
                                * (-t / (note.fade * 0.3)).exp();
                        tone * swell * fade * PEAK / 1.4
                    })
                    .sum::<f32>()
            })
            .collect()
    }

    /// Plays the sound on the speakers picked in `settings`, without waiting for it to end.
    pub(crate) fn play(self, settings: &VoiceSettings) {
        let speakers = settings.speakers.clone();
        let volume = f32::from(settings.volume) / 100.;
        let spawned = thread::Builder::new()
            .name("patchwork-chime".into())
            .spawn(move || {
                let Some(rate) = NonZeroU32::new(RATE) else {
                    return;
                };
                let mut output = match super::engine::speakers(speakers.as_deref()) {
                    Ok(output) => output,
                    Err(error) => {
                        log::debug!("no speakers for the call sound: {error:#}");
                        return;
                    }
                };
                output.log_on_drop(false);
                let player = Player::connect_new(output.mixer());
                player.set_volume(volume);
                player.append(SamplesBuffer::new(NonZeroU16::MIN, rate, self.samples()));
                player.sleep_until_end();
            });
        if let Err(error) = spawned {
            log::debug!("couldn't play the call sound: {error}");
        }
    }

    /// Plays the sound and waits up to `guard` (stopping early when `stop` is set) so speech
    /// recognition does not open while the loud chime attack is still ringing.
    pub(crate) fn play_and_wait(
        self,
        settings: &VoiceSettings,
        stop: &AtomicBool,
        guard: Duration,
    ) {
        self.play(settings);
        let until = Instant::now() + guard;
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(20));
        }
    }
}
