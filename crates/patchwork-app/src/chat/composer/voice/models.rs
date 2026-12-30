use std::fs;
use std::io::{Read, Seek, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use patchwork_client::local::core::settings::{ReplyVoice, VoiceEngine, VoiceGender};
use sha2::{Digest as _, Sha256};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineTts, OfflineTtsConfig, OnlineRecognizer,
    OnlineRecognizerConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector, Wave,
};

use super::engine::{Event, Phase};

/// Metadata describing one built-in voice for a TTS engine.
#[derive(Clone, Copy)]
pub(crate) struct VoiceOption {
    pub(crate) voice: &'static ReplyVoice,
    pub(crate) engine: VoiceEngine,
    pub(crate) gender: VoiceGender,
    pub(crate) name: &'static str,
    pub(crate) detail: &'static str,
}

impl VoiceOption {
    pub(crate) fn reply(&self) -> ReplyVoice {
        self.voice.clone()
    }
}

/// Plain-language summary for each downloadable TTS engine: `(name, best_at, size_label)`.
pub(crate) fn engine_info(engine: VoiceEngine) -> (&'static str, &'static str, &'static str) {
    match engine {
        VoiceEngine::Pocket => (
            "Pocket TTS",
            "Fast, natural English cadence and expressive inflection",
            "160 MB",
        ),
        VoiceEngine::Kokoro => (
            "Kokoro v1.0",
            "American and British accents with multilingual voices",
            "333 MB",
        ),
    }
}

const VOICES: &[VoiceOption] = &[
    // Pocket TTS voices (bundled and Kyutai CC0 / CC-BY-4.0 presets)
    VoiceOption {
        voice: &ReplyVoice::Bria,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Female,
        name: "Bria",
        detail: "Female, clear neutral",
    },
    VoiceOption {
        voice: &ReplyVoice::Eponine,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Female,
        name: "Loona",
        detail: "Female, bright conversational",
    },
    VoiceOption {
        voice: &ReplyVoice::Fantine,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Female,
        name: "Fantine",
        detail: "Female, crisp British",
    },
    VoiceOption {
        voice: &ReplyVoice::Cosette,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Female,
        name: "Cosette",
        detail: "Female, warm British",
    },
    VoiceOption {
        voice: &ReplyVoice::Alba,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Male,
        name: "Alba",
        detail: "Male, warm casual",
    },
    VoiceOption {
        voice: &ReplyVoice::Marius,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Male,
        name: "Marius",
        detail: "Male, warm American",
    },
    VoiceOption {
        voice: &ReplyVoice::Javert,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Male,
        name: "Javert",
        detail: "Male, articulate British",
    },
    VoiceOption {
        voice: &ReplyVoice::Jean,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Male,
        name: "Jean",
        detail: "Male, calm British",
    },
    VoiceOption {
        voice: &ReplyVoice::Charles,
        engine: VoiceEngine::Pocket,
        gender: VoiceGender::Male,
        name: "Charles",
        detail: "Male, deep British",
    },
    // Kokoro v1.0 voices (Apache 2.0)
    VoiceOption {
        voice: &ReplyVoice::Heart,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Heart",
        detail: "American English, female, warm",
    },
    VoiceOption {
        voice: &ReplyVoice::Bella,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Bella",
        detail: "American English, female",
    },
    VoiceOption {
        voice: &ReplyVoice::Nova,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Nova",
        detail: "American English, female, clear",
    },
    VoiceOption {
        voice: &ReplyVoice::Sarah,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Sarah",
        detail: "American English, female",
    },
    VoiceOption {
        voice: &ReplyVoice::Nicole,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Nicole",
        detail: "American English, female, soft",
    },
    VoiceOption {
        voice: &ReplyVoice::Sky,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Sky",
        detail: "American English, female",
    },
    VoiceOption {
        voice: &ReplyVoice::River,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "River",
        detail: "American English, neutral",
    },
    VoiceOption {
        voice: &ReplyVoice::Alice,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Alice",
        detail: "British English, female",
    },
    VoiceOption {
        voice: &ReplyVoice::Emma,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Emma",
        detail: "British English, female",
    },
    VoiceOption {
        voice: &ReplyVoice::Isabella,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Female,
        name: "Isabella",
        detail: "British English, female",
    },
    VoiceOption {
        voice: &ReplyVoice::Michael,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Michael",
        detail: "American English, male",
    },
    VoiceOption {
        voice: &ReplyVoice::Liam,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Liam",
        detail: "American English, male, crisp",
    },
    VoiceOption {
        voice: &ReplyVoice::Onyx,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Onyx",
        detail: "American English, male, deep",
    },
    VoiceOption {
        voice: &ReplyVoice::Adam,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Adam",
        detail: "American English, male",
    },
    VoiceOption {
        voice: &ReplyVoice::Daniel,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Daniel",
        detail: "British English, male",
    },
    VoiceOption {
        voice: &ReplyVoice::Fable,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Fable",
        detail: "British English, male, warm",
    },
    VoiceOption {
        voice: &ReplyVoice::George,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "George",
        detail: "British English, male",
    },
    VoiceOption {
        voice: &ReplyVoice::Lewis,
        engine: VoiceEngine::Kokoro,
        gender: VoiceGender::Male,
        name: "Lewis",
        detail: "British English, male",
    },
];

/// Returns all voices for `engine`, optionally filtered by `gender`.
pub(crate) fn catalog(engine: VoiceEngine, gender: VoiceGender) -> Vec<VoiceOption> {
    VOICES
        .iter()
        .copied()
        .filter(|item| {
            item.engine == engine && (gender == VoiceGender::All || item.gender == gender)
        })
        .collect()
}

/// Resolves `current` to a valid voice for `engine` and `gender`, falling back gracefully when
/// switching engines or loading legacy saved settings.
pub(crate) fn resolve_voice(
    engine: VoiceEngine,
    gender: VoiceGender,
    current: &ReplyVoice,
) -> VoiceOption {
    // Legacy `Blend` maps cleanly to Kokoro v1.0's `Heart`.
    let mapped = match current {
        ReplyVoice::Blend => &ReplyVoice::Heart,
        other => other,
    };
    if let Some(found) = VOICES
        .iter()
        .copied()
        .find(|item| item.engine == engine && item.voice == mapped)
        && (gender == VoiceGender::All || found.gender == gender)
    {
        return found;
    }
    // Preserve gender when switching engines if the user left the filter on All.
    let preferred_gender = if gender == VoiceGender::All {
        VOICES
            .iter()
            .find(|item| item.voice == mapped)
            .map_or(VoiceGender::Female, |item| item.gender)
    } else {
        gender
    };
    VOICES
        .iter()
        .copied()
        .find(|item| item.engine == engine && item.gender == preferred_gender)
        .or_else(|| VOICES.iter().copied().find(|item| item.engine == engine))
        .unwrap_or(VOICES[0])
}

