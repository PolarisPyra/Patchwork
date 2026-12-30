use std::collections::{HashMap, VecDeque};
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, Sender},
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use std::time::{Duration, Instant};
use std::thread;

use anyhow::{Context as _, Result, ensure};
use rodio::{
    DeviceSinkBuilder, Player, Source as _,
    buffer::SamplesBuffer,
    microphone::{Microphone, MicrophoneBuilder},
    source::{UniformSourceIterator, AutomaticGainControlSettings, LimitSettings},
};
use patchwork_client::local::core::settings::{
    ReplyVoice, VoiceCadence, VoiceEngine, VoiceGender, VoiceSettings,
};
use sherpa_onnx::{
    GenerationConfig, LinearResampler, OfflineRecognizer, OfflineTts, OnlineRecognizer,
    VoiceActivityDetector,
};
use unicode_segmentation::UnicodeSegmentation as _;

const RATE: u32 = 48_000;
pub(crate) const FRAME: Duration = Duration::from_millis(50);
/// The loudest sample, on a scale of 32768, that still counts as a silent microphone.
const SILENCE: f32 = 3.;
/// How many listening frames of pure silence pass before the user is told to check the microphone.
const SILENT_FRAMES: u32 = 60;
/// How loud the user has to be, from 0 to 1, to count as talking over the agent.
const DUCK_AT: f32 = 0.35;
/// How loud the agent's echo can be at the microphone, against its recent peak playback level.
const ECHO: f32 = 0.85;
/// How many 50ms playback frames (300ms) of speaker output to peak-hold for acoustic echo delay.
const ECHO_WINDOW_FRAMES: usize = 6;
/// How much recent microphone PCM (1 second at 48kHz) to retain during playback for barge-in.
const BARGE_IN_PREROLL_SAMPLES: usize = RATE as usize;
/// Maximum retained utterance length (60 seconds at 16kHz) for retry decoding on ASR failure.
const MAX_RETRY_SAMPLES_16K: usize = 60 * 16_000;
/// Minimum retained 16kHz samples (0.25s) worth retrying when ASR returns empty.
const MIN_RETRY_SAMPLES_16K: usize = 4_000;
/// How long to wait after triggering the call start chime before opening ASR.
const START_CHIME_GUARD: Duration = Duration::from_millis(380);
/// Brief pause between microphone reopen attempts while a Bluetooth route settles.
const MIC_RETRY_WAIT: Duration = Duration::from_millis(250);
/// The share of its volume the agent keeps while the user talks over it.
const DUCKED: f32 = 0.25;
/// How long the agent stays quiet after the user last talked over it.
const DUCK_HOLD: Duration = Duration::from_millis(700);
/// How much of the way to its new volume the agent moves each frame.
const DUCK_EASE: f32 = 0.4;
/// How long the user talks over the agent before it stops for them.
const TALK_OVER: Duration = Duration::from_millis(650);
/// The steps and their length that a cut-short reply fades out over.
const FADE_STEPS: u16 = 4;
const FADE_STEP: Duration = Duration::from_millis(40);

/// One chunk of prose sent to speech synthesis, tagged when it is a brief status aside.
pub(crate) struct SpokenChunk {
    pub(crate) text: String,
    pub(crate) aside: bool,
}

impl SpokenChunk {
    pub(crate) fn reply(text: String) -> Self {
        Self { text, aside: false }
    }

    pub(crate) fn aside(text: String) -> Self {
        Self { text, aside: true }
    }
}

type Speech = (String, (NonZeroU32, Vec<f32>));

struct Cue {
    caption: Option<String>,
    levels: Vec<f32>,
    length: Duration,
    timeout: Duration,
}

/// What one turn of listening ended with.
enum Heard {
    /// The words said, once the speaker paused or asked to send.
    Said(String),
    /// Another microphone was picked, to listen on from now.
    Reopen,
    /// A message was typed and sent instead, so the next thing is its reply.
    Typed,
    /// The session was stopped.
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Starting,
    Downloading,
    Preparing,
    Listening,
    Muted,
    Waiting,
    Synthesizing,
    Speaking,
}

pub(crate) enum Event {
    Status(Phase),
    Level(f32),
    Caption(String),
    Transcript(String),
    Speaking(String),
    /// How far through the phrase last named by `Speaking` playback is, from 0 to 1.
    Progress(f32),
    /// The reply being spoken was cut short, so the rest of it is not wanted.
    CutShort,
    /// Whether the microphone has given nothing but silence for a while, as when it is unplugged.
    Silent(bool),
    /// A non-fatal notice to surface during an active voice session (e.g., mic fallback).
    Notice(String),
    Error(String),
}

/// What one frame of `audio`'s events carried: what to show and whether playback ended.
pub(crate) struct FrameEvents {
    pub(crate) status: Option<String>,
    pub(crate) level: Option<f32>,
    pub(crate) heard: Option<String>,
    /// `Some(Some(error))` when playback failed, `Some(None)` when it disconnected.
    #[expect(
        clippy::option_option,
        reason = "the outer None is still running; Some(None) is a disconnect with no error"
    )]
    pub(crate) done: Option<Option<String>>,
}

/// Drains the events `audio` sent since the last frame, folding captions into `phase`.
pub(crate) fn drain(audio: &Audio, phase: &mut String) -> FrameEvents {
    let mut status = None;
    let mut level = None;
    let mut heard = None;
    let done = loop {
        match audio.events.try_recv() {
            Ok(Event::Status(next)) => {
                next.label().clone_into(phase);
                status = Some(phase.clone());
            }
            Ok(Event::Caption(text)) if !phase.is_empty() => {
                status = Some(format!("{phase} {text}"));
            }
            Ok(Event::Speaking(_)) => status = Some("Playing".to_owned()),
            Ok(Event::Level(next)) => level = Some(next),
            Ok(Event::Transcript(text)) => heard = Some(text),
            Ok(Event::Error(error)) => break Some(Some(error)),
            Ok(_) => {}
            Err(mpsc::TryRecvError::Empty) => break None,
            Err(mpsc::TryRecvError::Disconnected) => break Some(None),
        }
    };
    FrameEvents {
        status,
        level,
        heard,
        done,
    }
}

/// The microphone a session listens on, which can be changed while it runs.
#[derive(Clone)]
pub(crate) struct MicChoice {
    name: Arc<Mutex<Option<String>>>,
    changed: Arc<AtomicBool>,
}

