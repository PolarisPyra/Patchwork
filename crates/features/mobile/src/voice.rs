//! The phone's microphone and file picker, as the chat's composer uses them.
//!
//! The app hands its phone to [`set_phone`] and passes on what the phone reports with [`hear`]
//! and [`picked`]. Speech goes through gpui-kit's [`SpeechState`]: the phone's recognizer is a
//! [`SpeechRecognizer`], and the loudness it reports becomes the audio a [`SpeechState`] measures
//! its levels from, since the phone keeps the microphone's sound to itself.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;
use std::time::Duration;

use gpui::component::speech::{
    AudioFormat, AudioInput, AudioSink, RecognitionSession, SpeechError, SpeechRecognizer,
    SpeechSink, SpeechState,
};
use gpui::{App, Context, Global, Subscription, WeakEntity};

use crate::chat::ChatScreen;

/// How long a stop waits for the phone's final phrase.
const STOP_WAIT: Duration = Duration::from_secs(4);
/// How much sound one loudness report stands for: one of gpui-kit's levels.
const REPORT_SAMPLES: usize = 1280;
/// The quietest the phone reports a voice, in its decibels.
const QUIET_DB: f32 = -2.;
/// The loudest the phone reports a voice, in its decibels.
const LOUD_DB: f32 = 10.;
/// Android's error when nothing was said, and when nothing was heard in time.
const NO_MATCH: i32 = 7;
/// See [`NO_MATCH`].
const SPEECH_TIMEOUT: i32 = 6;
/// The app's error when the phone has no speech recognizer.
const NO_RECOGNIZER: i32 = -1;
/// The app's error when the person refused the microphone.
const REFUSED: i32 = -2;

/// What the phone can do for the composer.
pub trait Phone: 'static {
    /// Opens the system's file picker; each file picked comes back through [`picked`].
    fn pick_files(&self);
    /// Starts listening for one phrase; what is heard comes back through [`hear`].
    fn listen(&self);
    /// Stops listening; the phrase heard so far comes back as the final one.
    fn stop_listening(&self);
    /// Stops listening and drops what was heard.
    fn cancel_listening(&self);
}

/// What the phone's speech recognizer reported.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// It is listening.
    Ready,
    /// The words heard so far in the phrase being spoken.
    Partial(String),
    /// The whole phrase, once the person stopped.
    Final(String),
    /// How loud the voice is, in Android's decibels, about -2 to 10.
    Level(f32),
    /// It stopped without a phrase, with Android's error code, or -1 for no recognizer and -2
    /// for a refused microphone.
    Error(i32),
}

/// The phone, and where its reports go.
#[derive(Default)]
struct Ears {
    phone: Option<Rc<dyn Phone>>,
    speech: Option<SpeechSink>,
    audio: Option<AudioSink>,
    /// The chat that asked for files.
    picker: Option<WeakEntity<ChatScreen>>,
}

impl Global for Ears {}

/// Gives the composer the phone's microphone and file picker. Without it the composer has
/// neither, as on a desktop.
pub fn set_phone(phone: impl Phone, cx: &mut App) {
    cx.default_global::<Ears>().phone = Some(Rc::new(phone));
}

fn phone(cx: &App) -> Option<Rc<dyn Phone>> {
    cx.try_global::<Ears>().and_then(|ears| ears.phone.clone())
}

/// Whether the composer can listen and pick files.
pub(crate) fn has_phone(cx: &App) -> bool {
    phone(cx).is_some()
}

/// Opens the phone's file picker for `chat`, which gets each file picked.
pub(crate) fn pick_files(chat: WeakEntity<ChatScreen>, cx: &mut App) {
    let Some(phone) = phone(cx) else {
        return;
    };
    cx.default_global::<Ears>().picker = Some(chat);
    phone.pick_files();
}

/// Hands a file the person picked to the chat that asked for it. `data` is None when the phone
/// could not read it whole.
pub fn picked(name: String, data: Option<Vec<u8>>, cx: &mut App) {
    let Some(chat) = cx.try_global::<Ears>().and_then(|ears| ears.picker.clone()) else {
        return;
    };
    // The chat may have closed since; then the file has nowhere to go.
    let _ = chat.update(cx, |chat, cx| chat.attach(name, data, cx));
}

/// Passes on what the phone's recognizer reported to the speech session listening.
pub fn hear(heard: Heard, cx: &mut App) {
    let Some(ears) = cx.try_global::<Ears>() else {
        return;
    };
    let (speech, audio) = (ears.speech.clone(), ears.audio.clone());
    match heard {
        Heard::Level(db) => {
            if let Some(audio) = audio {
                audio.push(tone(level_of(db)), cx);
            }
        }
        heard => {
            if let Some(speech) = speech {
                report(&speech, heard, cx);
            }
        }
    }
}

