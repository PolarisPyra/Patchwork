use std::collections::VecDeque;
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
use patchwork_client::local::core::settings::{ReplyVoice, VoiceSettings};
use sherpa_onnx::{GenerationConfig, OfflineTts, OnlineRecognizer};
use unicode_segmentation::UnicodeSegmentation as _;

const RATE: u32 = 48_000;
pub(crate) const FRAME: Duration = Duration::from_millis(50);
/// The loudest sample, on a scale of 32768, that still counts as a silent microphone.
const SILENCE: f32 = 3.;
/// How many listening frames of pure silence pass before the user is told to check the microphone.
const SILENT_FRAMES: u32 = 60;
/// How loud the user has to be, from 0 to 1, to count as talking over the agent.
const DUCK_AT: f32 = 0.35;
/// How loud the agent's echo can be at the microphone, against its own playback level.
const ECHO: f32 = 0.6;
/// The share of its volume the agent keeps while the user talks over it.
const DUCKED: f32 = 0.25;
/// How long the agent stays quiet after the user last talked over it.
const DUCK_HOLD: Duration = Duration::from_millis(700);
/// How much of the way to its new volume the agent moves each frame.
const DUCK_EASE: f32 = 0.4;
/// How long the user talks over the agent before it stops for them.
const TALK_OVER: Duration = Duration::from_millis(1200);
/// The steps and their length that a cut-short reply fades out over.
const FADE_STEPS: u16 = 4;
const FADE_STEP: Duration = Duration::from_millis(40);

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
    Error(String),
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
    pub replies: Sender<Option<String>>,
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
                        .try_for_each(|pack| pack.install(&worker.stop, &worker.tx).map(|_| ())),
                    Job::Read(text) => worker.run(&mut rx, Some(&text)),
                    Job::Typed => Speaker::load(&worker).and_then(|voice| {
                        worker.tx.send(Event::Status(Phase::Waiting))?;
                        worker.read_reply(&voice, &mut rx, false)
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
    (microphone_names(), tidy(outputs))
}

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

fn phrases(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        text = text.trim_start();
        if text.is_empty() {
            return None;
        }
        let end = phrase_break(text).unwrap_or(text.len());
        let (phrase, remaining) = text.split_at(end);
        text = remaining;
        Some(phrase.trim_end())
    })
}

pub(crate) fn prose(markdown: &str) -> String {
    use pulldown_cmark::{Parser, Event, Tag, TagEnd};
    let mut code = false;
    let mut text = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Text(s) | Event::Code(s) if !code => text.push_str(&s),
            Event::SoftBreak => text.push(' '),
            Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => text.push('\n'),
            _ => {}
        }
    }
    text.replace('\0', "")
}

impl Worker {
    fn run(&self, replies: &mut Receiver<Option<String>>, playback: Option<&str>) -> Result<()> {
        if let Some(reply) = playback {
            let voice = Speaker::load(self)?;
            let text = prose(reply);
            ensure!(!text.trim().is_empty(), "This reply has no spoken text");
            return self.speak(&voice, std::iter::once(text), false);
        }
        drop(self.microphone()?);
        let voice = Speaker::load(self)?;
        let recognizer = super::models::recognizer(self.settings.pause_ms, &self.stop, &self.tx)?;
        while !self.stop.load(Ordering::Relaxed) {
            self.skip.store(false, Ordering::Relaxed);
            match self.listen(&recognizer, self.microphone()?, None)? {
                Heard::Said(text) => self.tx.send(Event::Transcript(text))?,
                Heard::Typed => {}
                Heard::Reopen => continue,
                Heard::Stopped => break,
            }
            self.read_reply(&voice, replies, true)?;
            if self.stop.load(Ordering::Relaxed) || !self.settings.hands_free {
                break;
            }
        }
        Ok(())
    }

    /// Listens for one thing said and sends its words.
    ///
    /// For `language` other than English the live English model only finds where speech starts
    /// and pauses; Whisper then writes down what was said in that language.
    fn transcribe(&self, language: Option<&str>) -> Result<()> {
        let recognizer = super::models::recognizer(self.settings.pause_ms, &self.stop, &self.tx)?;
        let whisper = language
            .filter(|language| *language != "en")
            .map(|language| super::models::whisper(language, &self.stop, &self.tx))
            .transpose()?;
        let mut said = Vec::new();
        loop {
            let record = whisper.as_ref().map(|_| &mut said);
            match self.listen(&recognizer, self.microphone()?, record)? {
                Heard::Said(text) => {
                    let text = match &whisper {
                        Some(whisper) => {
                            self.tx.send(Event::Status(Phase::Waiting))?;
                            let stream = whisper.create_stream();
                            stream.accept_waveform(RATE as i32, &said);
                            whisper.decode(&stream);
                            stream
                                .get_result()
                                .map(|result| result.text.trim().to_owned())
                                .unwrap_or_default()
                        }
                        None => text,
                    };
                    if text.is_empty() {
                        said.clear();
                        continue;
                    }
                    self.tx.send(Event::Transcript(text))?;
                    return Ok(());
                }
                Heard::Reopen | Heard::Typed => {}
                Heard::Stopped => return Ok(()),
            }
        }
    }