impl MicChoice {
    fn new(name: Option<String>) -> Self {
        Self {
            name: Arc::new(Mutex::new(name)),
            changed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Listens on `name`, or the system default when `None`, from the next audio frame.
    pub fn pick(&self, name: Option<String>) {
        *self
            .name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = name;
        self.changed.store(true, Ordering::Relaxed);
    }

    fn name(&self) -> Option<String> {
        self.name
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

pub(crate) struct Audio {
    pub events: Receiver<Event>,
    pub replies: Sender<Option<SpokenChunk>>,
    pub skip: Arc<AtomicBool>,
    pub muted: Arc<AtomicBool>,
    /// Whether the microphone is held down to talk, which keeps a pause from ending the turn.
    /// Letting go sends what was said at once.
    pub holding: Arc<AtomicBool>,
    /// Set when the user typed and sent a message during a call; listening stops for its reply.
    pub typed: Arc<AtomicBool>,
    pub live_level: Arc<AtomicU32>,
    pub mic: MicChoice,
    stop: Arc<AtomicBool>,
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(crate) enum Job {
    Install(Vec<super::models::Pack>),
    Test,
    Read(String),
    Typed,
    Conversation,
    /// Dictation into the draft, in the language with this Whisper code.
    Dictate(String),
}

impl Audio {
    pub fn start(job: Job, settings: VoiceSettings) -> Result<Self> {
        let (tx, events) = mpsc::channel();
        let (replies, mut rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let skip = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(
            matches!(job, Job::Conversation) && settings.hold_to_record,
        ));
        let holding = Arc::new(AtomicBool::new(false));
        let typed = Arc::new(AtomicBool::new(false));
        let live_level = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let mic = MicChoice::new(settings.microphone.clone());
        let worker = Worker {
            mic: mic.clone(),
            settings,
            tx,
            stop: Arc::clone(&stop),
            skip: Arc::clone(&skip),
            muted: Arc::clone(&muted),
            holding: Arc::clone(&holding),
            typed: Arc::clone(&typed),
            live_level: Arc::clone(&live_level),
        };
        thread::Builder::new()
            .name("patchwork-voice".into())
            .spawn(move || {
                let outcome = match job {
                    Job::Install(packs) => packs
                        .into_iter()
                        .try_for_each(|pack| pack.install(&worker.stop, &worker.tx)),
                    Job::Read(text) => worker.run(&mut rx, Some(&text)),
                    Job::Typed => Speaker::load(&worker).and_then(|mut voice| {
                        worker.tx.send(Event::Status(Phase::Waiting))?;
                        worker.read_reply(&mut voice, &mut rx, None).map(|_| ())
                    }),
                    Job::Conversation => worker.run(&mut rx, None),
                    Job::Test => worker.transcribe(None),
                    Job::Dictate(language) => worker.transcribe(Some(&language)),
                };
                if let Err(error) = outcome {
                    log::warn!("voice failed: {error:#}");
                    let _ = worker.tx.send(Event::Error(error.to_string()));
                }
            })?;
        Ok(Self {
            events,
            replies,
            skip,
            muted,
            holding,
            typed,
            live_level,
            mic,
            stop,
        })
    }
}

struct Worker {
    settings: VoiceSettings,
    mic: MicChoice,
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
    skip: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    holding: Arc<AtomicBool>,
    typed: Arc<AtomicBool>,
    live_level: Arc<AtomicU32>,
}

impl Worker {
    fn publish_level(&self, value: f32) {
        self.live_level
            .store(value.clamp(0., 1.).to_bits(), Ordering::Relaxed);
    }
}

fn level(samples: &[f32]) -> f32 {
    let power = samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32;
    (power.sqrt() * 9.).min(1.)
}

fn device_name(device: &rodio::Device) -> Option<String> {
    use rodio::DeviceTrait as _;
    let description = device.description().ok()?;
    description
        .driver()
        .is_none_or(|driver| driver != "null")
        .then(|| description.name().to_owned())
}

pub(super) fn speakers(name: Option<&str>) -> Result<rodio::stream::MixerDeviceSink> {
    use rodio::cpal::traits::HostTrait as _;
    let chosen = name.and_then(|name| {
        rodio::cpal::default_host()
            .output_devices()
            .ok()?
            .find(|device| device_name(device).as_deref() == Some(name))
    });
    match chosen {
        Some(device) => DeviceSinkBuilder::from_device(device)
            .and_then(DeviceSinkBuilder::open_stream)
            .context(
                "The speakers picked in Settings > Voice aren't available. Pick others there.",
            ),
        None => DeviceSinkBuilder::open_default_sink()
            .context("No speakers found. Connect speakers or headphones and try again."),
    }
}

/// Opens the microphone called `name`, or the system's default one.
fn open_microphone(name: Option<&str>) -> Result<Microphone> {
    if let Some(name) = name
        && let Some(sources) = server_sources()
    {
        let source = sources
            .into_iter()
            .find(|source| source.label == name)
            .context("The microphone picked in Settings > Voice isn't connected. Pick another one there.")?;
        return open_on_source(&source.id);
    }
    let builder = MicrophoneBuilder::new();
    let chosen = name.and_then(|name| {
        rodio::microphone::available_inputs()
            .ok()?
            .into_iter()
            .find(|input| input.to_string() == name)
    });
    match chosen {
        Some(device) => builder.device(device).context(
            "The microphone picked in Settings > Voice isn't available. Pick another one there.",
        )?,
        None => builder
            .default_device()
            .context("No microphone found. Plug one in and try again.")?,
    }
    .default_config()
    .context("This microphone can't be used. Pick another one in Settings > Voice.")?
    .open_stream()
    .context("Patchwork can't hear your microphone. Check that it's on and allowed in your system settings.")
}

/// A microphone the sound server knows by `id` and shows as `label`.
struct ServerSource {
    id: String,
    label: String,
}

/// Runs `pactl` with `args` and reads its JSON output, or `None` when no sound server
/// answers it.
fn pactl(args: &[&str]) -> Option<Vec<serde_json::Value>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let out = patchwork_services::platform::command("pactl")
        .args(["-f", "json"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// The microphones the sound server offers, without the monitors that echo each speaker.
///
/// ALSA alone lists every plugin and card profile; the sound server lists only what can be
/// recorded from, by the names the system's sound settings use.
fn server_sources() -> Option<Vec<ServerSource>> {
    let sources = pactl(&["list", "sources"])?;
    Some(
        sources
            .iter()
            .filter(|source| source["properties"]["device.class"] != "monitor")
            .filter_map(|source| {
                let id = source["name"].as_str()?;
                (!id.ends_with(".monitor")).then(|| ServerSource {
                    id: id.to_owned(),
                    label: source["description"].as_str().unwrap_or(id).to_owned(),
                })
            })
            .collect(),
    )
}

/// The sound server's numbers for the recording streams this process has open.
///
/// A stream opened through ALSA doesn't carry the process id itself; the client it belongs to does.
fn own_streams() -> Vec<u64> {
    let pid = std::process::id().to_string();
    let clients: Vec<String> = pactl(&["list", "clients"])
        .unwrap_or_default()
        .iter()
        .filter(|client| {
            client["properties"]["application.process.id"].as_str() == Some(pid.as_str())
        })
        .filter_map(|client| client["index"].as_u64())
        .map(|index| index.to_string())
        .collect();
    pactl(&["list", "source-outputs"])
        .unwrap_or_default()
        .iter()
        .filter(|stream| {
            let client = &stream["client"];
            let client = client
                .as_str()
                .map(str::to_owned)
                .or_else(|| client.as_u64().map(|c| c.to_string()));
            client.is_some_and(|client| clients.contains(&client))
        })
        .filter_map(|stream| stream["index"].as_u64())
        .collect()
}

/// Opens the default microphone, then has the sound server move that stream onto `source`.
///
/// ALSA reaches the sound server only through its default device, so this is how a recording
/// gets a microphone other than the system's default.
fn open_on_source(source: &str) -> Result<Microphone> {
    /// One stream opens at a time, so each knows which new stream is its own.
    static OPENING: Mutex<()> = Mutex::new(());
    let _one = OPENING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let before = own_streams();
    let microphone = open_microphone(None)?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let fresh: Vec<u64> = own_streams()
            .into_iter()
            .filter(|stream| !before.contains(stream))
            .collect();
        if !fresh.is_empty() {
            for stream in fresh {
                let moved = patchwork_services::platform::command("pactl")
                    .args(["move-source-output", &stream.to_string(), source])
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success());
                ensure!(
                    moved,
                    "Patchwork couldn't switch to that microphone. Pick another one."
                );
            }
            return Ok(microphone);
        }
        ensure!(
            Instant::now() < deadline,
            "Patchwork couldn't switch to that microphone. Pick another one."
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// The names of the microphones that can be picked, sorted.
fn microphone_names() -> Vec<String> {
    let mut names: Vec<String> = match server_sources() {
        Some(sources) => sources.into_iter().map(|source| source.label).collect(),
        None => rodio::microphone::available_inputs()
            .map(|inputs| inputs.iter().map(ToString::to_string).collect())
            .unwrap_or_default(),
    };
    names.sort();
    names.dedup();
    names
}

/// How long the meter keeps listening after its level was last asked for.
const METER_IDLE: Duration = Duration::from_secs(1);

/// A microphone listened to only to show how loud it is.
struct Meter {
    name: Option<String>,
    level: Arc<AtomicU32>,
    asked: Arc<Mutex<Instant>>,
    done: Arc<AtomicBool>,
}

static METER: Mutex<Option<Meter>> = Mutex::new(None);

/// The loudness of the microphone called `name` right now, from 0 to 1.
///
/// The first call starts listening on a background thread, which stops by itself once the level
/// goes unasked for a second, so a menu can call this on every frame it shows a meter.
pub(crate) fn input_level(name: Option<&str>) -> f32 {
    let mut meter = METER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let stale = meter
        .as_ref()
        .is_none_or(|m| m.done.load(Ordering::Relaxed) || m.name.as_deref() != name);
    if stale {
        if let Some(old) = meter.take() {
            old.done.store(true, Ordering::Relaxed);
        }
        let fresh = Meter {
            name: name.map(str::to_owned),
            level: Arc::new(AtomicU32::new(0)),
            asked: Arc::new(Mutex::new(Instant::now())),
            done: Arc::new(AtomicBool::new(false)),
        };
        let (level, asked, done) = (
            Arc::clone(&fresh.level),
            Arc::clone(&fresh.asked),
            Arc::clone(&fresh.done),
        );
        let name = fresh.name.clone();
        let started = thread::Builder::new()
            .name("voice-meter".into())
            .spawn(move || {
                run_meter(name.as_deref(), &level, &asked, &done);
                done.store(true, Ordering::Relaxed);
            });
        if started.is_err() {
            return 0.;
        }
        *meter = Some(fresh);
    }
    let Some(meter) = meter.as_ref() else {
        return 0.;
    };
    *meter
        .asked
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
    f32::from_bits(meter.level.load(Ordering::Relaxed))
}

fn run_meter(name: Option<&str>, level: &AtomicU32, asked: &Mutex<Instant>, done: &AtomicBool) {
    let (Ok(mic), Some(rate)) = (open_microphone(name), NonZeroU32::new(RATE)) else {
        return;
    };
    let mut mic = UniformSourceIterator::new(mic, NonZeroU16::MIN, rate);
    let mut samples = vec![0.; RATE as usize / 40];
    let mut shown = 0.;
    loop {
        let idle = asked.lock().map_or(true, |at| at.elapsed() > METER_IDLE);
        if idle || done.load(Ordering::Relaxed) {
            return;
        }
        for sample in &mut samples {
            let Some(next) = mic.next() else {
                return;
            };
            *sample = next;
        }
        let now = self::level(&samples);
        // Rise at once, fall back gently, as a level meter does.
        shown = if now > shown {
            now
        } else {
            shown * 0.8 + now * 0.2
        };
        level.store(f32::to_bits(shown), Ordering::Relaxed);
    }
}

/// How old the list of microphones may get before it is looked up again.
const INPUTS_FRESH: Duration = Duration::from_secs(3);

/// The microphones last found, and when the lookup started.
static INPUTS: Mutex<(Option<Instant>, Vec<String>)> = Mutex::new((None, Vec::new()));

/// The names of the connected microphones, as last found.
///
/// Asking the system can take a moment, so the list is looked up again on a background thread
/// once it is a few seconds old, and this returns at once with what is known.
pub(crate) fn inputs() -> Vec<String> {
    let mut known = INPUTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if known.0.is_none_or(|at| at.elapsed() > INPUTS_FRESH) {
        known.0 = Some(Instant::now());
        let _ = thread::Builder::new()
            .name("voice-inputs".into())
            .spawn(|| {
                let found = microphone_names();
                INPUTS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .1 = found;
            });
    }
    known.1.clone()
}

/// Looks the microphones up once, ahead of the menu that shows them.
///
/// Unlike [`inputs`], this does not look them up again as the list ages, so a composer that
/// draws it on every frame starts no lookups; the open menu keeps the list fresh itself.
pub(crate) fn prefetch_inputs() {
    let never = INPUTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .0
        .is_none();
    if never {
        drop(inputs());
    }
}

/// Returns the most recently cached microphone names without starting a background lookup.
pub(crate) fn inputs_snapshot() -> Vec<String> {
    INPUTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .1
        .clone()
}

pub(crate) fn devices() -> (Vec<String>, Vec<String>) {
    use rodio::cpal::traits::HostTrait as _;
    let tidy = |mut names: Vec<String>| {
        names.sort();
        names.dedup();
        names
    };
    let outputs = rodio::cpal::default_host()
        .output_devices()
        .map(|devices| devices.filter_map(|d| device_name(&d)).collect())
        .unwrap_or_default();
    let inputs = microphone_names();
    let mut cached = INPUTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cached.0 = Some(Instant::now());
    cached.1.clone_from(&inputs);
    drop(cached);
    (inputs, tidy(outputs))
}

/// Clause break used only for the very first spoken chunk so playback starts quickly.
pub(super) fn phrase_break(text: &str) -> Option<usize> {
    let mut space = None;
    for (n, (i, ch)) in text.char_indices().enumerate() {
        if n >= 180 {
            return Some(space.unwrap_or(i));
        }
        if ch.is_whitespace() {
            if n >= 48 && text[..i].ends_with([',', ';', ':']) {
                return Some(i);
            }
            if n >= 90 {
                space = Some(i);
            }
        }
    }
    None
}

/// Fallback split for unusually long single sentences (> 260 chars) once speech is underway.
pub(super) fn long_phrase_break(text: &str) -> Option<usize> {
    let mut clause = None;
    let mut space = None;
    for (n, (i, ch)) in text.char_indices().enumerate() {
        if n >= 260 {
            return Some(clause.or(space).unwrap_or(i));
        }
        if ch.is_whitespace() {
            if n >= 110 && text[..i].ends_with([',', ';', ':']) {
                clause = Some(i);
            }
            if n >= 160 {
                space = Some(i);
            }
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BreakKind {
    Clause,
    Sentence,
    Paragraph,
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PhraseRole {
    Aside,
    Question,
    Short,
    Closing,
    Normal,
}

struct CadenceProfile {
    base_speed: f32,
    clause_pause_ms: u32,
    sentence_pause_ms: u32,
    paragraph_pause_ms: u32,
    variance: f32,
    silence_scale: f32,
    pocket_temperature: f32,
}

impl CadenceProfile {
    fn for_cadence(cadence: VoiceCadence) -> Self {
        match cadence {
            VoiceCadence::Natural => Self {
                base_speed: 0.98,
                clause_pause_ms: 115,
                sentence_pause_ms: 280,
                paragraph_pause_ms: 500,
                variance: 0.025,
                silence_scale: 0.65,
                pocket_temperature: 0.50,
            },
            VoiceCadence::Calm => Self {
                base_speed: 0.92,
                clause_pause_ms: 165,
                sentence_pause_ms: 380,
                paragraph_pause_ms: 660,
                variance: 0.018,
                silence_scale: 0.85,
                pocket_temperature: 0.42,
            },
            VoiceCadence::Crisp => Self {
                base_speed: 1.05,
                clause_pause_ms: 75,
                sentence_pause_ms: 185,
                paragraph_pause_ms: 350,
                variance: 0.015,
                silence_scale: 0.35,
                pocket_temperature: 0.45,
            },
        }
    }

    fn pause_ms(&self, kind: BreakKind) -> u32 {
        match kind {
            BreakKind::Clause => self.clause_pause_ms,
            BreakKind::Sentence => self.sentence_pause_ms,
            BreakKind::Paragraph => self.paragraph_pause_ms,
            BreakKind::End => 0,
        }
    }

    fn speed_for(&self, role: PhraseRole, index: usize, user_speed: f32) -> f32 {
        let role_shift = match role {
            PhraseRole::Aside => 0.05,
            PhraseRole::Question => -0.04,
            PhraseRole::Short => 0.02,
            PhraseRole::Closing => -0.03,
            PhraseRole::Normal => match index % 4 {
                0 => -self.variance,
                1 => self.variance * 0.7,
                2 => 0.0,
                _ => -self.variance * 0.5,
            },
        };
        ((self.base_speed + role_shift) * user_speed).clamp(0.65, 1.55)
    }
}

/// Splits one sentence into sub-phrases only when it exceeds the long-sentence guard.
fn split_long_sentence(mut text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    loop {
        text = text.trim();
        if text.is_empty() {
            break;
        }
        if let Some(end) = long_phrase_break(text) {
            let (head, tail) = text.split_at(end);
            let head = head.trim_end();
            if !head.is_empty() {
                parts.push(head);
            }
            text = tail;
        } else {
            parts.push(text);
            break;
        }
    }
    parts
}

/// Breaks a spoken chunk into phrases paired with their natural pause and pacing role.
fn plan_phrases(chunk: &SpokenChunk) -> Vec<(String, BreakKind, PhraseRole)> {
    let paragraphs: Vec<&str> = chunk
        .text
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let mut out = Vec::new();
    let total_paragraphs = paragraphs.len();
    for (p_idx, paragraph) in paragraphs.into_iter().enumerate() {
        let raw_sentences: Vec<&str> = paragraph
            .unicode_sentences()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        // Merge a very short opening sentence (like "Hi, this is Patchwork." or "Sure.") with the
        // following sentence so neural TTS has enough context for natural continuous prosody.
        let mut sentences: Vec<String> = Vec::with_capacity(raw_sentences.len());
        let mut idx = 0;
        while idx < raw_sentences.len() {
            let current = raw_sentences[idx];
            if idx == 0
                && current.chars().count() < 45
                && let Some(&next) = raw_sentences.get(1)
                && current.chars().count() + 1 + next.chars().count() <= 180
            {
                sentences.push(format!("{current} {next}"));
                idx = 2;
            } else {
                sentences.push(current.to_owned());
                idx += 1;
            }
        }
        let total_sentences = sentences.len();
        for (s_idx, sentence) in sentences.iter().enumerate() {
            let parts = split_long_sentence(sentence);
            let total_parts = parts.len();
            for (part_idx, part) in parts.into_iter().enumerate() {
                let is_last_part = part_idx + 1 == total_parts;
                let is_last_sentence = s_idx + 1 == total_sentences;
                let is_last_paragraph = p_idx + 1 == total_paragraphs;
                let pause = if !is_last_part {
                    BreakKind::Clause
                } else if !is_last_sentence {
                    BreakKind::Sentence
                } else if !is_last_paragraph {
                    BreakKind::Paragraph
                } else {
                    BreakKind::Sentence
                };
                let role = if chunk.aside {
                    PhraseRole::Aside
                } else if part.ends_with('?') {
                    PhraseRole::Question
                } else if is_last_part
                    && is_last_sentence
                    && is_last_paragraph
                    && (total_sentences > 1 || total_paragraphs > 1)
                {
                    PhraseRole::Closing
                } else if part.chars().count() < 35 {
                    PhraseRole::Short
                } else {
                    PhraseRole::Normal
                };
                out.push((part.to_owned(), pause, role));
            }
        }
    }
    if let Some((_, pause, _)) = out.last_mut()
        && chunk.aside
    {
        *pause = BreakKind::End;
    }
    out
}

/// Trims uneven leading/trailing silence, smooths chunk edges with short fade ramps, and appends
/// the requested pause silence so back-to-back phrases sound continuous instead of choppy.
fn shape_audio(samples: Vec<f32>, rate: NonZeroU32, pause_ms: u32) -> Vec<f32> {
    if samples.is_empty() {
        return samples;
    }
    let sr = rate.get() as usize;
    let threshold = 0.004_f32;
    let first = samples.iter().position(|s| s.abs() >= threshold);
    let last = samples.iter().rposition(|s| s.abs() >= threshold);
    let mut trimmed = match (first, last) {
        (Some(start), Some(end)) if start <= end => {
            let lead = (sr * 18) / 1000;
            let tail = (sr * 28) / 1000;
            let from = start.saturating_sub(lead);
            let to = (end + 1 + tail).min(samples.len());
            samples[from..to].to_vec()
        }
        _ => samples,
    };
    let fade_in = ((sr * 12) / 1000).min(trimmed.len() / 2);
    for (i, sample) in trimmed.iter_mut().take(fade_in).enumerate() {
        *sample *= i as f32 / fade_in.max(1) as f32;
    }
    let fade_out = ((sr * 15) / 1000).min(trimmed.len() / 2);
    let len = trimmed.len();
    for i in 0..fade_out {
        trimmed[len - 1 - i] *= i as f32 / fade_out.max(1) as f32;
    }
    if pause_ms > 0 {
        let pad = (sr * pause_ms as usize) / 1000;
        trimmed.resize(trimmed.len() + pad, 0.0);
    }
    trimmed
}

/// Pitch-preserving WSOLA time-scale modification for mono speech (`speed > 1` is faster).
///
/// Only applied to Pocket TTS when the user explicitly selects a non-1x Speed setting, since
/// `sherpa-onnx`'s Pocket implementation ignores `GenerationConfig::speed`. Uses a 48 ms window
/// and 15 ms pitch-period search tolerance so voiced speech stays smooth.
fn time_stretch_mono(samples: &[f32], sample_rate: u32, speed: f32) -> Vec<f32> {
    let speed = speed.clamp(0.70, 1.45);
    let win = ((sample_rate as usize * 48) / 1000).max(128) & !1;
    let syn_hop = win / 2;
    if (speed - 1.0).abs() <= 0.01 || samples.len() < win * 2 {
        return samples.to_vec();
    }
    let delta = ((sample_rate as usize * 15) / 1000).max(32);
    let fade: Vec<f32> = (0..syn_hop)
        .map(|i| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "bounded window indices (< 2048)"
            )]
            let phase = std::f32::consts::PI * i as f32 / syn_hop as f32;
            0.5 * (1.0 - phase.cos())
        })
        .collect();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "bounded positive output length for speech audio"
    )]
    let out_len = ((samples.len() as f32 / speed).ceil() as usize).max(win);
    let mut out = vec![0.0_f32; out_len + win];
    out[..win].copy_from_slice(&samples[..win]);

    let mut out_pos = syn_hop;
    let mut prev_in_pos = 0usize;
    let mut step = 1usize;
    while out_pos + win <= out.len() {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "monotonic frame index within sample slice"
        )]
        let nominal = ((step * syn_hop) as f32 * speed).round() as usize;
        if nominal + win >= samples.len() {
            break;
        }
        let ref_pos = (prev_in_pos + syn_hop).min(samples.len().saturating_sub(win));
        let lo = nominal.saturating_sub(delta);
        let hi = (nominal + delta).min(samples.len().saturating_sub(win));
        let mut best_pos = nominal.clamp(lo, hi);
        let mut best_score = f32::NEG_INFINITY;
        for cand in lo..=hi {
            let mut dot = 0.0_f32;
            let mut energy = 1e-6_f32;
            let mut k = 0usize;
            while k < syn_hop {
                let r = samples[ref_pos + k];
                let c = samples[cand + k];
                dot += r * c;
                energy += c * c;
                k += 2;
            }
            let score = dot / energy.sqrt();
            if score > best_score {
                best_score = score;
                best_pos = cand;
            }
        }
        for i in 0..syn_hop {
            let fade_in = fade[i];
            let fade_out = 1.0 - fade_in;
            out[out_pos + i] = out[out_pos + i] * fade_out + samples[best_pos + i] * fade_in;
        }
        out[out_pos + syn_hop..out_pos + win]
            .copy_from_slice(&samples[best_pos + syn_hop..best_pos + win]);
        prev_in_pos = best_pos;
        out_pos += syn_hop;
        step += 1;
    }
    out.truncate((out_pos + syn_hop).min(out_len));
    out
}

/// Converts markdown into natural, speakable prose while preserving paragraph, heading, and list
/// boundaries as double line breaks for cadence pauses.
pub(crate) fn prose(markdown: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut code = false;
    let mut text = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                code = true;
                // Avoid leaving a dangling "Here is the fix:" hanging right before stripped code.
                let trimmed_len = text.trim_end_matches([' ', '\t', '\n']).len();
                if text[..trimmed_len].ends_with(':') {
                    text.truncate(trimmed_len - 1);
                    text.push('.');
                }
                push_break(&mut text);
            }
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Text(s) if !code => {
                normalize_prose_fragment(&s, &mut text);
            }
            Event::Code(s) if !code => {
                let spoken = speakable_code(&s);
                if !spoken.is_empty() {
                    if !text.is_empty() && !text.ends_with([' ', '\n', '(', '"', '\'']) {
                        text.push(' ');
                    }
                    text.push_str(&spoken);
                }
            }
            Event::SoftBreak => {
                if !text.ends_with([' ', '\n']) {
                    text.push(' ');
                }
            }
            Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => {
                push_break(&mut text);
            }
            _ => {}
        }
    }
    text.replace('\0', "").trim().to_owned()
}

fn push_break(out: &mut String) {
    let trimmed = out.trim_end_matches([' ', '\t']);
    out.truncate(trimmed.len());
    if out.is_empty() || out.ends_with("\n\n") {
        return;
    }
    if out.ends_with('\n') {
        out.push('\n');
    } else {
        out.push_str("\n\n");
    }
}

/// Normalizes plain prose fragments for speech (URLs, long paths, version strings).
fn normalize_prose_fragment(input: &str, out: &mut String) {
    let mut first = true;
    for raw in input.split(' ') {
        if !first {
            out.push(' ');
        }
        first = false;
        if raw.is_empty() {
            continue;
        }
        let trimmed =
            raw.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | ','));
        let prefix_len = raw.find(trimmed).unwrap_or(0);
        let prefix = &raw[..prefix_len];
        let suffix = &raw[prefix_len + trimmed.len()..];
        let replaced = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            "the link".to_owned()
        } else if trimmed.matches('/').count() >= 2 && !trimmed.contains(' ') {
            shorten_path(trimmed)
        } else if let Some(ver) = speakable_version(trimmed) {
            ver
        } else {
            trimmed.to_owned()
        };
        out.push_str(prefix);
        out.push_str(&replaced);
        out.push_str(suffix);
    }
}