fn report(speech: &SpeechSink, heard: Heard, cx: &mut App) {
    match heard {
        Heard::Ready => speech.ready(cx),
        Heard::Partial(text) => speech.hypothesis(text, cx),
        Heard::Final(text) => {
            speech.phrase(text, cx);
            speech.finish(cx);
        }
        // Silence ends the phrase with nothing said, which is not a failure.
        Heard::Error(NO_MATCH | SPEECH_TIMEOUT) => speech.finish(cx),
        Heard::Error(code) => speech.error(error_of(code), cx),
        Heard::Level(_) => {}
    }
}

/// The error a code the phone reported stands for.
fn error_of(code: i32) -> SpeechError {
    match code {
        NO_RECOGNIZER => SpeechError::Unsupported,
        REFUSED => SpeechError::PermissionDenied,
        code => SpeechError::recognizer(std::io::Error::other(format!(
            "the phone's speech recognizer failed with error {code}"
        ))),
    }
}

/// How loud `db`, as the phone reports it, is, from 0 for quiet to 1 for a raised voice.
fn level_of(db: f32) -> f32 {
    ((db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0., 1.)
}

/// Sound that gpui-kit's level meter reads as `level`: it maps -50 to 0 dBFS onto 0 to 1.
fn tone(level: f32) -> Vec<i16> {
    let rms = 10_f32.powf((50. * level - 50.) / 20.);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "rms is at most 1, so it fits"
    )]
    let peak = (rms * f32::from(i16::MAX)) as i16;
    (0..REPORT_SAMPLES)
        .map(|i| if i % 2 == 0 { peak } else { -peak })
        .collect()
}

/// A speech state that listens through the phone, for `SpeechState::new` in a `cx.new`.
pub(crate) fn speech_state(cx: &mut Context<'_, SpeechState>) -> SpeechState {
    let state = SpeechState::new(cx)
        .system_fallback(false)
        .stop_timeout(STOP_WAIT);
    match phone(cx) {
        Some(phone) => state
            .recognizer(PhoneRecognizer(phone))
            .input(PhoneLoudness),
        None => state,
    }
}

/// The phone's speech recognizer.
struct PhoneRecognizer(Rc<dyn Phone>);

impl SpeechRecognizer for PhoneRecognizer {
    fn start(
        &self,
        sink: SpeechSink,
        cx: &mut App,
    ) -> Result<Box<dyn RecognitionSession>, SpeechError> {
        cx.default_global::<Ears>().speech = Some(sink);
        self.0.listen();
        Ok(Box::new(Listening(Rc::clone(&self.0))))
    }
}

/// One phrase the phone listens for. The phone hears for itself, so the audio pushed is only
/// for the levels.
struct Listening(Rc<dyn Phone>);

impl RecognitionSession for Listening {
    fn push_audio(&mut self, _: &[i16], _: &mut App) {}

    fn finish(&mut self, _: &mut App) {
        self.0.stop_listening();
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // A session dropped before its phrase came is cancelled; after it, this does nothing.
        self.0.cancel_listening();
    }
}

/// The voice's loudness as the phone reports it, as sound for gpui-kit's level meter.
struct PhoneLoudness;

impl AudioInput for PhoneLoudness {
    fn start(
        &self,
        _: AudioFormat,
        sink: AudioSink,
        cx: &mut App,
    ) -> Result<Subscription, SpeechError> {
        cx.default_global::<Ears>().audio = Some(sink);
        // The sink ignores reports once its session ends, so nothing needs undoing.
        Ok(Subscription::new(|| {}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phones_decibels_map_onto_levels() {
        assert!(level_of(-10.).abs() < f32::EPSILON);
        assert!((level_of(4.) - 0.5).abs() < 1e-6);
        assert!((level_of(20.) - 1.).abs() < f32::EPSILON);
    }

    #[test]
    fn a_tone_is_as_loud_as_its_level() {
        for level in [0.2_f32, 0.5, 0.9] {
            let samples = tone(level);
            let mean = samples
                .iter()
                .map(|&s| (f64::from(s) / f64::from(i16::MAX)).powi(2))
                .sum::<f64>()
                / samples.len() as f64;
            let db = 20. * mean.sqrt().log10();
            #[expect(clippy::cast_possible_truncation, reason = "a level in 0..=1")]
            let read = ((db + 50.) / 50.) as f32;
            assert!((read - level).abs() < 0.01, "{level} read as {read}");
        }
    }

    #[test]
    fn silence_is_not_a_failure_but_a_refused_microphone_is() {
        assert!(matches!(error_of(REFUSED), SpeechError::PermissionDenied));
        assert!(matches!(error_of(NO_RECOGNIZER), SpeechError::Unsupported));
        assert!(matches!(error_of(3), SpeechError::Recognizer(_)));
    }
}