/// Returns the base lowercase language tag (e.g. `"pt-BR"` -> `"pt"`).
pub(super) fn base_language(language: &str) -> String {
    language
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Normalizes a language tag to one of the languages Kokoro v1.0 natively speaks.
pub(super) fn kokoro_supported_lang(language: &str) -> Option<&'static str> {
    match base_language(language).as_str() {
        "en" => Some("en"),
        "es" => Some("es"),
        "fr" => Some("fr"),
        "hi" => Some("hi"),
        "it" => Some("it"),
        "ja" => Some("ja"),
        "pt" => Some("pt"),
        "zh" => Some("zh"),
        _ => None,
    }
}

/// Returns the `espeak-ng` language code needed by `kokoro-multi-lang-v1_0` for languages that
/// bypass the built-in English/Chinese lexicon frontend.
pub(super) fn kokoro_espeak_lang(language: &str) -> Option<&'static str> {
    match kokoro_supported_lang(language)? {
        "es" => Some("es"),
        "fr" => Some("fr"),
        "hi" => Some("hi"),
        "it" => Some("it"),
        "ja" => Some("ja"),
        "pt" => Some("pt"),
        _ => None,
    }
}

/// Kokoro v1.0 speaker id (`sid`) in `kokoro-multi-lang-v1_0`.
pub(crate) fn kokoro_sid(voice: &ReplyVoice) -> i32 {
    match voice {
        ReplyVoice::Bella => 2,
        ReplyVoice::Nicole => 6,
        ReplyVoice::Nova => 7,
        ReplyVoice::River => 8,
        ReplyVoice::Sarah => 9,
        ReplyVoice::Sky => 10,
        ReplyVoice::Adam => 11,
        ReplyVoice::Liam => 15,
        ReplyVoice::Michael => 16,
        ReplyVoice::Onyx => 17,
        ReplyVoice::Alice => 20,
        ReplyVoice::Emma => 21,
        ReplyVoice::Isabella => 22,
        ReplyVoice::Daniel => 24,
        ReplyVoice::Fable => 25,
        ReplyVoice::George => 26,
        ReplyVoice::Lewis => 27,
        _ => 3,
    }
}

/// Picks a Kokoro v1.0 speaker id matching `language` and preserving the chosen voice's gender.
///
/// Speaker indices match `speaker_names` embedded in `kokoro-multi-lang-v1_0/model.onnx`.
pub(super) fn kokoro_sid_for_language(
    language: &str,
    voice: &ReplyVoice,
    gender: VoiceGender,
) -> i32 {
    let male = gender == VoiceGender::Male;
    match kokoro_supported_lang(language) {
        Some("es") => {
            if male {
                29 // em_alex
            } else {
                28 // ef_dora
            }
        }
        Some("fr") => 30, // ff_siwis (only French speaker in Kokoro v1.0)
        Some("hi") => {
            if male {
                33 // hm_omega
            } else {
                31 // hf_alpha
            }
        }
        Some("it") => {
            if male {
                36 // im_nicola
            } else {
                35 // if_sara
            }
        }
        Some("ja") => {
            if male {
                41 // jm_kumo
            } else {
                37 // jf_alpha
            }
        }
        Some("pt") => {
            if male {
                43 // pm_alex
            } else {
                42 // pf_dora
            }
        }
        Some("zh") => {
            if male {
                50 // zm_yunxi
            } else {
                47 // zf_xiaoxiao
            }
        }
        _ => kokoro_sid(voice),
    }
}

/// Lightweight script and stopword detector for routing spoken replies to a language-matched TTS
/// voice. Returns `None` when text is too short or ambiguous so English prose never false-triggers.
pub(super) fn detect_spoken_language(text: &str) -> Option<&'static str> {
    let mut kana = 0usize;
    let mut cjk = 0usize;
    let mut devanagari = 0usize;
    let mut latin = 0usize;
    let mut es_marks = 0usize;
    let mut fr_marks = 0usize;
    let mut pt_marks = 0usize;

    for ch in text.chars() {
        match ch {
            '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' => kana += 1,
            '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' => cjk += 1,
            '\u{0900}'..='\u{097F}' => devanagari += 1,
            '¿' | '¡' | 'ñ' | 'Ñ' => {
                es_marks += 1;
                latin += 1;
            }
            'ã' | 'Ã' | 'õ' | 'Õ' => {
                pt_marks += 1;
                latin += 1;
            }
            'œ' | 'Œ' | 'ê' | 'Ê' | 'è' | 'È' | 'ù' | 'Ù' | 'â' | 'Â' | 'î' | 'Î' | 'ô' | 'Ô' =>
            {
                fr_marks += 1;
                latin += 1;
            }
            _ if ch.is_alphabetic() => latin += 1,
            _ => {}
        }
    }

    if kana >= 2 {
        return Some("ja");
    }
    if devanagari >= 3 && devanagari * 2 >= latin {
        return Some("hi");
    }
    if cjk >= 2 && cjk * 2 >= latin {
        return Some("zh");
    }
    if latin < 6 {
        return None;
    }

    let mut en = 0usize;
    let mut es = es_marks * 2;
    let mut fr = fr_marks;
    let mut pt = pt_marks * 2;
    let mut it = 0usize;

    for raw in text.split(|c: char| !c.is_alphabetic() && c != '\'') {
        if raw.len() < 2 {
            continue;
        }
        let word = raw.to_lowercase();
        if word.starts_with("c'")
            || word.starts_with("qu'")
            || word.starts_with("l'")
            || word.starts_with("d'")
            || word.starts_with("j'")
        {
            fr += 2;
        }
        match word.as_str() {
            "the" | "and" | "that" | "this" | "with" | "from" | "have" | "your" | "are" | "was"
            | "for" | "not" | "you" | "can" | "will" | "here" | "there" | "what" | "when"
            | "which" => en += 1,
            "los" | "las" | "una" | "pero" | "más" | "están" | "este" | "esta" | "también"
            | "puede" | "porque" | "hola" | "gracias" | "muy" | "sin" | "con" | "del" => es += 1,
            "les" | "des" | "dans" | "pour" | "pas" | "avec" | "vous" | "nous" | "très" | "est"
            | "sont" | "cette" | "bonjour" | "merci" | "aussi" | "tout" | "être" => {
                fr += 1;
            }
            "não" | "você" | "vocês" | "uma" | "também" | "isso" | "olá" | "obrigado"
            | "obrigada" | "pelo" | "pela" | "muito" | "aqui" | "agora" | "então" | "com" => {
                pt += 1;
            }
            "che" | "non" | "sono" | "della" | "delle" | "degli" | "questo" | "questa"
            | "anche" | "perché" | "più" | "ciao" | "grazie" | "tutto" | "molto" | "dove"
            | "quando" => it += 1,
            "mais" => {
                fr += 1;
                pt += 1;
            }
            "que" | "por" | "para" | "como" | "está" | "sobre" => {
                es += 1;
                pt += 1;
            }
            _ => {}
        }
    }

    let best = [("es", es), ("fr", fr), ("pt", pt), ("it", it)]
        .into_iter()
        .max_by_key(|&(_, score)| score)?;
    if best.1 >= 2 && best.1 > en {
        Some(best.0)
    } else if en >= 2 && en > best.1 {
        Some("en")
    } else {
        None
    }
}