/// Turns inline code into natural spoken words (shortening file paths, splitting identifiers, and
/// spelling out common operators).
fn speakable_code(code: &str) -> String {
    let code = code.trim();
    if code.is_empty() {
        return String::new();
    }
    if code.starts_with("http://") || code.starts_with("https://") {
        return "the link".to_owned();
    }
    if code.matches('/').count() >= 2 && !code.contains(' ') {
        return shorten_path(code);
    }
    if let Some(ver) = speakable_version(code) {
        return ver;
    }
    let replaced = code
        .replace("::", " ")
        .replace("->", " to ")
        .replace("=>", " to ")
        .replace("!=", " not equal to ")
        .replace(">=", " at least ")
        .replace("<=", " at most ");
    let mut words = Vec::new();
    for token in replaced.split_whitespace() {
        if token.contains('_') {
            for part in token.split('_').filter(|p| !p.is_empty()) {
                words.push(split_camel(part));
            }
        } else {
            words.push(split_camel(token));
        }
    }
    words.join(" ")
}

/// Shortens a multi-segment path like `crates/patchwork-app/.../engine.rs` to `engine dot rs`.
fn shorten_path(path: &str) -> String {
    let base = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path);
    if let Some((stem, ext)) = base.rsplit_once('.')
        && !stem.is_empty()
        && !ext.is_empty()
        && ext.len() <= 5
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return format!("{} dot {ext}", split_camel(&stem.replace(['_', '-'], " ")));
    }
    split_camel(&base.replace(['_', '-'], " "))
}

