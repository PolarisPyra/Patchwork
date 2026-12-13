use std::collections::VecDeque;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::{
    Arc,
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

type Speech = (String, (NonZeroU32, Vec<f32>));

struct Cue {
    caption: Option<String>,
    levels: Vec<f32>,
    timeout: Duration,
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
    Error(String),
}

pub(crate) struct Audio {
    pub events: Receiver<Event>,
    pub replies: Sender<Option<String>>,
    pub skip: Arc<AtomicBool>,
    pub muted: Arc<AtomicBool>,
    pub live_level: Arc<AtomicU32>,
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
    Dictate,
    Read(String),
    Typed,
    Conversation,
}

impl Audio {
    pub fn start(job: Job, settings: VoiceSettings) -> Result<Self> {
        let (tx, events) = mpsc::channel();
        let (replies, mut rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let skip = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let live_level = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let worker = Worker {
            settings,
            tx,
            stop: Arc::clone(&stop),
            skip: Arc::clone(&skip),
            muted: Arc::clone(&muted),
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
                        worker.read_reply(&voice, &mut rx)
                    }),
                    Job::Conversation => worker.run(&mut rx, None),
                    Job::Test | Job::Dictate => worker.transcribe(),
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
            live_level,
            stop,
        })
    }
}

struct Worker {
    settings: VoiceSettings,
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
    skip: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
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

fn speakers(name: Option<&str>) -> Result<rodio::stream::MixerDeviceSink> {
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

pub(crate) fn devices() -> (Vec<String>, Vec<String>) {
    use rodio::cpal::traits::HostTrait as _;
    let tidy = |mut names: Vec<String>| {
        names.sort();
        names.dedup();
        names
    };
    let inputs = rodio::microphone::available_inputs()
        .map(|inputs| inputs.iter().map(ToString::to_string).collect())
        .unwrap_or_default();
    let outputs = rodio::cpal::default_host()
        .output_devices()
        .map(|devices| devices.filter_map(|d| device_name(&d)).collect())
        .unwrap_or_default();
    (tidy(inputs), tidy(outputs))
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

pub(super) fn prose(markdown: &str) -> String {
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
            return self.speak(&voice, std::iter::once(text));
        }
        drop(self.microphone()?);
        let voice = Speaker::load(self)?;
        let recognizer = super::models::recognizer(self.settings.pause_ms, &self.stop, &self.tx)?;
        while !self.stop.load(Ordering::Relaxed) {
            self.skip.store(false, Ordering::Relaxed);
            let Some(text) = self.listen(&recognizer, self.microphone()?)? else {
                break;
            };
            self.tx.send(Event::Transcript(text))?;
            self.read_reply(&voice, replies)?;
            if self.stop.load(Ordering::Relaxed) || !self.settings.hands_free {
                break;
            }
        }
        Ok(())
    }

    fn transcribe(&self) -> Result<()> {
        let recognizer = super::models::recognizer(self.settings.pause_ms, &self.stop, &self.tx)?;
        if let Some(text) = self.listen(&recognizer, self.microphone()?)? {
            self.tx.send(Event::Transcript(text))?;
        }
        Ok(())
    }

    fn microphone(&self) -> Result<Microphone> {
        let builder = MicrophoneBuilder::new();
        let chosen = self.settings.microphone.as_deref().and_then(|name| {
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

    fn read_reply(&self, voice: &Speaker, replies: &mut Receiver<Option<String>>) -> Result<()> {
        let mut chunks = std::iter::from_fn(move || replies.recv().ok().flatten()).peekable();
        if chunks.peek().is_some() {
            self.tx.send(Event::Status(Phase::Synthesizing))?;
            self.speak(voice, chunks)?;
        }
        Ok(())
    }

    fn listen(&self, recognizer: &OnlineRecognizer, mic: Microphone) -> Result<Option<String>> {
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
        while !self.stop.load(Ordering::Relaxed) {
            for block in samples.chunks_exact_mut(input.len()) {
                for sample in &mut input {
                    *sample = mic.next().context("Your microphone was disconnected.")? * 32768.;
                }
                if self.settings.noise_suppression {
                    denoiser.process_frame(block, &input);
                } else {
                    block.copy_from_slice(&input);
                }
            }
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
                previous.clear();
                stream = recognizer.create_stream();
                self.tx.send(Event::Status(Phase::Listening))?;
            }
            for sample in &mut samples {
                *sample /= 32768.;
            }
            let rms = level(&samples);
            self.publish_level(rms);
            self.tx.send(Event::Level(rms))?;
            stream.accept_waveform(RATE as i32, &samples);
            if !recognizer.is_ready(&stream) {
                if self.skip.swap(false, Ordering::Relaxed) && !previous.is_empty() {
                    self.publish_level(0.);
                    return Ok(Some(previous));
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
                return Ok(Some(text));
            }
            if recognizer.is_endpoint(&stream) {
                if text.is_empty() {
                    stream = recognizer.create_stream();
                    previous.clear();
                    continue;
                }
                self.publish_level(0.);
                return Ok(Some(text));
            }
            if text != previous {
                self.tx.send(Event::Caption(text.clone()))?;
                previous = text;
            }
        }
        self.publish_level(0.);
        Ok(None)
    }

    fn speak(&self, voice: &Speaker, chunks: impl Iterator<Item = String> + Send) -> Result<()> {
        let mut output = speakers(self.settings.speakers.as_deref())?;
        output.log_on_drop(false);

        let player = Player::connect_new(output.mixer());
        player.set_volume(f32::from(self.settings.volume) / 100.);
        thread::scope(|scope| -> Result<()> {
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
            self.play_queue(&player, playback)?;
            synthesis
                .join()
                .map_err(|_panic| anyhow::anyhow!("Speech synthesis stopped unexpectedly"))?
        })
    }

    fn play_queue(&self, player: &Player, playback: Receiver<Speech>) -> Result<()> {
        let mut cues = VecDeque::<Cue>::with_capacity(2);
        let mut started = Instant::now();
        let mut finished = false;
        loop {
            if self.interrupted() {
                player.stop();
                self.publish_level(0.);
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
                let index = player.get_pos().as_millis() / FRAME.as_millis();
                let rms = cue.levels.get(index as usize).copied().unwrap_or_default();
                self.publish_level(rms);
                self.tx.send(Event::Level(rms))?;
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
                    cues.push_back(Cue {
                        caption: Some(line),
                        levels: samples.chunks(frame).map(level).collect(),
                        timeout: Duration::from_secs_f64(
                            samples.len() as f64 / f64::from(rate.get()),
                        ) + Duration::from_secs(5),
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