/// Remote reference `.wav` clip for Pocket TTS preset voices (`None` for `Bria` and `Eponine`
/// / Loona, which ship inside the Pocket TTS archive under `test_wavs/`). All clips come from CC0
/// or CC-BY-4.0 sources and have been verified clean on FP32 Pocket TTS.
fn pocket_clip(voice: &ReplyVoice) -> Option<(&'static str, &'static str, &'static str)> {
    match voice {
        ReplyVoice::Fantine => Some((
            "fantine-v2.wav",
            "vctk/p228_023_enhanced.wav",
            "0a6de25cf12bf1540beb85979f306a92be81fecc051c547c5395e7e5237a3856",
        )),
        ReplyVoice::Cosette => Some((
            "cosette-v2.wav",
            "voice-zero/caro_davy.wav",
            "40c692c005a0268a7a5b6ebae348077d3dca6a86eb6b12bd36e343bbcd71b5f6",
        )),
        ReplyVoice::Alba => Some((
            "alba.wav",
            "alba-mackenna/casual.wav",
            "46264e83cb99115c3d210260e029117566d9c64f20266d10daa78107759ede3e",
        )),
        ReplyVoice::Marius => Some((
            "marius-v2.wav",
            "voice-zero/bill_boerst.wav",
            "be4815e4fb760ba1b78117545a260cce4a4c124c7657bc5c6127a0fef8ba661f",
        )),
        ReplyVoice::Javert => Some((
            "javert-v2.wav",
            "voice-zero/stuart_bell.wav",
            "00c7baeb2fb7a8c1c6198e045b5e853a7ccc04002a51a09b4be3dd7c96994f73",
        )),
        ReplyVoice::Jean => Some((
            "jean-v2.wav",
            "voice-zero/peter_yearsley.wav",
            "fbb3920fda7ae26a5a8b317ffcae1d55c0bd5d89d075205f5a52b1e924b83f51",
        )),
        ReplyVoice::Charles => Some((
            "charles.wav",
            "vctk/p254_023_enhanced.wav",
            "6b681a429198f16e378d53bccb08d06939da7b00144a7696111d4f8f76be7756",
        )),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Archive {
    group: &'static str,
    name: &'static str,
    digest: &'static str,
    label: &'static str,
    required: &'static [&'static str],
}

const POCKET_ARCHIVE: Archive = Archive {
    group: "tts-models",
    name: "sherpa-onnx-pocket-tts-2026-01-26",
    digest: "cb2eab02aa70db813129d6d601cd5134ab0fcf55b557d0ee12460f2332200321",
    label: "Pocket TTS",
    required: &[
        "lm_flow.onnx",
        "lm_main.onnx",
        "encoder.onnx",
        "decoder.onnx",
        "text_conditioner.onnx",
        "vocab.json",
        "token_scores.json",
        "test_wavs/bria.wav",
        "test_wavs/loona.wav",
    ],
};

const KOKORO_ARCHIVE: Archive = Archive {
    group: "tts-models",
    name: "kokoro-multi-lang-v1_0",
    digest: "60703707bc05ccd48d60e1eb723f38b07d6e474795a0b6a588d7220400e0f7a4",
    label: "Kokoro v1.0",
    required: &["model.onnx", "voices.bin", "tokens.txt"],
};

const KROKO_ARCHIVE: Archive = Archive {
    group: "asr-models",
    name: "sherpa-onnx-streaming-zipformer-en-kroko-2025-08-06",
    digest: "c8676e5ff9ac2a85296e53ee0fd4d5fb1db6770e7a7647166eeafe349ade6834",
    label: "Speech recognition",
    required: &["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"],
};

const WHISPER_ARCHIVE: Archive = Archive {
    group: "asr-models",
    name: "sherpa-onnx-whisper-base",
    digest: "911b2083efd7c0dca2ac3b358b75222660dc09fb716d64fbfc417ba6c99ff3de",
    label: "Dictation",
    required: &[
        "base-tokens.txt",
        "base-encoder.int8.onnx",
        "base-decoder.int8.onnx",
    ],
};

const SILERO_VAD_FILE: &str = "silero_vad.onnx";
const SILERO_VAD_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx";
const SILERO_VAD_DIGEST: &str = "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6";

pub(super) const VAD_RATE: u32 = 16_000;
pub(super) const VAD_WINDOW_SAMPLES: usize = 512;
pub(super) const VAD_MAX_SPEECH_SECS: f32 = 25.0;

fn silero_vad_path() -> Result<PathBuf> {
    Ok(Pack::folder()?.join(SILERO_VAD_FILE))
}

fn silero_vad_installed() -> bool {
    silero_vad_path().is_ok_and(|path| path.is_file())
}

impl Archive {
    fn path(self) -> Result<PathBuf> {
        Ok(Pack::folder()?.join(self.name))
    }

    fn installed(self) -> bool {
        self.path().is_ok_and(|p| {
            let base = self.required.iter().all(|f| p.join(f).is_file());
            if self.name == KOKORO_ARCHIVE.name {
                base && (p.join("espeak-ng-data/phondata").is_file()
                    || p.join("lexicon-us-en.txt").is_file())
            } else {
                base
            }
        })
    }

    fn install(
        self,
        stop: &AtomicBool,
        events: &std::sync::mpsc::Sender<Event>,
    ) -> Result<PathBuf> {
        let path = self.path()?;
        if self.installed() {
            return Ok(path);
        }
        let cache = path.parent().context("Missing cache directory")?;
        fs::create_dir_all(cache)?;
        events.send(Event::Status(Phase::Downloading))?;
        let url = format!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/{}/{}.tar.bz2",
            self.group, self.name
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
        let mut reader = source.take(450_000_000);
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
                    events.send(Event::Caption(format!("{} {percent}%", self.label)))?;
                    last_percent = percent;
                }
            }
        }
        ensure!(
            format!("{:x}", hash.finalize()) == self.digest,
            "The download was damaged. Try again."
        );
        events.send(Event::Status(Phase::Preparing))?;
        file.rewind()?;
        let staging = tempfile::tempdir_in(cache)?;
        let mut archive = tar::Archive::new(bzip2::read::BzDecoder::new(file));
        let root = Path::new(self.name);
        for entry in archive.entries()? {
            ensure!(!stop.load(Ordering::Relaxed), "Voice mode ended");
            let mut entry = entry?;
            let item = entry.path()?;
            let keep = item.ends_with("tokens.txt")
                || item.to_string_lossy().ends_with("-tokens.txt")
                || item.ends_with("model.onnx")
                || item.ends_with("model.int8.onnx")
                || item.ends_with("voices.bin")
                || item.ends_with("vocab.json")
                || item.ends_with("token_scores.json")
                || item.ends_with("LICENSE")
                || item.to_string_lossy().ends_with(".onnx")
                || item.to_string_lossy().ends_with(".ort")
                || item.starts_with(root.join("espeak-ng-data"))
                || item.starts_with(root.join("dict"))
                || item.starts_with(root.join("test_wavs"))
                || item.file_name().and_then(|f| f.to_str()).is_some_and(|f| {
                    f.starts_with("lexicon-")
                        && Path::new(f)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
                });
            if keep {
                entry.unpack_in(staging.path())?;
            }
        }
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        }
        if let Err(error) = fs::rename(staging.path().join(self.name), &path)
            && !path.is_dir()
        {
            return Err(error.into());
        }
        ensure!(self.installed(), "Incomplete model in {}", path.display());
        Ok(path)
    }

    fn installed_path(self, pack_label: &str) -> Result<PathBuf> {
        let path = self.path()?;
        ensure!(
            self.installed(),
            "{pack_label} is not downloaded yet. Download it in Settings > Voice."
        );
        Ok(path)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pack {
    Pocket,
    Kokoro,
    Recognition,
    /// Whisper, which dictates in languages other than English.
    Whisper,
}

impl Pack {
    pub(crate) fn for_engine(engine: VoiceEngine) -> Self {
        match engine {
            VoiceEngine::Pocket => Self::Pocket,
            VoiceEngine::Kokoro => Self::Kokoro,
        }
    }

    pub(crate) fn download_mb(self) -> u32 {
        match self {
            Self::Pocket => 160,
            Self::Kokoro => 333,
            Self::Recognition => 54,
            Self::Whisper => 210,
        }
    }

    fn archives(self) -> &'static [Archive] {
        match self {
            Self::Pocket => std::slice::from_ref(&POCKET_ARCHIVE),
            Self::Kokoro => std::slice::from_ref(&KOKORO_ARCHIVE),
            Self::Recognition => std::slice::from_ref(&KROKO_ARCHIVE),
            Self::Whisper => std::slice::from_ref(&WHISPER_ARCHIVE),
        }
    }

    pub(crate) fn installed(self) -> bool {
        let archives_ready = self.archives().iter().all(|archive| archive.installed());
        if matches!(self, Self::Whisper) {
            archives_ready && silero_vad_installed()
        } else {
            archives_ready
        }
    }

    pub(crate) fn folder() -> Result<PathBuf> {
        Ok(dirs::cache_dir()
            .context("No cache directory")?
            .join("patchwork/voice"))
    }

    pub(crate) fn disk_size(self) -> u64 {
        let archives: u64 = self
            .archives()
            .iter()
            .map(|archive| archive.path().map_or(0, |path| size(&path)))
            .sum();
        if matches!(self, Self::Whisper) {
            archives + silero_vad_path().map_or(0, |path| size(&path))
        } else {
            archives
        }
    }

    pub(crate) fn remove(self) -> Result<()> {
        evict_pack(self);
        for archive in self.archives() {
            let path = archive.path()?;
            if path.is_dir() {
                fs::remove_dir_all(&path)
                    .with_context(|| format!("Could not remove {}", path.display()))?;
            }
        }
        if matches!(self, Self::Whisper) {
            let vad = silero_vad_path()?;
            if vad.is_file() {
                fs::remove_file(&vad)
                    .with_context(|| format!("Could not remove {}", vad.display()))?;
            }
        }
        Ok(())
    }

    pub(super) fn install(
        self,
        stop: &AtomicBool,
        events: &std::sync::mpsc::Sender<Event>,
    ) -> Result<()> {
        let already_installed = self.installed();
        for archive in self.archives() {
            archive.install(stop, events)?;
        }
        if matches!(self, Self::Pocket) {
            let path = POCKET_ARCHIVE.path()?;
            download_pocket_references(&path, stop, events, already_installed)?;
        } else if matches!(self, Self::Whisper) {
            download_silero_vad(stop, events)?;
        }
        evict_pack(self);
        Ok(())
    }
}