/// Turns version tags like `v1.0` or `v0.19` into `version 1 point 0`.
fn speakable_version(token: &str) -> Option<String> {
    let rest = token.strip_prefix('v')?;
    if !rest.contains('.') || !rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let parts: Vec<&str> = rest.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    Some(format!("version {}", parts.join(" point ")))
}

/// Splits `camelCase` or `PascalCase` words so TTS reads them naturally.
fn split_camel(token: &str) -> String {
    let mut out = String::with_capacity(token.len() + 4);
    let chars: Vec<char> = token.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
            if (prev.is_ascii_lowercase() && ch.is_ascii_uppercase())
                || (prev.is_ascii_uppercase() && ch.is_ascii_uppercase() && next_lower)
            {
                out.push(' ');
            }
        }
        out.push(ch);
    }
    out
}

/// Formats streaming recognizer output without flattening natural mixed casing.
fn tidy_streaming_text(raw: &str) -> String {
    let trimmed = raw.trim();
    let letters: Vec<char> = trimmed.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase()) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_owned()
    }
}

/// Runs Whisper on a captured non-English speech segment at `sample_rate` Hz.
fn decode_offline(recognizer: &OfflineRecognizer, samples: &[f32], sample_rate: i32) -> String {
    if samples.is_empty() {
        return String::new();
    }
    let stream = recognizer.create_stream();
    stream.accept_waveform(sample_rate, samples);
    recognizer.decode(&stream);
    stream
        .get_result()
        .map(|result| result.text.trim().to_owned())
        .unwrap_or_default()
}

/// Retries decoding retained 16kHz mono PCM on a fresh online recognizer stream.
fn retry_online_decode(recognizer: &OnlineRecognizer, pcm_16k: &[f32]) -> Option<String> {
    if pcm_16k.len() < MIN_RETRY_SAMPLES_16K {
        return None;
    }
    let stream = recognizer.create_stream();
    stream.accept_waveform(16_000, pcm_16k);
    // Append 0.4s of trailing silence so tail frames flush through the streaming decoder.
    let tail = vec![0.0_f32; 6_400];
    stream.accept_waveform(16_000, &tail);
    while recognizer.is_ready(&stream) {
        recognizer.decode(&stream);
    }
    recognizer
        .get_result(&stream)
        .map(|result| tidy_streaming_text(&result.text))
        .filter(|text| !text.is_empty())
}

/// A persistent 48kHz mono microphone stream kept open across live-call turns so Bluetooth
/// headsets do not renegotiate HFP/A2DP on every turn transition.
struct LiveMic {
    source: UniformSourceIterator<Microphone>,
}

impl LiveMic {
    fn from_microphone(mic: Microphone) -> Result<Self> {
        let rate = NonZeroU32::new(RATE).context("Invalid sample rate")?;
        Ok(Self {
            source: UniformSourceIterator::new(mic, NonZeroU16::MIN, rate),
        })
    }

    /// Reopens the configured microphone after a mid-call disconnect, falling back to the system
    /// default input with a non-fatal notice when the saved device is no longer connected.
    fn recover(&mut self, worker: &Worker) -> Result<()> {
        let configured = worker.mic.name();
        for attempt in 0..2 {
            if worker.stop.load(Ordering::Relaxed) {
                anyhow::bail!("Voice session stopped");
            }
            if attempt > 0 {
                thread::sleep(MIC_RETRY_WAIT);
            }
            if let Ok(mic) = open_microphone(configured.as_deref()) {
                *self = Self::from_microphone(mic)?;
                return Ok(());
            }
        }
        if configured.is_some()
            && let Ok(mic) = open_microphone(None)
        {
            log::warn!("configured microphone disconnected; falling back to system default");
            *self = Self::from_microphone(mic)?;
            let _ = worker.tx.send(Event::Notice(
                "Microphone disconnected. Switched to the system default.".into(),
            ));
            return Ok(());
        }
        anyhow::bail!("Your microphone was disconnected.")
    }
}

/// Borrows a persistent `LiveMic` for one listening pass, optionally replaying buffered barge-in
/// audio before reading live samples and recovering automatically on mid-turn disconnects.
struct RecoveringMic<'a> {
    mic: &'a mut LiveMic,
    worker: &'a Worker,
    preroll: VecDeque<f32>,
}

impl Iterator for RecoveringMic<'_> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if let Some(sample) = self.preroll.pop_front() {
            return Some(sample);
        }
        if let Some(sample) = self.mic.source.next() {
            return Some(sample);
        }
        if self.worker.stop.load(Ordering::Relaxed)
            || self.worker.mic.changed.load(Ordering::Relaxed)
        {
            return None;
        }
        self.mic.recover(self.worker).ok()?;
        self.mic.source.next()
    }
}

