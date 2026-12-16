use std::fs;
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest as _, Sha256};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineTts, OfflineTtsConfig, OnlineRecognizer,
    OnlineRecognizerConfig,
};

use super::engine::{Event, Phase};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pack {
    Recognition,
    Voices,
    /// Whisper, which dictates in languages other than English.
    Whisper,
}
impl Pack {
    fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Recognition => (
                "asr-models",
                "sherpa-onnx-streaming-zipformer-en-2023-06-26",
                "639e25b578e9e997131402199419c13a941f8e4e198e2da1ce57dbf5cf401282",
            ),
            Self::Whisper => (
                "asr-models",
                "sherpa-onnx-whisper-base",
                "911b2083efd7c0dca2ac3b358b75222660dc09fb716d64fbfc417ba6c99ff3de",
            ),
            Self::Voices => (
                "tts-models",
                "kokoro-en-v0_19",
                "912804855a04745fa77a30be545b3f9a5d15c4d66db00b88cbcd4921df605ac7",
            ),
        }
    }
    fn path(self) -> Result<PathBuf> {
        Ok(dirs::cache_dir()
            .context("No cache directory")?
            .join("patchwork/voice")
            .join(self.info().1))
    }
    pub(crate) fn installed(self) -> bool {
        self.path().is_ok_and(|p| {
            if self == Self::Whisper {
                return [
                    "base-tokens.txt",
                    "base-encoder.int8.onnx",
                    "base-decoder.int8.onnx",
                ]
                .iter()
                .all(|f| p.join(f).is_file());
            }
            p.join("tokens.txt").is_file()
                && match self {
                    Self::Recognition => ["encoder", "decoder", "joiner"].iter().all(|id| {
                        p.join(format!("{id}-epoch-99-avg-1-chunk-16-left-128.int8.onnx"))
                            .is_file()
                    }),
                    Self::Voices | Self::Whisper => {
                        ["model.onnx", "voices.bin", "espeak-ng-data/phondata"]
                            .iter()
                            .all(|f| p.join(f).is_file())
                    }
                }
        })
    }
    pub(crate) fn folder() -> Result<PathBuf> {
        Ok(Self::Voices
            .path()?
            .parent()
            .context("Missing cache directory")?
            .to_owned())
    }
    pub(crate) fn disk_size(self) -> u64 {
        self.path().map_or(0, |path| size(&path))
    }
    pub(crate) fn remove(self) -> Result<()> {
        let path = self.path()?;
        if path.is_dir() {
            fs::remove_dir_all(&path)
                .with_context(|| format!("Could not remove {}", path.display()))?;
        }
        Ok(())
    }
    pub(super) fn install(
        self,
        stop: &AtomicBool,
        events: &std::sync::mpsc::Sender<Event>,
    ) -> Result<PathBuf> {
        let (group, name, digest) = self.info();
        let path = self.path()?;
        let cache = path.parent().context("Missing cache directory")?;
        if self.installed() {
            return Ok(path);
        }
        fs::create_dir_all(cache)?;
        events.send(Event::Status(Phase::Downloading))?;
        let url = format!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/{group}/{name}.tar.bz2"
        );
        let response = ureq::get(url)
            .config()
            .timeout_global(Some(std::time::Duration::from_secs(600)))
            .build()
            .call()
            .context(
                "Couldn't download the voice packs. Check your internet connection and try again.",
            )?;
        let total = response.body().content_length().filter(|size| *size > 0);
        let source = response.into_body().into_reader();
        let mut downloaded = 0u64;
        let mut last_percent = 0;
        let mut reader = source.take(320_000_000);
        let mut file = tempfile::tempfile_in(cache)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 65536];
        loop {
            ensure!(!stop.load(Ordering::Relaxed), "Download canceled");
            let count = reader
                .read(&mut buffer)
                .context("The download stopped. Check your internet connection and try again.")?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            file.write_all(&buffer[..count])?;
            downloaded += count as u64;
            if let Some(total) = total {
                let percent = downloaded * 100 / total;
                if percent > last_percent {
                    let label = if group == "asr-models" {
                        "Recognition"
                    } else {
                        "Voice"
                    };
                    events.send(Event::Caption(format!("{label} {percent}%")))?;
                    last_percent = percent;
                }
            }
        }
        ensure!(
            format!("{:x}", hash.finalize()) == digest,
            "The download was damaged. Try again."
        );
        events.send(Event::Status(Phase::Preparing))?;
        file.rewind()?;
        let staging = tempfile::tempdir_in(cache)?;
        let mut archive = tar::Archive::new(bzip2::read::BzDecoder::new(file));
        for entry in archive.entries()? {
            ensure!(!stop.load(Ordering::Relaxed), "Voice mode ended");
            let mut entry = entry?;
            let item = entry.path()?;
            if item.ends_with("tokens.txt")
                || item.to_string_lossy().ends_with("-tokens.txt")
                || item.ends_with("model.onnx")
                || item.ends_with("voices.bin")
                || item.ends_with("LICENSE")
                || item.starts_with(std::path::Path::new(name).join("espeak-ng-data"))
                || item.to_string_lossy().ends_with(".int8.onnx")
            {
                entry.unpack_in(staging.path())?;
            }
        }
        if let Err(error) = fs::rename(staging.path().join(name), &path)
            && !path.is_dir()
        {
            return Err(error.into());
        }
        ensure!(self.installed(), "Incomplete model in {}", path.display());
        Ok(path)
    }
}