/// Counts how many curated Pocket TTS voice sample clips are missing locally.
pub(crate) fn missing_pocket_clips() -> usize {
    if !Pack::Pocket.installed() {
        return 0;
    }
    let Ok(pack_dir) = POCKET_ARCHIVE.path() else {
        return 0;
    };
    let voices_dir = pack_dir.join("voices");
    VOICES
        .iter()
        .filter(|v| v.engine == VoiceEngine::Pocket)
        .filter_map(|v| pocket_clip(v.voice))
        .filter(|(local_name, _, _)| !voices_dir.join(local_name).is_file())
        .count()
}

/// Metadata for a superseded model cache folder from earlier Patchwork versions.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct LegacyPack {
    pub(crate) id: &'static str,
    pub(crate) dir: &'static str,
    pub(crate) title: &'static str,
    pub(crate) note: &'static str,
}

pub(crate) const LEGACY_PACKS: &[LegacyPack] = &[
    LegacyPack {
        id: "remove-legacy-pocket-int8",
        dir: "sherpa-onnx-pocket-tts-int8-2026-01-26",
        title: "Pocket TTS (int8 preview)",
        note: "Replaced by full-precision Pocket TTS",
    },
    LegacyPack {
        id: "remove-legacy-kokoro-int8",
        dir: "kokoro-int8-multi-lang-v1_0",
        title: "Kokoro v1.0 (int8 preview)",
        note: "Replaced by full-precision Kokoro v1.0",
    },
    LegacyPack {
        id: "remove-legacy-kokoro",
        dir: "kokoro-en-v0_19",
        title: "Kokoro v0.19 (previous model)",
        note: "Replaced by Kokoro v1.0",
    },
    LegacyPack {
        id: "remove-legacy-zipformer",
        dir: "sherpa-onnx-streaming-zipformer-en-2023-06-26",
        title: "Zipformer 2023 (previous recognition)",
        note: "Replaced by upgraded speech recognition",
    },
    LegacyPack {
        id: "remove-legacy-piper",
        dir: "vits-piper-en_US-lessac-medium",
        title: "Piper Lessac (previous voice)",
        note: "Replaced by Pocket TTS and Kokoro v1.0",
    },
];