impl rodio::Source for RecoveringMic<'_> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZeroU16 {
        NonZeroU16::MIN
    }

    fn sample_rate(&self) -> NonZeroU32 {
        NonZeroU32::new(RATE).unwrap_or(NonZeroU32::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

enum OfflineDecode {
    Segment(Vec<f32>),
    Reset,
    Finish(Sender<String>),
}

impl Worker {
    fn run(
        &self,
        replies: &mut Receiver<Option<SpokenChunk>>,
        playback: Option<&str>,
    ) -> Result<()> {
        if let Some(reply) = playback {
            self.tx.send(Event::Status(Phase::Synthesizing))?;
            let mut voice = Speaker::load(self)?;
            let text = prose(reply);
            ensure!(!text.trim().is_empty(), "This reply has no spoken text");
            return self
                .speak(&mut voice, std::iter::once(SpokenChunk::reply(text)), None)
                .map(|_| ());
        }
        let mut mic = self.open_live_mic()?;
        self.tx.send(Event::Status(Phase::Starting))?;
        let pause_ms = self.settings.pause_ms;
        let language = self.settings.dictation_language.as_str();
        if language != "en" {
            let (mut voice, whisper, vad) = thread::scope(|scope| -> Result<_> {
                let whisper = scope.spawn(move || super::models::whisper(language));
                let vad = scope.spawn(move || super::models::silero_vad(pause_ms));
                let voice = Speaker::load(self)?;
                let whisper = whisper
                    .join()
                    .map_err(|_panic| anyhow::anyhow!("Dictation failed to load"))??;
                let vad = vad.join().map_err(|_panic| {
                    anyhow::anyhow!("Voice activity detection failed to load")
                })??;
                Ok((voice, whisper, vad))
            })?;
            if self.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            super::chime::Chime::Start.play_and_wait(&self.settings, &self.stop, START_CHIME_GUARD);
            let mut preroll = Vec::new();
            while !self.stop.load(Ordering::Relaxed) {
                self.skip.store(false, Ordering::Relaxed);
                match self.listen_offline(&vad, &whisper, &mut mic, std::mem::take(&mut preroll))? {
                    Heard::Said(text) => {
                        self.tx.send(Event::Status(Phase::Waiting))?;
                        self.tx.send(Event::Transcript(text))?;
                    }
                    Heard::Typed => {}
                    Heard::Reopen => {
                        mic = self.open_live_mic()?;
                        continue;
                    }
                    Heard::Stopped => break,
                }
                preroll = self.read_reply(&mut voice, replies, Some(&mut mic))?;
                if self.stop.load(Ordering::Relaxed) || !self.settings.hands_free {
                    break;
                }
            }
            return Ok(());
        }
        let (mut voice, recognizer) = thread::scope(|scope| -> Result<_> {
            let asr = scope.spawn(move || super::models::recognizer(pause_ms));
            let voice = Speaker::load(self)?;
            let recognizer = asr
                .join()
                .map_err(|_panic| anyhow::anyhow!("Speech recognition failed to load"))??;
            Ok((voice, recognizer))
        })?;
        if self.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        super::chime::Chime::Start.play_and_wait(&self.settings, &self.stop, START_CHIME_GUARD);
        let mut preroll = Vec::new();
        while !self.stop.load(Ordering::Relaxed) {
            self.skip.store(false, Ordering::Relaxed);
            match self.listen(&recognizer, &mut mic, std::mem::take(&mut preroll))? {
                Heard::Said(text) => {
                    self.tx.send(Event::Status(Phase::Waiting))?;
                    self.tx.send(Event::Transcript(text))?;
                }
                Heard::Typed => {}
                Heard::Reopen => {
                    mic = self.open_live_mic()?;
                    continue;
                }
                Heard::Stopped => break,
            }
            preroll = self.read_reply(&mut voice, replies, Some(&mut mic))?;
            if self.stop.load(Ordering::Relaxed) || !self.settings.hands_free {
                break;
            }
        }
        Ok(())
    }

    /// Listens for one thing said and sends its words.
    ///
    /// English uses live streaming recognition directly (with capitalization and punctuation);
    /// other languages and `"auto"` use Silero VAD segmentation with Whisper offline decoding,
    /// avoiding English Kroko false-empty resets and 60-second buffer truncation.
    fn transcribe(&self, language: Option<&str>) -> Result<()> {
        if let Some(language) = language.filter(|language| *language != "en") {
            self.tx.send(Event::Status(Phase::Starting))?;
            let pause_ms = self.settings.pause_ms;
            let (whisper, vad) = thread::scope(|scope| -> Result<_> {
                let vad = scope.spawn(move || super::models::silero_vad(pause_ms));
                let whisper = super::models::whisper(language)?;
                let vad = vad.join().map_err(|_panic| {
                    anyhow::anyhow!("Voice activity detection failed to load")
                })??;
                Ok((whisper, vad))
            })?;
            let mut mic = self.open_live_mic()?;
            loop {
                match self.listen_offline(&vad, &whisper, &mut mic, Vec::new())? {
                    Heard::Said(text) => {
                        if text.is_empty() {
                            continue;
                        }
                        self.tx.send(Event::Transcript(text))?;
                        return Ok(());
                    }
                    Heard::Reopen => {
                        mic = self.open_live_mic()?;
                    }
                    Heard::Typed => {}
                    Heard::Stopped => return Ok(()),
                }
            }
        }
        self.tx.send(Event::Status(Phase::Starting))?;
        let recognizer = super::models::recognizer(self.settings.pause_ms)?;
        let mut mic = self.open_live_mic()?;
        loop {
            match self.listen(&recognizer, &mut mic, Vec::new())? {
                Heard::Said(streaming) => {
                    if streaming.is_empty() {
                        continue;
                    }
                    self.tx.send(Event::Transcript(streaming))?;
                    return Ok(());
                }
                Heard::Reopen => {
                    mic = self.open_live_mic()?;
                }
                Heard::Typed => {}
                Heard::Stopped => return Ok(()),
            }
        }
    }

    /// Opens the configured microphone as a persistent `LiveMic`, briefly retrying and falling
    /// back to the system default input with a non-fatal notice if the saved device is missing.
    fn open_live_mic(&self) -> Result<LiveMic> {
        let configured = self.mic.name();
        match open_microphone(configured.as_deref()) {
            Ok(mic) => LiveMic::from_microphone(mic),
            Err(first_err) if configured.is_some() => {
                if !self.stop.load(Ordering::Relaxed) {
                    thread::sleep(MIC_RETRY_WAIT);
                }
                if let Ok(mic) = open_microphone(configured.as_deref()) {
                    return LiveMic::from_microphone(mic);
                }
                if let Ok(mic) = open_microphone(None) {
                    log::warn!(
                        "saved microphone unavailable ({first_err:#}); using system default"
                    );
                    let _ = self.tx.send(Event::Notice(
                        "Picked microphone isn't connected. Switched to the system default.".into(),
                    ));
                    return LiveMic::from_microphone(mic);
                }
                Err(first_err)
            }
            Err(err) => Err(err),
        }
    }

    /// Speaks the reply arriving on `replies`, until it ends, returning any buffered barge-in PCM.
    ///
    /// When `mic` is present, it is monitored so the agent's voice drops while the user talks
    /// over it and the opening words spoken during barge-in are replayed into ASR.
    fn read_reply(
        &self,
        voice: &mut Speaker,
        replies: &mut Receiver<Option<SpokenChunk>>,
        mic: Option<&mut LiveMic>,
    ) -> Result<Vec<f32>> {
        let mut chunks = std::iter::from_fn(move || replies.recv().ok().flatten()).peekable();
        if chunks.peek().is_some() {
            self.tx.send(Event::Status(Phase::Synthesizing))?;
            return self.speak(voice, chunks, mic);
        }
        Ok(Vec::new())
    }

    /// Keeps `heard` at the microphone's loudness, from 0 to 1, until `done` is set, while
    /// retaining the last second of PCM so barge-in can replay the user's opening words into ASR.
    fn monitor(
        &self,
        mic: &mut LiveMic,
        heard: &AtomicU32,
        done: &AtomicBool,
        barge_in: &AtomicBool,
    ) -> Vec<f32> {
        let mut samples = vec![0.; RATE as usize / 20];
        let mut ring = VecDeque::<f32>::with_capacity(BARGE_IN_PREROLL_SAMPLES);
        while !done.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed) {
            for sample in &mut samples {
                let next = if let Some(sample) = mic.source.next() {
                    sample
                } else {
                    if self.stop.load(Ordering::Relaxed) || mic.recover(self).is_err() {
                        return Vec::new();
                    }
                    let Some(sample) = mic.source.next() else {
                        return Vec::new();
                    };
                    sample
                };
                *sample = next;
            }
            heard.store(level(&samples).to_bits(), Ordering::Relaxed);
            if !self.muted.load(Ordering::Relaxed) {
                if ring.len() + samples.len() > BARGE_IN_PREROLL_SAMPLES {
                    let drop_count = ring.len() + samples.len() - BARGE_IN_PREROLL_SAMPLES;
                    ring.drain(..drop_count);
                }
                ring.extend(samples.iter().copied());
            } else if !ring.is_empty() {
                ring.clear();
            }
        }
        if barge_in.load(Ordering::Relaxed) {
            ring.into_iter().collect()
        } else {
            Vec::new()
        }
    }

    /// Listens for non-English or auto-language dictation using Silero VAD and Whisper.
    ///
    /// Each completed VAD segment (whether ended by a natural pause or the 25-second Whisper
    /// segment cap) is decoded on a background thread while the microphone keeps reading, so
    /// dictation past 60 seconds preserves every word without dropping audio.
    fn listen_offline(
        &self,
        vad: &VoiceActivityDetector,
        whisper: &OfflineRecognizer,
        live_mic: &mut LiveMic,
        preroll: Vec<f32>,
    ) -> Result<Heard> {
        const VAD_RATE: u32 = super::models::VAD_RATE;
        const WINDOW: usize = super::models::VAD_WINDOW_SAMPLES;
        const FORCED_CUT_SAMPLES: usize =
            ((super::models::VAD_MAX_SPEECH_SECS - 0.5) * VAD_RATE as f32) as usize;

        if self.typed.swap(false, Ordering::Relaxed) {
            return Ok(Heard::Typed);
        }
        self.mic.changed.store(false, Ordering::Relaxed);
        vad.reset();

        let mic = RecoveringMic {
            mic: live_mic,
            worker: self,
            preroll: preroll.into(),
        };
        let mut gain = mic
            .high_pass(80)
            .automatic_gain_control(AutomaticGainControlSettings {
                target_level: 0.25,
                absolute_max_gain: 4.,
                attack_time: Duration::from_millis(100),
                release_time: Duration::from_millis(500),
            });
        gain.set_floor(Some(0.005));
        let mut mic = gain.limit(LimitSettings::default());
        let resampler = LinearResampler::create(RATE.cast_signed(), VAD_RATE.cast_signed())
            .context("Could not initialize dictation resampler")?;
        let mut denoiser = nnnoiseless::DenoiseState::new();
        let mut input = [0.; nnnoiseless::DenoiseState::FRAME_SIZE];
        let mut samples = [0.; nnnoiseless::DenoiseState::FRAME_SIZE * 5];
        let mut vad_pending = Vec::<f32>::with_capacity(WINDOW * 4);
        let pause_duration =
            Duration::from_millis(u64::from(self.settings.pause_ms.clamp(200, 3000)));

        let mut was_muted = self.muted.load(Ordering::Relaxed);
        self.tx.send(Event::Status(if was_muted {
            Phase::Muted
        } else {
            Phase::Listening
        }))?;
        let mut was_holding = false;
        let mut has_segments = false;
        let mut quiet_since: Option<Instant> = None;
        let mut quiet = 0_u32;
        let mut warned = false;

        thread::scope(|scope| -> Result<Heard> {
            let (seg_tx, seg_rx) = mpsc::channel::<OfflineDecode>();
            scope.spawn(move || {
                let mut parts = Vec::<String>::new();
                let mut retained = Vec::<f32>::new();
                while let Ok(cmd) = seg_rx.recv() {
                    match cmd {
                        OfflineDecode::Segment(pcm) => {
                            if retained.len() < MAX_RETRY_SAMPLES_16K {
                                let take = pcm.len().min(MAX_RETRY_SAMPLES_16K - retained.len());
                                retained.extend_from_slice(&pcm[..take]);
                            }
                            let mut text = decode_offline(whisper, &pcm, VAD_RATE.cast_signed());
                            if text.is_empty() && pcm.len() >= MIN_RETRY_SAMPLES_16K {
                                text = decode_offline(whisper, &pcm, VAD_RATE.cast_signed());
                            }
                            if !text.is_empty() {
                                parts.push(text);
                                let _ = self.tx.send(Event::Caption(parts.join(" ")));
                            }
                        }
                        OfflineDecode::Reset => {
                            parts.clear();
                            retained.clear();
                            let _ = self.tx.send(Event::Caption(String::new()));
                        }
                        OfflineDecode::Finish(reply) => {
                            let mut joined = std::mem::take(&mut parts).join(" ");
                            if joined.is_empty() && retained.len() >= MIN_RETRY_SAMPLES_16K {
                                joined = decode_offline(whisper, &retained, VAD_RATE.cast_signed());
                            }
                            retained.clear();
                            let _ = reply.send(joined);
                        }
                    }
                }
            });

            let flush_and_collect = |vad_pending: &mut Vec<f32>,
                                     flush_vad: bool,
                                     seg_tx: &Sender<OfflineDecode>|
             -> Result<String> {
                if flush_vad {
                    if !vad_pending.is_empty() {
                        let rem = vad_pending.len() % WINDOW;
                        if rem != 0 {
                            vad_pending.resize(vad_pending.len() + (WINDOW - rem), 0.0);
                        }
                        for chunk in vad_pending.as_chunks::<WINDOW>().0 {
                            vad.accept_waveform(chunk);
                        }
                        vad_pending.clear();
                    }
                    vad.flush();
                }
                while let Some(seg) = vad.front() {
                    let pcm = seg.samples().to_vec();
                    vad.pop();
                    if !pcm.is_empty() {
                        let _ = seg_tx.send(OfflineDecode::Segment(pcm));
                    }
                }
                let _ = self.tx.send(Event::Status(Phase::Waiting));
                let (reply_tx, reply_rx) = mpsc::channel();
                let _ = seg_tx.send(OfflineDecode::Finish(reply_tx));
                Ok(reply_rx.recv().unwrap_or_default())
            };

            while !self.stop.load(Ordering::Relaxed) {
                if self.typed.swap(false, Ordering::Relaxed) {
                    self.publish_level(0.);
                    return Ok(Heard::Typed);
                }
                let mut loudest = 0_f32;
                let mut stream_ended = false;
                'read: for block in samples.chunks_exact_mut(input.len()) {
                    for sample in &mut input {
                        let Some(next) = mic.next() else {
                            stream_ended = true;
                            break 'read;
                        };
                        *sample = next * 32768.;
                        loudest = loudest.max(sample.abs());
                    }
                    if self.settings.noise_suppression {
                        denoiser.process_frame(block, &input);
                    } else {
                        block.copy_from_slice(&input);
                    }
                }
                if self.mic.changed.swap(false, Ordering::Relaxed) {
                    self.publish_level(0.);
                    return Ok(Heard::Reopen);
                }
                if stream_ended {
                    if self.stop.load(Ordering::Relaxed) {
                        self.publish_level(0.);
                        return Ok(Heard::Stopped);
                    }
                    if has_segments || !vad_pending.is_empty() {
                        let heard = flush_and_collect(&mut vad_pending, true, &seg_tx)?;
                        if !heard.is_empty() {
                            self.publish_level(0.);
                            return Ok(Heard::Said(heard));
                        }
                    }
                    anyhow::bail!("Your microphone was disconnected.");
                }
                // Letting go of the microphone flushes and sends everything captured so far.
                let holding = self.holding.load(Ordering::Relaxed);
                if was_holding && !holding {
                    let heard = flush_and_collect(&mut vad_pending, true, &seg_tx)?;
                    if self.stop.load(Ordering::Relaxed) {
                        self.publish_level(0.);
                        return Ok(Heard::Stopped);
                    }
                    if !heard.is_empty() {
                        self.publish_level(0.);
                        return Ok(Heard::Said(heard));
                    }
                    has_segments = false;
                    quiet_since = None;
                    vad.reset();
                    self.tx.send(Event::Status(Phase::Listening))?;
                }
                was_holding = holding;

                let is_muted = self.muted.load(Ordering::Relaxed);
                if is_muted {
                    if !was_muted {
                        was_muted = true;
                        has_segments = false;
                        quiet_since = None;
                        vad_pending.clear();
                        vad.reset();
                        resampler.reset();
                        let _ = seg_tx.send(OfflineDecode::Reset);
                        self.publish_level(0.);
                        self.tx.send(Event::Status(Phase::Muted))?;
                    }
                    continue;
                }
                if was_muted {
                    was_muted = false;
                    quiet = 0;
                    has_segments = false;
                    quiet_since = None;
                    vad_pending.clear();
                    vad.reset();
                    resampler.reset();
                    let _ = seg_tx.send(OfflineDecode::Reset);
                    self.tx.send(Event::Status(Phase::Listening))?;
                }
                if loudest < SILENCE {
                    quiet += 1;
                    if quiet == SILENT_FRAMES {
                        warned = true;
                        self.tx.send(Event::Silent(true))?;
                    }
                } else {
                    quiet = 0;
                    if warned {
                        warned = false;
                        self.tx.send(Event::Silent(false))?;
                    }
                }
                for sample in &mut samples {
                    *sample /= 32768.;
                }
                let rms = level(&samples);
                self.publish_level(rms);
                self.tx.send(Event::Level(rms))?;

                let pcm_16k = resampler.resample(&samples, false);
                vad_pending.extend_from_slice(&pcm_16k);
                let mut consumed = 0;
                while vad_pending.len() - consumed >= WINDOW {
                    vad.accept_waveform(&vad_pending[consumed..consumed + WINDOW]);
                    consumed += WINDOW;
                }
                if consumed > 0 {
                    vad_pending.drain(..consumed);
                }

                let mut last_seg_len = 0usize;
                let mut popped_any = false;
                while let Some(seg) = vad.front() {
                    let pcm = seg.samples().to_vec();
                    vad.pop();
                    if !pcm.is_empty() {
                        last_seg_len = pcm.len();
                        popped_any = true;
                        has_segments = true;
                        let _ = seg_tx.send(OfflineDecode::Segment(pcm));
                    }
                }

                if self.skip.swap(false, Ordering::Relaxed) {
                    let heard = flush_and_collect(&mut vad_pending, true, &seg_tx)?;
                    if self.stop.load(Ordering::Relaxed) {
                        self.publish_level(0.);
                        return Ok(Heard::Stopped);
                    }
                    if !heard.is_empty() {
                        self.publish_level(0.);
                        return Ok(Heard::Said(heard));
                    }
                    has_segments = false;
                    quiet_since = None;
                    vad.reset();
                    self.tx.send(Event::Status(Phase::Listening))?;
                    continue;
                }

                if !holding && has_segments {
                    let speech_active = vad.detected();
                    let forced_cut = popped_any && last_seg_len >= FORCED_CUT_SAMPLES;
                    let natural_end = popped_any && !forced_cut && !speech_active;
                    let silence_after_cut = if speech_active || popped_any {
                        quiet_since = None;
                        false
                    } else {
                        quiet_since.get_or_insert_with(Instant::now).elapsed() >= pause_duration
                    };
                    if natural_end || silence_after_cut {
                        let heard = flush_and_collect(&mut vad_pending, false, &seg_tx)?;
                        if self.stop.load(Ordering::Relaxed) {
                            self.publish_level(0.);
                            return Ok(Heard::Stopped);
                        }
                        if !heard.is_empty() {
                            self.publish_level(0.);
                            return Ok(Heard::Said(heard));
                        }
                        has_segments = false;
                        quiet_since = None;
                        vad.reset();
                        self.tx.send(Event::Status(Phase::Listening))?;
                    }
                }
            }
            self.publish_level(0.);
            Ok(Heard::Stopped)
        })
    }

    /// Listens until something is said, then returns its words.
    fn listen(
        &self,
        recognizer: &OnlineRecognizer,
        live_mic: &mut LiveMic,
        preroll: Vec<f32>,
    ) -> Result<Heard> {
        if self.typed.swap(false, Ordering::Relaxed) {
            return Ok(Heard::Typed);
        }
        self.mic.changed.store(false, Ordering::Relaxed);
        let mic = RecoveringMic {
            mic: live_mic,
            worker: self,
            preroll: preroll.into(),
        };
        let mut gain = mic
            .high_pass(80)
            .automatic_gain_control(AutomaticGainControlSettings {
                target_level: 0.25,
                absolute_max_gain: 4.,
                attack_time: Duration::from_millis(100),
                release_time: Duration::from_millis(500),
            });
        gain.set_floor(Some(0.005));
        let mut mic = gain.limit(LimitSettings::default());
        let mut stream = recognizer.create_stream();
        let mut denoiser = nnnoiseless::DenoiseState::new();
        let mut input = [0.; nnnoiseless::DenoiseState::FRAME_SIZE];
        let mut samples = [0.; nnnoiseless::DenoiseState::FRAME_SIZE * 5];
        let mut captured_16k = Vec::<f32>::new();
        let mut speech_seen = false;
        let mut was_muted = self.muted.load(Ordering::Relaxed);
        self.tx.send(Event::Status(if was_muted {
            Phase::Muted
        } else {
            Phase::Listening
        }))?;
        let mut previous = String::new();
        let mut was_holding = false;
        let mut quiet = 0_u32;
        let mut warned = false;
        while !self.stop.load(Ordering::Relaxed) {
            if self.typed.swap(false, Ordering::Relaxed) {
                self.publish_level(0.);
                return Ok(Heard::Typed);
            }
            let mut loudest = 0_f32;
            let mut stream_ended = false;
            'read: for block in samples.chunks_exact_mut(input.len()) {
                for sample in &mut input {
                    let Some(next) = mic.next() else {
                        stream_ended = true;
                        break 'read;
                    };
                    *sample = next * 32768.;
                    loudest = loudest.max(sample.abs());
                }
                if self.settings.noise_suppression {
                    denoiser.process_frame(block, &input);
                } else {
                    block.copy_from_slice(&input);
                }
            }
            if self.mic.changed.swap(false, Ordering::Relaxed) {
                self.publish_level(0.);
                return Ok(Heard::Reopen);
            }
            if stream_ended {
                if self.stop.load(Ordering::Relaxed) {
                    self.publish_level(0.);
                    return Ok(Heard::Stopped);
                }
                let recovered = if previous.is_empty() {
                    retry_online_decode(recognizer, &captured_16k)
                } else {
                    Some(std::mem::take(&mut previous))
                };
                if let Some(text) = recovered {
                    self.publish_level(0.);
                    return Ok(Heard::Said(text));
                }
                anyhow::bail!("Your microphone was disconnected.");
            }
            // Letting go of the microphone sends what was said, without waiting for a pause.
            let holding = self.holding.load(Ordering::Relaxed);
            if was_holding && !holding {
                while recognizer.is_ready(&stream) {
                    recognizer.decode(&stream);
                }
                let heard = recognizer
                    .get_result(&stream)
                    .map(|result| tidy_streaming_text(&result.text))
                    .filter(|text| !text.is_empty())
                    .or_else(|| (!previous.is_empty()).then(|| std::mem::take(&mut previous)))
                    .or_else(|| retry_online_decode(recognizer, &captured_16k));
                if let Some(heard) = heard {
                    self.publish_level(0.);
                    return Ok(Heard::Said(heard));
                }
                captured_16k.clear();
                speech_seen = false;
            }
            was_holding = holding;
            let is_muted = self.muted.load(Ordering::Relaxed);
            if is_muted {
                if !was_muted {
                    was_muted = true;
                    previous.clear();
                    captured_16k.clear();
                    speech_seen = false;
                    stream = recognizer.create_stream();
                    self.publish_level(0.);
                    self.tx.send(Event::Status(Phase::Muted))?;
                }
                continue;
            }
            if was_muted {
                was_muted = false;
                quiet = 0;
                previous.clear();
                captured_16k.clear();
                speech_seen = false;
                stream = recognizer.create_stream();
                self.tx.send(Event::Status(Phase::Listening))?;
            }
            // A microphone that is unplugged or switched off in hardware gives pure silence;
            // even a quiet room never does.
            if loudest < SILENCE {
                quiet += 1;
                if quiet == SILENT_FRAMES {
                    warned = true;
                    self.tx.send(Event::Silent(true))?;
                }
            } else {
                quiet = 0;
                if warned {
                    warned = false;
                    self.tx.send(Event::Silent(false))?;
                }
            }
            for sample in &mut samples {
                *sample /= 32768.;
            }
            let rms = level(&samples);
            self.publish_level(rms);
            self.tx.send(Event::Level(rms))?;
            if rms > 0.03 {
                speech_seen = true;
            }
            if speech_seen && captured_16k.len() < MAX_RETRY_SAMPLES_16K {
                for chunk in samples.as_chunks::<3>().0 {
                    if captured_16k.len() >= MAX_RETRY_SAMPLES_16K {
                        break;
                    }
                    captured_16k.push((chunk[0] + chunk[1] + chunk[2]) / 3.0);
                }
            }
            stream.accept_waveform(RATE as i32, &samples);
            if !recognizer.is_ready(&stream) {
                if self.skip.swap(false, Ordering::Relaxed) {
                    let recovered = if previous.is_empty() {
                        retry_online_decode(recognizer, &captured_16k)
                    } else {
                        Some(std::mem::take(&mut previous))
                    };
                    if let Some(text) = recovered {
                        self.publish_level(0.);
                        return Ok(Heard::Said(text));
                    }
                }
                continue;
            }
            while recognizer.is_ready(&stream) {
                recognizer.decode(&stream);
            }
            let text = if let Some(result) = recognizer.get_result(&stream) {
                tidy_streaming_text(&result.text)
            } else {
                let recovered = retry_online_decode(recognizer, &captured_16k)
                    .or_else(|| (!previous.is_empty()).then(|| std::mem::take(&mut previous)));
                stream = recognizer.create_stream();
                captured_16k.clear();
                speech_seen = false;
                if let Some(text) = recovered {
                    self.publish_level(0.);
                    return Ok(Heard::Said(text));
                }
                let _ = self.tx.send(Event::Notice(
                    "Couldn't recognize that utterance. Try again.".into(),
                ));
                continue;
            };
            if self.skip.swap(false, Ordering::Relaxed) {
                let recovered = if text.is_empty() {
                    retry_online_decode(recognizer, &captured_16k)
                } else {
                    Some(text)
                };
                if let Some(text) = recovered {
                    self.publish_level(0.);
                    return Ok(Heard::Said(text));
                }
                continue;
            }
            if !holding && recognizer.is_endpoint(&stream) {
                let finalized = if !text.is_empty() {
                    Some(text)
                } else if speech_seen {
                    retry_online_decode(recognizer, &captured_16k)
                } else {
                    None
                };
                if let Some(finalized) = finalized {
                    self.publish_level(0.);
                    return Ok(Heard::Said(finalized));
                }
                stream = recognizer.create_stream();
                previous.clear();
                captured_16k.clear();
                speech_seen = false;
                continue;
            }
            if text != previous {
                self.tx.send(Event::Caption(text.clone()))?;
                previous = text;
            }
        }
        self.publish_level(0.);
        Ok(Heard::Stopped)
    }

    fn speak(
        &self,
        voice: &mut Speaker,
        chunks: impl Iterator<Item = SpokenChunk> + Send,
        mic: Option<&mut LiveMic>,
    ) -> Result<Vec<f32>> {
        let mut output = speakers(self.settings.speakers.as_deref())?;
        output.log_on_drop(false);
        let output_rate = output.config().sample_rate();

        let player = Player::connect_new(output.mixer());
        player.set_volume(f32::from(self.settings.volume) / 100.);
        let heard = AtomicU32::new(0.0_f32.to_bits());
        let done = AtomicBool::new(false);
        let barge_in = AtomicBool::new(false);
        let profile = CadenceProfile::for_cadence(self.settings.cadence);
        let user_speed = f32::from(self.settings.speed) / 100.;
        // Without a microphone to follow, the agent simply speaks at full volume.
        thread::scope(|scope| -> Result<Vec<f32>> {
            let listening = mic.map(|mic| {
                let (heard, done, barge_in) = (&heard, &done, &barge_in);
                scope.spawn(move || self.monitor(mic, heard, done, barge_in))
            });
            let (ready, playback) = mpsc::sync_channel(2);
            let synthesis = thread::Builder::new()
                .name("patchwork-speech".into())
                .spawn_scoped(scope, move || -> Result<()> {
                    let mut phrase_index = 0usize;
                    let mut resampler: Option<(u32, LinearResampler)> = None;
                    for chunk in chunks {
                        if self.interrupted() {
                            continue;
                        }
                        for (line, pause, role) in plan_phrases(&chunk) {
                            if self.interrupted() {
                                break;
                            }
                            let speed = profile.speed_for(role, phrase_index, user_speed);
                            phrase_index += 1;
                            let (rate, raw) = voice.generate(
                                &line,
                                speed,
                                user_speed,
                                profile.silence_scale,
                                profile.pocket_temperature,
                            )?;
                            let audio = shape_audio(raw, rate, profile.pause_ms(pause));
                            // Upsample with sherpa-onnx's Kaiser-windowed sinc resampler to match
                            // the output device rate, avoiding rodio's linear-interpolation aliasing.
                            let (play_rate, play_audio) = if rate != output_rate
                                && let Ok(src_hz) = i32::try_from(rate.get())
                                && let Ok(dst_hz) = i32::try_from(output_rate.get())
                            {
                                let current = match &mut resampler {
                                    Some((cached, existing)) if *cached == rate.get() => {
                                        existing.reset();
                                        Some(existing)
                                    }
                                    _ => {
                                        resampler = LinearResampler::create(src_hz, dst_hz)
                                            .map(|r| (rate.get(), r));
                                        resampler.as_mut().map(|(_, r)| r)
                                    }
                                };
                                if let Some(r) = current {
                                    (output_rate, r.resample(&audio, true))
                                } else {
                                    (rate, audio)
                                }
                            } else {
                                (rate, audio)
                            };
                            if ready.send((line, (play_rate, play_audio))).is_err() {
                                return Ok(());
                            }
                        }
                    }
                    Ok(())
                })?;
            let outcome = self.play_queue(
                &player,
                playback,
                listening.is_some().then_some((&heard, &barge_in)),
            );
            done.store(true, Ordering::Relaxed);
            let preroll = listening
                .and_then(|handle| handle.join().ok())
                .unwrap_or_default();
            outcome?;
            synthesis
                .join()
                .map_err(|_panic| anyhow::anyhow!("Speech synthesis stopped unexpectedly"))??;
            Ok(preroll)
        })
    }

    /// Plays each phrase as it is ready, until the reply ends or is cut short.
    ///
    /// With `barge`, the user's loudness, the agent's voice drops while the user talks over it,
    /// and stops for them once they keep talking.
    fn play_queue(
        &self,
        player: &Player,
        playback: Receiver<Speech>,
        barge: Option<(&AtomicU32, &AtomicBool)>,
    ) -> Result<()> {
        let mut cues = VecDeque::<Cue>::with_capacity(2);
        let mut recent_speaker = VecDeque::<f32>::with_capacity(ECHO_WINDOW_FRAMES);
        let mut started = Instant::now();
        let mut finished = false;
        let full = f32::from(self.settings.volume) / 100.;
        let mut volume = full;
        let mut talked: Option<Instant> = None;
        let mut talking_since: Option<Instant> = None;
        loop {
            if self.interrupted() {
                // Fades out rather than cutting off mid-word.
                for step in (0..FADE_STEPS).rev() {
                    player.set_volume(volume * f32::from(step) / f32::from(FADE_STEPS));
                    thread::sleep(FADE_STEP);
                }
                player.stop();
                self.publish_level(0.);
                self.tx.send(Event::CutShort)?;
                self.tx.send(Event::Status(Phase::Waiting))?;
                for _ in playback {}
                break;
            }
            let remaining = player.len();
            while cues.len() > remaining {
                cues.pop_front();
                if cues.is_empty() && !finished {
                    self.publish_level(0.);
                    self.tx.send(Event::Status(Phase::Synthesizing))?;
                }
            }
            if let Some(cue) = cues.front_mut() {
                if let Some(text) = cue.caption.take() {
                    self.tx.send(Event::Speaking(text))?;
                    started = Instant::now();
                }
                ensure!(
                    started.elapsed() < cue.timeout,
                    "Speaker stopped responding"
                );
                let position = player.get_pos();
                let index = position.as_millis() / FRAME.as_millis();
                let rms = cue.levels.get(index as usize).copied().unwrap_or_default();
                if recent_speaker.len() == ECHO_WINDOW_FRAMES {
                    recent_speaker.pop_front();
                }
                recent_speaker.push_back(rms * volume);
                if let Some((heard, barge_in)) = barge {
                    let mine = f32::from_bits(heard.load(Ordering::Relaxed));
                    // Peak-hold the last 300ms of playback output so acoustic and buffer delay
                    // do not cause self-interruptions during brief inter-syllable dips.
                    let echo_ref = recent_speaker.iter().copied().fold(0.0_f32, f32::max);
                    let talking =
                        !self.muted.load(Ordering::Relaxed) && mine > DUCK_AT.max(echo_ref * ECHO);
                    let now = Instant::now();
                    if talking {
                        talked = Some(now);
                        let since = *talking_since.get_or_insert(now);
                        if now - since >= TALK_OVER {
                            barge_in.store(true, Ordering::Relaxed);
                            self.skip.store(true, Ordering::Relaxed);
                        }
                    } else {
                        talking_since = None;
                    }
                    let ducked = talked.is_some_and(|at| now - at < DUCK_HOLD);
                    let target = if ducked { full * DUCKED } else { full };
                    volume += (target - volume) * DUCK_EASE;
                    player.set_volume(volume);
                }
                self.publish_level(rms);
                self.tx.send(Event::Level(rms))?;
                let through = position.as_secs_f32() / cue.length.as_secs_f32().max(f32::EPSILON);
                self.tx.send(Event::Progress(through.clamp(0., 1.)))?;
            } else if finished {
                self.publish_level(0.);
                break;
            }
            if finished || cues.len() == 2 {
                thread::sleep(FRAME);
                continue;
            }
            match playback.recv_timeout(FRAME) {
                Ok((line, (rate, samples))) => {
                    if self.interrupted() {
                        continue;
                    }
                    ensure!(!samples.is_empty(), "Speech generation returned no audio");
                    let frame = (rate.get() as usize / 20).max(1);
                    let length =
                        Duration::from_secs_f64(samples.len() as f64 / f64::from(rate.get()));
                    cues.push_back(Cue {
                        caption: Some(line),
                        levels: samples.chunks(frame).map(level).collect(),
                        length,
                        timeout: length + Duration::from_secs(5),
                    });
                    player.append(
                        SamplesBuffer::new(NonZeroU16::MIN, rate, samples)
                            .limit(LimitSettings::default()),
                    );
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => finished = true,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        Ok(())
    }

    fn interrupted(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.skip.load(Ordering::Relaxed)
    }
}

enum SpeakerBackend {
    Pocket {
        reference: Arc<(Vec<f32>, i32)>,
    },
    Kokoro {
        voice: ReplyVoice,
        gender: VoiceGender,
        configured_lang: Option<&'static str>,
        active_lang: &'static str,
    },
}

struct Speaker {
    tts: super::models::CachedModel<super::models::TtsCacheKey, OfflineTts>,
    backend: SpeakerBackend,
}

impl Speaker {
    fn load(worker: &Worker) -> Result<Self> {
        let chosen = super::models::resolve_voice(
            worker.settings.engine,
            worker.settings.gender,
            &worker.settings.reply,
        );
        match worker.settings.engine {
            VoiceEngine::Pocket => {
                let (tts, reference) = super::models::pocket(chosen.voice)?;
                Ok(Self {
                    tts,
                    backend: SpeakerBackend::Pocket { reference },
                })
            }
            VoiceEngine::Kokoro => {
                let configured_lang =
                    super::models::kokoro_supported_lang(&worker.settings.dictation_language);
                let active_lang = configured_lang.unwrap_or("en");
                Ok(Self {
                    tts: super::models::kokoro(active_lang)?,
                    backend: SpeakerBackend::Kokoro {
                        voice: chosen.reply(),
                        gender: chosen.gender,
                        configured_lang,
                        active_lang,
                    },
                })
            }
        }
    }

    fn generate(
        &mut self,
        text: &str,
        speed: f32,
        user_speed: f32,
        silence_scale: f32,
        pocket_temperature: f32,
    ) -> Result<(NonZeroU32, Vec<f32>)> {
        let is_pocket = matches!(self.backend, SpeakerBackend::Pocket { .. });
        let config = match &mut self.backend {
            SpeakerBackend::Pocket { reference } => {
                let mut extra = HashMap::new();
                extra.insert(
                    "max_reference_audio_len".to_string(),
                    serde_json::json!(10.0),
                );
                extra.insert(
                    "temperature".to_string(),
                    serde_json::json!(pocket_temperature),
                );
                GenerationConfig {
                    silence_scale,
                    speed: 1.0,
                    reference_audio: Some(reference.0.clone()),
                    reference_sample_rate: reference.1,
                    extra: Some(extra),
                    ..Default::default()
                }
            }
            SpeakerBackend::Kokoro {
                voice,
                gender,
                configured_lang,
                active_lang,
            } => {
                let target_lang = super::models::detect_spoken_language(text)
                    .and_then(super::models::kokoro_supported_lang)
                    .or(*configured_lang)
                    .unwrap_or(*active_lang);
                if super::models::kokoro_espeak_lang(target_lang)
                    == super::models::kokoro_espeak_lang(active_lang)
                {
                    *active_lang = target_lang;
                } else {
                    match super::models::kokoro(target_lang) {
                        Ok(next_tts) => {
                            self.tts = next_tts;
                            *active_lang = target_lang;
                        }
                        Err(error) => {
                            log::warn!(
                                "could not switch Kokoro to {target_lang}, keeping {active_lang}: {error:#}"
                            );
                        }
                    }
                }
                let sid = super::models::kokoro_sid_for_language(active_lang, voice, *gender);
                GenerationConfig {
                    silence_scale,
                    sid,
                    speed,
                    ..Default::default()
                }
            }
        };
        let audio = self
            .tts
            .generate_with_config(text, &config, None::<fn(&[f32], f32) -> bool>)
            .context("Could not synthesize reply")?;
        let rate = NonZeroU32::try_from(u32::try_from(audio.sample_rate())?)?;
        // Never DSP time-stretch Pocket TTS at 1x speed; preserve raw neural audio unless the user
        // explicitly changed the Speed setting.
        let samples = if is_pocket && (user_speed - 1.0).abs() > 0.01 {
            time_stretch_mono(audio.samples(), rate.get(), user_speed)
        } else {
            audio.samples().to_vec()
        };
        Ok((rate, samples))
    }
}