    fn microphone(&self) -> Result<Microphone> {
        open_microphone(self.mic.name().as_deref())
    }

    /// Speaks the reply arriving on `replies`, until it ends.
    ///
    /// `monitor` listens on the microphone meanwhile, so the agent's voice drops while the user
    /// talks over it.
    fn read_reply(
        &self,
        voice: &Speaker,
        replies: &mut Receiver<Option<String>>,
        monitor: bool,
    ) -> Result<()> {
        let mut chunks = std::iter::from_fn(move || replies.recv().ok().flatten()).peekable();
        if chunks.peek().is_some() {
            self.tx.send(Event::Status(Phase::Synthesizing))?;
            self.speak(voice, chunks, monitor)?;
        }
        Ok(())
    }

    /// Keeps `heard` at the microphone's loudness, from 0 to 1, until `done` is set.
    fn monitor(&self, mic: Microphone, heard: &AtomicU32, done: &AtomicBool) {
        let Some(rate) = NonZeroU32::new(RATE) else {
            return;
        };
        let mut mic = UniformSourceIterator::new(mic, NonZeroU16::MIN, rate);
        let mut samples = vec![0.; RATE as usize / 20];
        while !done.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed) {
            for sample in &mut samples {
                let Some(next) = mic.next() else {
                    return;
                };
                *sample = next;
            }
            heard.store(level(&samples).to_bits(), Ordering::Relaxed);
        }
    }

    /// Listens until something is said, then returns its words.
    ///
    /// With `record`, the sound of what was said is kept there too, and no captions are shown,
    /// since another recognizer will write the words.
    fn listen(
        &self,
        recognizer: &OnlineRecognizer,
        mic: Microphone,
        mut record: Option<&mut Vec<f32>>,
    ) -> Result<Heard> {
        if let Some(record) = record.as_deref_mut() {
            record.clear();
        }
        if self.typed.swap(false, Ordering::Relaxed) {
            return Ok(Heard::Typed);
        }
        self.mic.changed.store(false, Ordering::Relaxed);
        let mic = UniformSourceIterator::new(
            mic,
            NonZeroU16::MIN,
            NonZeroU32::new(RATE).context("Invalid sample rate")?,
        );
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
            for block in samples.chunks_exact_mut(input.len()) {
                for sample in &mut input {
                    *sample = mic.next().context("Your microphone was disconnected.")? * 32768.;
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
            // Letting go of the microphone sends what was said, without waiting for a pause.
            let holding = self.holding.load(Ordering::Relaxed);
            if was_holding && !holding {
                while recognizer.is_ready(&stream) {
                    recognizer.decode(&stream);
                }
                let heard = recognizer
                    .get_result(&stream)
                    .map(|result| result.text.trim().to_lowercase())
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| std::mem::take(&mut previous));
                if !heard.is_empty() {
                    self.publish_level(0.);
                    return Ok(Heard::Said(heard));
                }
            }
            was_holding = holding;
            let is_muted = self.muted.load(Ordering::Relaxed);
            if is_muted {
                if !was_muted {
                    was_muted = true;
                    previous.clear();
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
                stream = recognizer.create_stream();
                if let Some(record) = record.as_deref_mut() {
                    record.clear();
                }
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
            stream.accept_waveform(RATE as i32, &samples);
            if let Some(record) = record.as_deref_mut() {
                record.extend_from_slice(&samples);
            }
            if !recognizer.is_ready(&stream) {
                if self.skip.swap(false, Ordering::Relaxed) && !previous.is_empty() {
                    self.publish_level(0.);
                    return Ok(Heard::Said(previous));
                }
                continue;
            }
            while recognizer.is_ready(&stream) {
                recognizer.decode(&stream);
            }
            let result = recognizer
                .get_result(&stream)
                .context("Speech recognition failed")?;
            let text = result.text.trim().to_lowercase();
            if self.skip.swap(false, Ordering::Relaxed) && !text.is_empty() {
                self.publish_level(0.);
                return Ok(Heard::Said(text));
            }
            if !holding && recognizer.is_endpoint(&stream) {
                if text.is_empty() {
                    stream = recognizer.create_stream();
                    previous.clear();
                    if let Some(record) = record.as_deref_mut() {
                        record.clear();
                    }
                    continue;
                }
                self.publish_level(0.);
                return Ok(Heard::Said(text));
            }
            if text != previous {
                if record.is_none() {
                    self.tx.send(Event::Caption(text.clone()))?;
                }
                previous = text;
            }
        }
        self.publish_level(0.);
        Ok(Heard::Stopped)
    }

    fn speak(
        &self,
        voice: &Speaker,
        chunks: impl Iterator<Item = String> + Send,
        monitor: bool,
    ) -> Result<()> {
        let mut output = speakers(self.settings.speakers.as_deref())?;
        output.log_on_drop(false);

        let player = Player::connect_new(output.mixer());
        player.set_volume(f32::from(self.settings.volume) / 100.);
        let heard = AtomicU32::new(0.0_f32.to_bits());
        let done = AtomicBool::new(false);
        // Without a microphone to follow, the agent simply speaks at full volume.
        let mic = monitor.then(|| self.microphone().ok()).flatten();
        thread::scope(|scope| -> Result<()> {
            let listening = mic.map(|mic| {
                let (heard, done) = (&heard, &done);
                scope.spawn(move || self.monitor(mic, heard, done))
            });
            let (ready, playback) = mpsc::sync_channel(0);
            let synthesis = thread::Builder::new()
                .name("patchwork-speech".into())
                .spawn_scoped(scope, move || -> Result<()> {
                    for text in chunks {
                        if self.interrupted() {
                            continue;
                        }
                        for line in text.unicode_sentences().flat_map(phrases) {
                            if self.interrupted() {
                                break;
                            }
                            let audio = voice.generate(line)?;
                            if ready.send((line.to_owned(), audio)).is_err() {
                                return Ok(());
                            }
                        }
                    }
                    Ok(())
                })?;
            let outcome = self.play_queue(&player, playback, listening.is_some().then_some(&heard));
            done.store(true, Ordering::Relaxed);
            outcome?;
            synthesis
                .join()
                .map_err(|_panic| anyhow::anyhow!("Speech synthesis stopped unexpectedly"))?
        })
    }

    /// Plays each phrase as it is ready, until the reply ends or is cut short.
    ///
    /// With `heard`, the user's loudness, the agent's voice drops while the user talks over it,
    /// and stops for them once they keep talking.
    fn play_queue(
        &self,
        player: &Player,
        playback: Receiver<Speech>,
        heard: Option<&AtomicU32>,
    ) -> Result<()> {
        let mut cues = VecDeque::<Cue>::with_capacity(2);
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
                if let Some(heard) = heard {
                    let mine = f32::from_bits(heard.load(Ordering::Relaxed));
                    // The agent's own voice reaches the microphone too, so the user has to be
                    // louder than its echo would be.
                    let talking = !self.muted.load(Ordering::Relaxed)
                        && mine > DUCK_AT.max(rms * volume * ECHO);
                    let now = Instant::now();
                    if talking {
                        talked = Some(now);
                        let since = *talking_since.get_or_insert(now);
                        if now - since >= TALK_OVER {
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

struct Speaker {
    tts: OfflineTts,
    sid: i32,
    speed: f32,
}

impl Speaker {
    fn load(worker: &Worker) -> Result<Self> {
        let sid = match &worker.settings.reply {
            ReplyVoice::Blend => 0,
            ReplyVoice::Nicole => 2,
            ReplyVoice::Sarah => 3,
            ReplyVoice::Sky => 4,
            ReplyVoice::Adam => 5,
            ReplyVoice::Emma => 7,
            ReplyVoice::Isabella => 8,
            ReplyVoice::George => 9,
            ReplyVoice::Lewis => 10,
            ReplyVoice::Bella => 1,
            ReplyVoice::Michael => 6,
        };
        Ok(Self {
            tts: super::models::voice(&worker.stop, &worker.tx)?,
            sid,
            speed: f32::from(worker.settings.speed) / 100.,
        })
    }

    fn generate(&self, text: &str) -> Result<(NonZeroU32, Vec<f32>)> {
        let audio = self
            .tts
            .generate_with_config(
                text,
                &GenerationConfig {
                    sid: self.sid,
                    speed: 0.96 * self.speed,
                    ..Default::default()
                },
                None::<fn(&[f32], f32) -> bool>,
            )
            .context("Could not synthesize reply")?;
        let rate = NonZeroU32::try_from(u32::try_from(audio.sample_rate())?)?;
        Ok((rate, audio.samples().to_vec()))
    }
}