/// Returns whether any legacy voice model folder is still on disk.
pub(crate) fn any_legacy_installed() -> bool {
    Pack::folder().is_ok_and(|dir| LEGACY_PACKS.iter().any(|pack| dir.join(pack.dir).is_dir()))
}

/// Disk usage of `pack`, or 0 if not on disk.
pub(crate) fn legacy_disk_size(pack: LegacyPack) -> u64 {
    Pack::folder().map_or(0, |dir| size(&dir.join(pack.dir)))
}

/// Returns whether a specific legacy pack folder is on disk.
pub(crate) fn legacy_installed(pack: LegacyPack) -> bool {
    Pack::folder().is_ok_and(|dir| dir.join(pack.dir).is_dir())
}

/// Removes a legacy model cache directory if present.
pub(crate) fn remove_legacy_pack(pack: LegacyPack) -> Result<()> {
    let path = Pack::folder()?.join(pack.dir);
    if path.is_dir() {
        fs::remove_dir_all(&path)
            .with_context(|| format!("Could not remove {}", path.display()))?;
    }
    Ok(())
}

/// Shared RMS-normalized reference audio clip `(samples, sample_rate)` for Pocket TTS.
pub(super) type PocketReference = Arc<(Vec<f32>, i32)>;

/// How long idle voice models stay warm in memory before being unloaded to reclaim RSS.
const MODEL_CACHE_TTL: Duration = Duration::from_secs(180);

struct CacheEntry<K, T> {
    key: K,
    value: T,
    last_used: Instant,
}

/// Cache key for loaded TTS engines: `(engine, espeak_lang_or_empty)`.
pub(super) type TtsCacheKey = (VoiceEngine, String);

#[derive(Default)]
struct ModelCache {
    generation: u64,
    reaper_running: bool,
    online_asr: Option<CacheEntry<u16, OnlineRecognizer>>,
    whisper: Option<CacheEntry<String, OfflineRecognizer>>,
    vad: Option<CacheEntry<u16, VoiceActivityDetector>>,
    tts: Option<CacheEntry<TtsCacheKey, OfflineTts>>,
    pocket_ref: Option<CacheEntry<ReplyVoice, PocketReference>>,
}

impl ModelCache {
    fn next_expiry(&self) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        let mut consider = |last_used: Instant| {
            let exp = last_used + MODEL_CACHE_TTL;
            earliest = Some(earliest.map_or(exp, |cur| cur.min(exp)));
        };
        if let Some(e) = &self.online_asr {
            consider(e.last_used);
        }
        if let Some(e) = &self.whisper {
            consider(e.last_used);
        }
        if let Some(e) = &self.vad {
            consider(e.last_used);
        }
        if let Some(e) = &self.tts {
            consider(e.last_used);
        }
        if let Some(e) = &self.pocket_ref {
            consider(e.last_used);
        }
        earliest
    }
}

struct EvictedModels {
    online_asr: Option<OnlineRecognizer>,
    whisper: Option<OfflineRecognizer>,
    vad: Option<VoiceActivityDetector>,
    tts: Option<OfflineTts>,
    pocket_ref: Option<PocketReference>,
}

impl EvictedModels {
    fn is_empty(&self) -> bool {
        self.online_asr.is_none()
            && self.whisper.is_none()
            && self.vad.is_none()
            && self.tts.is_none()
            && self.pocket_ref.is_none()
    }
}

static MODEL_CACHE: OnceLock<(Mutex<ModelCache>, Condvar)> = OnceLock::new();

fn model_cache() -> &'static (Mutex<ModelCache>, Condvar) {
    MODEL_CACHE.get_or_init(|| (Mutex::new(ModelCache::default()), Condvar::new()))
}

/// Exclusive lease on a loaded voice model that returns it to the idle-evicting cache on drop.
pub(super) struct CachedModel<K: 'static, T: 'static> {
    key: Option<K>,
    value: Option<T>,
    generation: u64,
    checkin: fn(&mut ModelCache, CacheEntry<K, T>) -> Option<T>,
}

impl<K: 'static, T: 'static> Deref for CachedModel<K, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value.as_ref().expect("cached model held until drop")
    }
}

impl<K: 'static, T: 'static> Drop for CachedModel<K, T> {
    fn drop(&mut self) {
        let (Some(key), Some(value)) = (self.key.take(), self.value.take()) else {
            return;
        };
        let entry = CacheEntry {
            key,
            value,
            last_used: Instant::now(),
        };
        let (lock, cvar) = model_cache();
        let displaced = {
            let mut cache = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cache.generation == self.generation {
                let prev = (self.checkin)(&mut cache, entry);
                ensure_reaper_locked(&mut cache);
                cvar.notify_all();
                prev
            } else {
                Some(entry.value)
            }
        };
        drop(displaced);
    }
}