pub(super) fn recognizer(
    pause_ms: u16,
    stop: &AtomicBool,
    events: &std::sync::mpsc::Sender<Event>,
) -> Result<OnlineRecognizer> {
    let input = Pack::Recognition.install(stop, events)?;
    events.send(Event::Status(Phase::Starting))?;
    let mut asr = OnlineRecognizerConfig {
        enable_endpoint: true,
        rule1_min_trailing_silence: 60.,
        rule2_min_trailing_silence: f32::from(pause_ms.clamp(200, 3000)) / 1000.,
        rule3_min_utterance_length: 120.,
        decoding_method: Some("greedy_search".into()),
        ..Default::default()
    };
    let model = |part: &str| {
        Some(
            input
                .join(format!("{part}-epoch-99-avg-1-chunk-16-left-128.int8.onnx"))
                .display()
                .to_string(),
        )
    };
    asr.model_config.transducer.encoder = model("encoder");
    asr.model_config.transducer.decoder = model("decoder");
    asr.model_config.transducer.joiner = model("joiner");
    asr.model_config.tokens = Some(input.join("tokens.txt").display().to_string());
    asr.model_config.num_threads = 2;
    let recognizer = OnlineRecognizer::create(&asr).context("Could not load speech recognition")?;
    Ok(recognizer)
}
/// Loads Whisper to dictate in `language`, a Whisper code, or any language when it is `auto`.
pub(super) fn whisper(
    language: &str,
    stop: &AtomicBool,
    events: &std::sync::mpsc::Sender<Event>,
) -> Result<OfflineRecognizer> {
    let input = Pack::Whisper.install(stop, events)?;
    events.send(Event::Status(Phase::Starting))?;
    let mut asr = OfflineRecognizerConfig {
        decoding_method: Some("greedy_search".into()),
        ..Default::default()
    };
    let file = |name: &str| Some(input.join(name).display().to_string());
    asr.model_config.whisper.encoder = file("base-encoder.int8.onnx");
    asr.model_config.whisper.decoder = file("base-decoder.int8.onnx");
    // A regional code such as `pt-BR` uses its base language; Whisper has no regional variants.
    let base = language.split('-').next().unwrap_or(language);
    asr.model_config.whisper.language = (base != "auto").then(|| base.to_owned());
    asr.model_config.whisper.task = Some("transcribe".into());
    asr.model_config.whisper.tail_paddings = -1;
    asr.model_config.tokens = file("base-tokens.txt");
    asr.model_config.num_threads = 2;
    OfflineRecognizer::create(&asr).context("Could not load dictation in that language")
}

pub(super) fn voice(
    stop: &AtomicBool,
    events: &std::sync::mpsc::Sender<Event>,
) -> Result<OfflineTts> {
    let output = Pack::Voices.install(stop, events)?;
    events.send(Event::Status(Phase::Synthesizing))?;
    let mut tts = OfflineTtsConfig {
        max_num_sentences: 1,
        silence_scale: 0.2,
        ..Default::default()
    };
    tts.model.num_threads = 2;
    tts.model.kokoro.model = Some(output.join("model.onnx").display().to_string());
    tts.model.kokoro.voices = Some(output.join("voices.bin").display().to_string());
    tts.model.kokoro.tokens = Some(output.join("tokens.txt").display().to_string());
    tts.model.kokoro.data_dir = Some(output.join("espeak-ng-data").display().to_string());
    OfflineTts::create(&tts).context("Could not load Kokoro voices")
}

fn size(path: &std::path::Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| size(&entry.path()))
        .sum()
}