fn ensure_reaper_locked(cache: &mut ModelCache) {
    if cache.reaper_running {
        return;
    }
    if std::thread::Builder::new()
        .name("voice-model-reaper".into())
        .spawn(run_model_reaper)
        .is_ok()
    {
        cache.reaper_running = true;
    }
}

fn run_model_reaper() {
    let (lock, cvar) = model_cache();
    let mut cache = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
        let now = Instant::now();
        let evicted = EvictedModels {
            online_asr: cache
                .online_asr
                .take_if(|e| now.saturating_duration_since(e.last_used) >= MODEL_CACHE_TTL)
                .map(|e| e.value),
            whisper: cache
                .whisper
                .take_if(|e| now.saturating_duration_since(e.last_used) >= MODEL_CACHE_TTL)
                .map(|e| e.value),
            vad: cache
                .vad
                .take_if(|e| now.saturating_duration_since(e.last_used) >= MODEL_CACHE_TTL)
                .map(|e| e.value),
            tts: cache
                .tts
                .take_if(|e| now.saturating_duration_since(e.last_used) >= MODEL_CACHE_TTL)
                .map(|e| e.value),
            pocket_ref: cache
                .pocket_ref
                .take_if(|e| now.saturating_duration_since(e.last_used) >= MODEL_CACHE_TTL)
                .map(|e| e.value),
        };
        let next = cache.next_expiry();
        if next.is_none() {
            cache.reaper_running = false;
            drop(cache);
            drop(evicted);
            return;
        }
        if !evicted.is_empty() {
            drop(cache);
            drop(evicted);
            cache = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            continue;
        }
        let wait = next
            .expect("checked non-empty above")
            .saturating_duration_since(now)
            .max(Duration::from_millis(50));
        cache = cvar
            .wait_timeout(cache, wait)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
}

fn evict_pack(pack: Pack) {
    let Some((lock, cvar)) = MODEL_CACHE.get() else {
        return;
    };
    let evicted = {
        let mut cache = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.generation = cache.generation.wrapping_add(1);
        let evicted = match pack {
            Pack::Recognition => EvictedModels {
                online_asr: cache.online_asr.take().map(|e| e.value),
                whisper: None,
                vad: None,
                tts: None,
                pocket_ref: None,
            },
            Pack::Whisper => EvictedModels {
                online_asr: None,
                whisper: cache.whisper.take().map(|e| e.value),
                vad: cache.vad.take().map(|e| e.value),
                tts: None,
                pocket_ref: None,
            },
            Pack::Pocket => EvictedModels {
                online_asr: None,
                whisper: None,
                vad: None,
                tts: cache
                    .tts
                    .take_if(|e| e.key.0 == VoiceEngine::Pocket)
                    .map(|e| e.value),
                pocket_ref: cache.pocket_ref.take().map(|e| e.value),
            },
            Pack::Kokoro => EvictedModels {
                online_asr: None,
                whisper: None,
                vad: None,
                tts: cache
                    .tts
                    .take_if(|e| e.key.0 == VoiceEngine::Kokoro)
                    .map(|e| e.value),
                pocket_ref: None,
            },
        };
        cvar.notify_all();
        evicted
    };
    drop(evicted);
}

fn checkin_online_asr(
    cache: &mut ModelCache,
    entry: CacheEntry<u16, OnlineRecognizer>,
) -> Option<OnlineRecognizer> {
    cache.online_asr.replace(entry).map(|e| e.value)
}

fn checkin_whisper(
    cache: &mut ModelCache,
    entry: CacheEntry<String, OfflineRecognizer>,
) -> Option<OfflineRecognizer> {
    cache.whisper.replace(entry).map(|e| e.value)
}

fn checkin_vad(
    cache: &mut ModelCache,
    entry: CacheEntry<u16, VoiceActivityDetector>,
) -> Option<VoiceActivityDetector> {
    cache.vad.replace(entry).map(|e| e.value)
}

fn checkin_tts(
    cache: &mut ModelCache,
    entry: CacheEntry<TtsCacheKey, OfflineTts>,
) -> Option<OfflineTts> {
    cache.tts.replace(entry).map(|e| e.value)
}

pub(super) fn recognizer(pause_ms: u16) -> Result<CachedModel<u16, OnlineRecognizer>> {
    let pause_ms = pause_ms.clamp(200, 3000);
    let input = KROKO_ARCHIVE.installed_path("Speech recognition")?;
    let (generation, cached) = {
        let (lock, _) = model_cache();
        let mut cache = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = cache
            .online_asr
            .take_if(|e| e.key == pause_ms)
            .map(|e| e.value);
        (cache.generation, hit)
    };
    let model = if let Some(model) = cached {
        model
    } else {
        let mut asr = OnlineRecognizerConfig {
            enable_endpoint: true,
            rule1_min_trailing_silence: 60.,
            rule2_min_trailing_silence: f32::from(pause_ms) / 1000.,
            rule3_min_utterance_length: 120.,
            decoding_method: Some("greedy_search".into()),
            ..Default::default()
        };
        let file = |name: &str| Some(input.join(name).display().to_string());
        asr.model_config.transducer.encoder = file("encoder.onnx");
        asr.model_config.transducer.decoder = file("decoder.onnx");
        asr.model_config.transducer.joiner = file("joiner.onnx");
        asr.model_config.tokens = file("tokens.txt");
        asr.model_config.num_threads = 2;
        OnlineRecognizer::create(&asr).context("Could not load speech recognition")?
    };
    Ok(CachedModel {
        key: Some(pause_ms),
        value: Some(model),
        generation,
        checkin: checkin_online_asr,
    })
}

/// Loads Whisper to dictate in `language`, a Whisper code, or any language when it is `auto`.
pub(super) fn whisper(language: &str) -> Result<CachedModel<String, OfflineRecognizer>> {
    let input = WHISPER_ARCHIVE.installed_path("Dictation languages")?;
    // A regional code such as `pt-BR` uses its base language; Whisper has no regional variants.
    let base = language.split('-').next().unwrap_or(language).to_owned();
    let (generation, cached) = {
        let (lock, _) = model_cache();
        let mut cache = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = cache.whisper.take_if(|e| e.key == base).map(|e| e.value);
        (cache.generation, hit)
    };
    let model = if let Some(model) = cached {
        model
    } else {
        let mut asr = OfflineRecognizerConfig {
            decoding_method: Some("greedy_search".into()),
            ..Default::default()
        };
        let file = |name: &str| Some(input.join(name).display().to_string());
        asr.model_config.whisper.encoder = file("base-encoder.int8.onnx");
        asr.model_config.whisper.decoder = file("base-decoder.int8.onnx");
        asr.model_config.whisper.language = (base != "auto").then(|| base.clone());
        asr.model_config.whisper.task = Some("transcribe".into());
        asr.model_config.whisper.tail_paddings = -1;
        asr.model_config.tokens = file("base-tokens.txt");
        asr.model_config.num_threads = 2;
        OfflineRecognizer::create(&asr).context("Could not load dictation in that language")?
    };
    Ok(CachedModel {
        key: Some(base),
        value: Some(model),
        generation,
        checkin: checkin_whisper,
    })
}

/// Loads Silero VAD to segment non-English and auto-language dictation without relying on the
/// English streaming recognizer.
pub(super) fn silero_vad(pause_ms: u16) -> Result<CachedModel<u16, VoiceActivityDetector>> {
    let pause_ms = pause_ms.clamp(200, 3000);
    let path = silero_vad_path()?;
    ensure!(
        path.is_file(),
        "Dictation languages is not downloaded yet. Download it in Settings > Voice."
    );
    let (generation, cached) = {
        let (lock, _) = model_cache();
        let mut cache = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = cache.vad.take_if(|e| e.key == pause_ms).map(|e| e.value);
        (cache.generation, hit)
    };
    let model = if let Some(model) = cached {
        model.reset();
        model
    } else {
        let mut config = VadModelConfig {
            sample_rate: VAD_RATE.cast_signed(),
            num_threads: 1,
            ..Default::default()
        };
        config.silero_vad = SileroVadModelConfig {
            model: Some(path.display().to_string()),
            threshold: 0.5,
            min_silence_duration: f32::from(pause_ms) / 1000.,
            min_speech_duration: 0.25,
            window_size: i32::try_from(VAD_WINDOW_SAMPLES).unwrap_or(512),
            max_speech_duration: VAD_MAX_SPEECH_SECS,
        };
        VoiceActivityDetector::create(&config, 60.0)
            .context("Could not load voice activity detection")?
    };
    Ok(CachedModel {
        key: Some(pause_ms),
        value: Some(model),
        generation,
        checkin: checkin_vad,
    })
}

fn download_silero_vad(stop: &AtomicBool, events: &std::sync::mpsc::Sender<Event>) -> Result<()> {
    let target = silero_vad_path()?;
    if target.is_file() {
        return Ok(());
    }
    let cache = target.parent().context("Missing cache directory")?;
    fs::create_dir_all(cache)?;
    let _ = events.send(Event::Status(Phase::Downloading));
    let _ = events.send(Event::Caption("Voice activity detection".into()));
    let response = ureq::get(SILERO_VAD_URL)
        .config()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .call()
        .context(
            "Couldn't download voice activity detection. Check your internet connection and try again.",
        )?;
    let mut reader = response.into_body().into_reader().take(4_000_000);
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 16384];
    loop {
        ensure!(!stop.load(Ordering::Relaxed), "Download canceled");
        let count = reader
            .read(&mut buffer)
            .context("The download stopped. Check your internet connection and try again.")?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == SILERO_VAD_DIGEST,
        "The voice activity detection download was damaged. Try again."
    );
    let mut temp = tempfile::NamedTempFile::new_in(cache)?;
    temp.write_all(&bytes)?;
    temp.persist(&target)
        .map_err(|err| err.error)
        .context("Could not save voice activity detection model")?;
    Ok(())
}

/// Loads Kokoro v1.0 (`kokoro-multi-lang-v1_0`) configured for `language`, reusing the warm
/// cached session when available.
///
/// English and Mandarin share the built-in lexicon frontend (`lexicon-us-en.txt,lexicon-zh.txt`);
/// Spanish, French, Hindi, Italian, Japanese, and Portuguese route directly through `espeak-ng`
/// with `kokoro.lang` set so foreign text is phonemized natively instead of hitting English rules.
pub(super) fn kokoro(language: &str) -> Result<CachedModel<TtsCacheKey, OfflineTts>> {
    let output = KOKORO_ARCHIVE.installed_path("Kokoro v1.0")?;
    let espeak = output.join("espeak-ng-data");
    let has_espeak = espeak.join("phondata").is_file();
    let espeak_lang = has_espeak.then(|| kokoro_espeak_lang(language)).flatten();
    let cache_key = (
        VoiceEngine::Kokoro,
        espeak_lang.unwrap_or_default().to_owned(),
    );
    let (generation, cached) = {
        let (lock, _) = model_cache();
        let mut cache = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = cache.tts.take_if(|e| e.key == cache_key).map(|e| e.value);
        (cache.generation, hit)
    };
    let model = if let Some(model) = cached {
        model
    } else {
        let mut tts = OfflineTtsConfig {
            max_num_sentences: 1,
            silence_scale: 1.0,
            ..Default::default()
        };
        tts.model.num_threads = 2;
        tts.model.kokoro.model = Some(output.join("model.onnx").display().to_string());
        tts.model.kokoro.voices = Some(output.join("voices.bin").display().to_string());
        tts.model.kokoro.tokens = Some(output.join("tokens.txt").display().to_string());
        if has_espeak {
            tts.model.kokoro.data_dir = Some(espeak.display().to_string());
        }
        if let Some(lang) = espeak_lang {
            tts.model.kokoro.lang = Some(lang.to_owned());
        } else {
            let lexicons: Vec<String> = ["lexicon-us-en.txt", "lexicon-zh.txt"]
                .into_iter()
                .map(|name| output.join(name))
                .filter(|path| path.is_file())
                .map(|path| path.display().to_string())
                .collect();
            if !lexicons.is_empty() {
                tts.model.kokoro.lexicon = Some(lexicons.join(","));
            }
            let dict = output.join("dict");
            if dict.is_dir() {
                tts.model.kokoro.dict_dir = Some(dict.display().to_string());
            }
        }
        OfflineTts::create(&tts).context("Could not load Kokoro v1.0")?
    };
    Ok(CachedModel {
        key: Some(cache_key),
        value: Some(model),
        generation,
        checkin: checkin_tts,
    })
}

/// Loads full-precision Pocket TTS (`sherpa-onnx-pocket-tts-2026-01-26`) and the RMS-normalized
/// reference audio clip for `voice`, reusing warm cached instances when available.
pub(super) fn pocket(
    voice: &ReplyVoice,
) -> Result<(CachedModel<TtsCacheKey, OfflineTts>, PocketReference)> {
    let output = POCKET_ARCHIVE.installed_path("Pocket TTS")?;
    let wav_path = pocket_reference_path(&output, voice);
    let cache_key = (VoiceEngine::Pocket, String::new());
    let (generation, cached_tts, cached_ref) = {
        let (lock, _) = model_cache();
        let mut cache = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit_tts = cache.tts.take_if(|e| e.key == cache_key).map(|e| e.value);
        let hit_ref = cache.pocket_ref.as_mut().and_then(|entry| {
            (&entry.key == voice).then(|| {
                entry.last_used = Instant::now();
                Arc::clone(&entry.value)
            })
        });
        (cache.generation, hit_tts, hit_ref)
    };
    let engine = if let Some(engine) = cached_tts {
        engine
    } else {
        let mut tts = OfflineTtsConfig {
            max_num_sentences: 1,
            silence_scale: 1.0,
            ..Default::default()
        };
        tts.model.num_threads = 2;
        let file = |name: &str| Some(output.join(name).display().to_string());
        tts.model.pocket.lm_flow = file("lm_flow.onnx");
        tts.model.pocket.lm_main = file("lm_main.onnx");
        tts.model.pocket.encoder = file("encoder.onnx");
        tts.model.pocket.decoder = file("decoder.onnx");
        tts.model.pocket.text_conditioner = file("text_conditioner.onnx");
        tts.model.pocket.vocab_json = file("vocab.json");
        tts.model.pocket.token_scores_json = file("token_scores.json");
        tts.model.pocket.voice_embedding_cache_capacity = 50;
        OfflineTts::create(&tts).context("Could not load Pocket TTS")?
    };
    let reference = if let Some(reference) = cached_ref {
        reference
    } else {
        let wave = Wave::read(&wav_path.display().to_string())
            .with_context(|| format!("Could not read voice sample {}", wav_path.display()))?;
        let samples = normalize_reference(wave.samples());
        let loaded = Arc::new((samples, wave.sample_rate()));
        let (lock, cvar) = model_cache();
        let displaced = {
            let mut cache = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cache.generation == generation {
                let prev = cache.pocket_ref.replace(CacheEntry {
                    key: voice.clone(),
                    value: Arc::clone(&loaded),
                    last_used: Instant::now(),
                });
                ensure_reaper_locked(&mut cache);
                cvar.notify_all();
                prev
            } else {
                None
            }
        };
        drop(displaced);
        loaded
    };
    Ok((
        CachedModel {
            key: Some(cache_key),
            value: Some(engine),
            generation,
            checkin: checkin_tts,
        },
        reference,
    ))
}

/// Normalizes Pocket TTS reference clips to a consistent loudness (`rms ~0.10`, peak `<= 0.85`)
/// so quieter `LibriVox` recordings match the studio volume of bundled voices without clipping.
fn normalize_reference(samples: &[f32]) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "reference clips are short (< 60 s) so len fits cleanly in f32"
    )]
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
    let peak = samples.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    if rms < 1e-4 || peak < 1e-4 {
        return samples.to_vec();
    }
    let gain = (0.10 / rms).min(0.85 / peak).clamp(0.5, 4.0);
    samples.iter().map(|&s| s * gain).collect()
}

/// Returns the already-downloaded reference `.wav` for `voice`, falling back to `test_wavs/bria.wav`
/// inside the Pocket TTS pack without making any network requests.
fn pocket_reference_path(pack_dir: &Path, voice: &ReplyVoice) -> PathBuf {
    let fallback = pack_dir.join("test_wavs/bria.wav");
    if matches!(voice, ReplyVoice::Eponine) {
        let loona = pack_dir.join("test_wavs/loona.wav");
        return if loona.is_file() { loona } else { fallback };
    }
    let Some((local_name, _, _)) = pocket_clip(voice) else {
        return fallback;
    };
    let target = pack_dir.join("voices").join(local_name);
    if target.is_file() { target } else { fallback }
}

/// Downloads and SHA-256-verifies the Kyutai CC-BY-4.0 reference `.wav` clips during an explicit
/// `Pack::Pocket` install so every Pocket voice works fully offline afterward.
///
/// When `strict` is true (retrying missing clips on an already-installed pack), returns an error
/// if any clip still could not be downloaded.
fn download_pocket_references(
    pack_dir: &Path,
    stop: &AtomicBool,
    events: &std::sync::mpsc::Sender<Event>,
    strict: bool,
) -> Result<()> {
    let voices_dir = pack_dir.join("voices");
    fs::create_dir_all(&voices_dir)?;
    let clips: Vec<_> = VOICES
        .iter()
        .filter(|v| v.engine == VoiceEngine::Pocket)
        .filter_map(|v| pocket_clip(v.voice).map(|clip| (v.name, clip)))
        .collect();
    let mut failed = 0usize;
    for (name, (local_name, remote_path, digest)) in clips {
        ensure!(!stop.load(Ordering::Relaxed), "Download canceled");
        let target = voices_dir.join(local_name);
        if target.is_file() {
            continue;
        }
        let _ = events.send(Event::Status(Phase::Downloading));
        let _ = events.send(Event::Caption(format!("Pocket voice {name}")));
        let url = format!("https://huggingface.co/kyutai/tts-voices/resolve/main/{remote_path}");
        let Ok(response) = ureq::get(url)
            .config()
            .timeout_global(Some(std::time::Duration::from_secs(60)))
            .build()
            .call()
        else {
            failed += 1;
            continue;
        };
        let mut reader = response.into_body().into_reader().take(4_000_000);
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 16384];
        let mut ok = true;
        loop {
            ensure!(!stop.load(Ordering::Relaxed), "Download canceled");
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || format!("{:x}", Sha256::digest(&bytes)) != digest {
            failed += 1;
            continue;
        }
        let mut temp = tempfile::NamedTempFile::new_in(&voices_dir)?;
        temp.write_all(&bytes)?;
        if temp.persist(&target).is_err() {
            failed += 1;
        }
    }
    if strict && failed > 0 {
        let noun = if failed == 1 { "sample" } else { "samples" };
        anyhow::bail!(
            "Couldn't download {failed} Pocket voice {noun}. Check your internet connection and try again."
        );
    }
    Ok(())
}

fn size(path: &Path) -> u64 {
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
