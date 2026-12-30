use quilt::Disableable as _;
use quilt::button::ButtonVariants as _;
use gpui::{AnyElement, SharedString, Task, Window, div, prelude::*, px};
use patchwork_client::local::core::settings::{DictationAlias, ReplyVoice, VoiceEngine, VoiceSettings};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, button, fs_sm, icon_button, theme};

use super::SettingsDialog;
use super::controls::{
    Section, described_token_row, empty, list_box, remove_button, segmented, switch_row, token_row,
};
use crate::chat::composer::voice::{
    CADENCES, GENDERS, SAMPLE,
    engine::{self, Audio, FRAME, Job},
    level_meter,
    models::{self, Pack},
};

const ENGINES: [(VoiceEngine, &str); 2] = [
    (VoiceEngine::Pocket, "Pocket TTS"),
    (VoiceEngine::Kokoro, "Kokoro v1.0"),
];

const SPEEDS: [(u16, &str); 5] = [
    (80, "0.8x"),
    (90, "0.9x"),
    (100, "1x"),
    (115, "1.15x"),
    (130, "1.3x"),
];

const VOLUMES: [(u16, &str); 4] = [(50, "50%"), (75, "75%"), (100, "100%"), (150, "150%")];

const PAUSES: [(u16, &str); 4] = [
    (400, "0.4 s"),
    (650, "0.65 s"),
    (1000, "1 s"),
    (1500, "1.5 s"),
];

const PACKS: [(Pack, &str, &str, &str, &str); 4] = [
    (
        Pack::Pocket,
        "Pocket TTS",
        "Fast, natural English cadence",
        "remove-pocket",
        "160 MB",
    ),
    (
        Pack::Kokoro,
        "Kokoro v1.0",
        "US/UK accents and multilingual voices",
        "remove-kokoro",
        "333 MB",
    ),
    (
        Pack::Recognition,
        "Speech recognition",
        "Live calls and English dictation",
        "remove-recognition",
        "54 MB",
    ),
    (
        Pack::Whisper,
        "Dictation languages",
        "Non-English dictation",
        "remove-whisper",
        "210 MB",
    ),
];

#[derive(Clone, PartialEq)]
enum Running {
    Preview(ReplyVoice),
    Install(Vec<Pack>),
    Test,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RemoveTarget {
    Pack(Pack),
    Legacy(models::LegacyPack),
}

struct Scan {
    sizes: [u64; PACKS.len()],
    missing_pocket_clips: usize,
    legacy: Vec<(models::LegacyPack, u64)>,
    microphones: Vec<String>,
    speakers: Vec<String>,
}

pub(super) struct Library {
    running: Option<Running>,
    activity: String,
    task: Option<Task<()>>,
    scan: Option<Scan>,
    scanning: Option<Task<()>>,
    removing: Option<RemoveTarget>,
    level: f32,
    heard: Option<String>,
}

impl Library {
    pub(super) fn new() -> Self {
        Self {
            running: None,
            activity: String::new(),
            task: None,
            scan: None,
            scanning: None,
            removing: None,
            level: 0.,
            heard: None,
        }
    }

    fn stop(&mut self) {
        self.task = None;
        self.running = None;
        self.activity.clear();
    }

    fn installing(&self) -> Option<&[Pack]> {
        match &self.running {
            Some(Running::Install(packs)) => Some(packs),
            _ => None,
        }
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

impl SettingsDialog {
    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.voice.scanning = Some(cx.spawn(async move |this, cx| {
            let scan = cx
                .background_spawn(async move {
                    let (microphones, speakers) = engine::devices();
                    let legacy = models::LEGACY_PACKS
                        .iter()
                        .copied()
                        .filter(|pack| models::legacy_installed(*pack))
                        .map(|pack| (pack, models::legacy_disk_size(pack)))
                        .collect();
                    Scan {
                        sizes: PACKS.map(|(pack, ..)| pack.disk_size()),
                        missing_pocket_clips: models::missing_pocket_clips(),
                        legacy,
                        microphones,
                        speakers,
                    }
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.voice.scan = Some(scan);
                d.voice.scanning = None;
                cx.notify();
            });
        }));
    }

    fn run_voice(
        &mut self,
        running: Running,
        job: Job,
        settings: VoiceSettings,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.voice.stop();
        let audio = match Audio::start(job, settings) {
            Ok(audio) => audio,
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        self.voice.running = Some(running);
        self.voice.activity = "Starting".into();
        self.voice.task = Some(cx.spawn(async move |this, cx| {
            let mut phase = String::new();
            loop {
                cx.background_executor().timer(FRAME).await;
                let engine::FrameEvents {
                    status,
                    level,
                    heard,
                    done,
                } = engine::drain(&audio, &mut phase);
                if status.is_none() && done.is_none() && level.is_none() && heard.is_none() {
                    continue;
                }
                let finished = done.is_some();
                let alive = this.update(cx, |d, cx| {
                    if let Some(level) = level {
                        d.voice.level = level;
                    }
                    if heard.is_some() {
                        d.voice.heard = heard;
                    }
                    if let Some(error) = done {
                        if d.voice.running == Some(Running::Test) && error.is_none() {
                            d.voice.heard.get_or_insert_default();
                        }
                        d.voice.stop();
                        d.error = error;
                        d.rescan(cx);
                    } else if let Some(status) = status {
                        d.voice.activity = status;
                    }
                    cx.notify();
                });
                if alive.is_err() || finished {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn preview_voice(&mut self, voice: ReplyVoice, cx: &mut Context<Self>) {
        if !Pack::for_engine(self.settings.voice.engine).installed() {
            return;
        }
        let running = Running::Preview(voice.clone());
        if self.voice.running.as_ref() == Some(&running) {
            self.voice.stop();
            cx.notify();
            return;
        }
        let settings = VoiceSettings {
            reply: voice,
            ..self.settings.voice.clone()
        };
        self.run_voice(running, Job::Read(SAMPLE.into()), settings, cx);
    }

    fn test_microphone(&mut self, cx: &mut Context<Self>) {
        self.voice.heard = None;
        self.voice.level = 0.;
        self.run_voice(Running::Test, Job::Test, self.settings.voice.clone(), cx);
    }

    fn microphone_test(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let row = div().flex().items_center().gap_3();
        if self.voice.running == Some(Running::Test) {
            let words = match self.voice.activity.strip_prefix("Listening") {
                Some(words) if words.trim().is_empty() => "Say something".to_owned(),
                Some(words) => words.trim().to_owned(),
                None => self.voice.activity.clone(),
            };
            return row
                .child(level_meter(self.voice.level, t))
                .child(
                    div()
                        .max_w_64()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(words),
                )
                .child(
                    button("voice-test-stop")
                        .label("Stop")
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.voice.stop();
                            cx.notify();
                        })),
                )
                .into_any_element();
        }
        if !Pack::Recognition.installed() {
            return div()
                .text_size(px(fs_sm()))
                .text_color(t.text_subtle)
                .child("Download Speech recognition first")
                .into_any_element();
        }
        let heard = self.voice.heard.as_ref().map(|text| {
            if text.is_empty() {
                "Didn't hear anything".to_owned()
            } else {
                format!("Heard \u{201c}{text}\u{201d}")
            }
        });
        row.children(heard.map(|text| {
            div()
                .max_w_64()
                .truncate()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(text)
        }))
        .child(
            button("voice-test")
                .label(if self.voice.heard.is_some() {
                    "Test again"
                } else {
                    "Test"
                })
                .disabled(self.voice.running.is_some())
                .on_click(cx.listener(|d, _, _, cx| d.test_microphone(cx))),
        )
        .into_any_element()
    }

    fn download_packs(&mut self, packs: Vec<Pack>, cx: &mut Context<Self>) {
        if packs.is_empty() {
            return;
        }
        self.run_voice(
            Running::Install(packs.clone()),
            Job::Install(packs),
            self.settings.voice.clone(),
            cx,
        );
    }

    fn set_voice(&mut self, change: impl FnOnce(&mut VoiceSettings), cx: &mut Context<Self>) {
        self.update(|s| change(&mut s.voice), cx);
    }

    fn remove_pack(&mut self, target: RemoveTarget, confirm: bool, cx: &mut Context<Self>) {
        if !confirm {
            self.voice.removing = Some(target);
            cx.notify();
            return;
        }
        self.voice.removing = None;
        let outcome = match target {
            RemoveTarget::Pack(pack) => pack.remove(),
            RemoveTarget::Legacy(pack) => models::remove_legacy_pack(pack),
        };
        if let Err(error) = outcome {
            self.error = Some(format!("{error:#}"));
        }
        self.rescan(cx);
        cx.notify();
    }

    fn preview_button(
        &self,
        key: &str,
        title: &str,
        voice: ReplyVoice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let engine = self.settings.voice.engine;
        let installed = Pack::for_engine(engine).installed();
        let (engine_name, ..) = models::engine_info(engine);
        let playing = self.voice.running.as_ref() == Some(&Running::Preview(voice.clone()));
        let installing = self.voice.installing().is_some();
        let label = if !installed {
            format!("Download {engine_name} first")
        } else if playing {
            "Stop preview".to_owned()
        } else {
            format!("Preview {title}")
        };
        button(SharedString::from(format!("preview-{key}")))
            .ghost()
            .icon(if playing {
                IconName::Stop
            } else {
                IconName::Play
            })
            .accessibility_label(label)
            .disabled(installing || !installed)
            .on_click(cx.listener(move |d, _, _, cx| {
                cx.stop_propagation();
                d.preview_voice(voice.clone(), cx);
            }))
            .into_any_element()
    }

    fn voice_toggle(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.settings.voice.enabled;
        let toggle = switch_row(
            "voice-enabled",
            "Enable voice mode",
            enabled,
            |d, on, cx| {
                if !on {
                    d.voice.stop();
                }
                d.set_voice(|v| v.enabled = on, cx);
            },
            cx,
        );
        let note = (!enabled).then(|| {
            div()
                .px_4()
                .pb_3()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Voice mode is opt-in and no models are pre-installed. Turn it on to download a voice model and use voice calls, dictation, or read aloud.")
                .into_any_element()
        });
        let mut rows = vec![toggle.into_any_element()];
        rows.extend(note);
        Section::new("Voice")
            .child(list_box(rows, t))
            .into_any_element()
    }

    fn voices(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let v = &self.settings.voice;
        let (_, best_at, size) = models::engine_info(v.engine);
        let model_row = described_token_row(
            "voice-model",
            "Voice model",
            format!("{best_at} ({size})"),
            t,
        )
        .child(segmented(
            "voice-engine",
            "Voice model",
            v.engine,
            &ENGINES,
            t,
            |d, engine, cx| {
                d.set_voice(
                    |v| {
                        v.engine = engine;
                        v.reply = models::resolve_voice(engine, v.gender, &v.reply).reply();
                    },
                    cx,
                );
            },
            cx,
        ));

        let gender_row = token_row("Gender", t).child(segmented(
            "voice-gender",
            "Gender",
            v.gender,
            &GENDERS,
            t,
            |d, gender, cx| {
                d.set_voice(
                    |v| {
                        v.gender = gender;
                        v.reply = models::resolve_voice(v.engine, gender, &v.reply).reply();
                    },
                    cx,
                );
            },
            cx,
        ));

        let chosen = models::resolve_voice(v.engine, v.gender, &v.reply);
        let chosen_reply = chosen.reply();
        let options: Vec<(ReplyVoice, SharedString)> = models::catalog(v.engine, v.gender)
            .into_iter()
            .map(|item| {
                (
                    item.reply(),
                    format!("{} · {}", item.name, item.detail).into(),
                )
            })
            .collect();
        let voice_row = match &self.voice.running {
            Some(Running::Preview(running)) if *running == chosen_reply => {
                described_token_row("voice", "Voice", self.voice.activity.clone(), t)
            }
            _ => token_row("Voice", t),
        }
        .child(self.preview_button("voice", chosen.name, chosen_reply.clone(), cx))
        .child(
            self.select(
                "voice-reply",
                "Voice",
                chosen.name,
                options,
                &chosen_reply,
                |d, picked, cx| d.set_voice(|v| v.reply = picked, cx),
                window,
                cx,
            )
            .w_64(),
        );

        let cadence_row = token_row("Cadence", t).child(segmented(
            "voice-cadence",
            "Cadence",
            v.cadence,
            &CADENCES,
            t,
            |d, cadence, cx| d.set_voice(|v| v.cadence = cadence, cx),
            cx,
        ));

        Section::new("Reply voice")
            .child(list_box(
                vec![
                    model_row.into_any_element(),
                    gender_row.into_any_element(),
                    voice_row.into_any_element(),
                    cadence_row.into_any_element(),
                ],
                t,
            ))
            .into_any_element()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    fn device_select(
        &self,
        key: &'static str,
        label: &'static str,
        found: &[String],
        chosen: Option<&str>,
        set: fn(&mut VoiceSettings, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = chosen.map(str::to_owned);
        let mut options: Vec<(Option<String>, SharedString)> =
            vec![(None, "System default".into())];
        options.extend(found.iter().map(|n| (Some(n.clone()), n.clone().into())));
        if let Some(missing) = chosen.clone().filter(|c| !found.contains(c)) {
            options.push((
                Some(missing.clone()),
                format!("{missing} (not connected)").into(),
            ));
        }
        let current = chosen.clone().unwrap_or_else(|| "System default".into());
        self.select(
            key,
            label,
            current,
            options,
            &chosen,
            move |d, picked, cx| d.set_voice(|v| set(v, picked), cx),
            window,
            cx,
        )
        .into_any_element()
    }

    fn voice_playback(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let v = &self.settings.voice;
        let speakers = self.voice.scan.as_ref().map_or(&[][..], |s| &*s.speakers);
        Section::new("Playback")
            .child(token_row("Speed", t).child(segmented(
                "voice-speed",
                "Speed",
                v.speed,
                &SPEEDS,
                t,
                |d, speed, cx| d.set_voice(|v| v.speed = speed, cx),
                cx,
            )))
            .child(token_row("Volume", t).child(segmented(
                "voice-volume",
                "Volume",
                v.volume,
                &VOLUMES,
                t,
                |d, volume, cx| d.set_voice(|v| v.volume = volume, cx),
                cx,
            )))
            .child(token_row("Speakers", t).child(self.device_select(
                "voice-speakers",
                "Speakers",
                speakers,
                v.speakers.as_deref(),
                |v, picked| v.speakers = picked,
                window,
                cx,
            )))
            .child(switch_row(
                "read-typed-replies",
                "Read replies to typed messages aloud",
                v.read_typed_replies,
                |d, on, cx| d.set_voice(|v| v.read_typed_replies = on, cx),
                cx,
            ))
            .into_any_element()
    }

    fn voice_conversation(
        &self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let v = &self.settings.voice;
        let microphones = self
            .voice
            .scan
            .as_ref()
            .map_or(&[][..], |s| &*s.microphones);
        let microphone = if microphones.is_empty() && v.microphone.is_none() {
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_subtle)
                .child(if self.voice.scan.is_some() {
                    "None connected"
                } else {
                    "Looking for devices"
                })
                .into_any_element()
        } else {
            self.device_select(
                "voice-microphone",
                "Microphone",
                microphones,
                v.microphone.as_deref(),
                |v, picked| v.microphone = picked,
                window,
                cx,
            )
        };
        Section::new("Conversation")
            .child(token_row("Microphone", t).child(microphone))
            .child(token_row("Test microphone", t).child(self.microphone_test(t, cx)))
            .child(token_row("Send after a pause of", t).child(segmented(
                "voice-pause",
                "Send after a pause of",
                v.pause_ms,
                &PAUSES,
                t,
                |d, pause, cx| d.set_voice(|v| v.pause_ms = pause, cx),
                cx,
            )))
            .child(switch_row(
                "voice-noise",
                "Reduce background noise",
                v.noise_suppression,
                |d, on, cx| d.set_voice(|v| v.noise_suppression = on, cx),
                cx,
            ))
            .child(switch_row(
                "voice-hold",
                "Hold to record",
                v.hold_to_record,
                |d, on, cx| d.set_voice(|v| v.hold_to_record = on, cx),
                cx,
            ))
            .child(switch_row(
                "voice-hands-free",
                "Keep listening after each reply",
                v.hands_free,
                |d, on, cx| d.set_voice(|v| v.hands_free = on, cx),
                cx,
            ))
            .child(switch_row(
                "voice-conversational-replies",
                "Conversational replies in voice calls",
                v.conversational_replies,
                |d, on, cx| d.set_voice(|v| v.conversational_replies = on, cx),
                cx,
            ))
            .child(
                token_row("Offline conversations", t).child(
                    button("voice-local-providers")
                        .label("Local providers")
                        .on_click(cx.listener(|d, _, _, cx| d.open_section("providers", cx))),
                ),
            )
            .into_any_element()
    }

    fn clear_alias_fields(&mut self) {
        self.fields
            .retain(|key, _| !key.starts_with("voice-alias-"));
    }

    fn voice_aliases(
        &mut self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let aliases = self.settings.voice.dictation_aliases.clone();
        let projects: Vec<(String, String)> = self
            .settings
            .projects
            .iter()
            .filter(|p| p.archived_at.is_none())
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();

        let body: AnyElement = if aliases.is_empty() {
            empty(
                "No aliases yet. Add words or phrases that dictation often misspells.",
                t,
            )
            .into_any_element()
        } else {
            let mut rows = Vec::with_capacity(aliases.len());
            for (index, alias) in aliases.into_iter().enumerate() {
                let spoken_key = format!("voice-alias-spoken-{index}");
                let written_key = format!("voice-alias-written-{index}");
                let scope_key = format!("voice-alias-scope-{index}");
                let spoken_field = self.text_field(
                    spoken_key,
                    "Spoken phrase",
                    &alias.spoken,
                    "Spoken (e.g. g p u i)",
                    Some(156.),
                    move |d, value, cx| {
                        let trimmed = value.trim().to_owned();
                        d.set_voice(
                            |v| {
                                if let Some(entry) = v.dictation_aliases.get_mut(index) {
                                    entry.spoken = trimmed;
                                }
                            },
                            cx,
                        );
                    },
                    window,
                    cx,
                );
                let written_field = self.text_field(
                    written_key,
                    "Replacement text",
                    &alias.written,
                    "Written (e.g. GPUI)",
                    Some(156.),
                    move |d, value, cx| {
                        let trimmed = value.trim().to_owned();
                        d.set_voice(
                            |v| {
                                if let Some(entry) = v.dictation_aliases.get_mut(index) {
                                    entry.written = trimmed;
                                }
                            },
                            cx,
                        );
                    },
                    window,
                    cx,
                );

                let mut scope_options: Vec<(Option<String>, SharedString)> =
                    vec![(None, "All projects".into())];
                scope_options.extend(
                    projects
                        .iter()
                        .map(|(id, name)| (Some(id.clone()), name.clone().into())),
                );
                let current_scope = match &alias.project_id {
                    None => "All projects".to_owned(),
                    Some(id) => projects.iter().find(|(pid, _)| pid == id).map_or_else(
                        || {
                            scope_options.push((Some(id.clone()), "Removed project".into()));
                            "Removed project".to_owned()
                        },
                        |(_, name)| name.clone(),
                    ),
                };
                let scope_select = self
                    .select(
                        scope_key,
                        "Alias scope",
                        current_scope,
                        scope_options,
                        &alias.project_id,
                        move |d, picked, cx| {
                            d.set_voice(
                                |v| {
                                    if let Some(entry) = v.dictation_aliases.get_mut(index) {
                                        entry.project_id = picked;
                                    }
                                },
                                cx,
                            );
                        },
                        window,
                        cx,
                    )
                    .w(px(148.))
                    .flex_none();

                let remove = icon_button(
                    SharedString::from(format!("voice-alias-remove-{index}")),
                    IconName::Trash,
                    "Remove alias",
                    false,
                    cx,
                )
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.clear_alias_fields();
                    d.set_voice(
                        |v| {
                            if index < v.dictation_aliases.len() {
                                v.dictation_aliases.remove(index);
                            }
                        },
                        cx,
                    );
                }));

                rows.push(
                    div()
                        .id(SharedString::from(format!("voice-alias-row-{index}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .child(spoken_field)
                        .child(written_field)
                        .child(div().flex_1())
                        .child(scope_select)
                        .child(remove)
                        .into_any_element(),
                );
            }
            list_box(rows, t).into_any_element()
        };

        Section::new("Dictation aliases")
            .action(
                button("voice-alias-add")
                    .icon(IconName::Plus)
                    .label("Add alias")
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.set_voice(
                            |v| {
                                v.dictation_aliases.push(DictationAlias {
                                    spoken: String::new(),
                                    written: String::new(),
                                    project_id: None,
                                });
                            },
                            cx,
                        );
                    })),
            )
            .child(body)
            .into_any_element()
    }

    fn voice_models(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.voice.running.is_some();
        let enabled = self.settings.voice.enabled;
        let installing = self.voice.installing();
        let active_pack = Pack::for_engine(self.settings.voice.engine);
        let needed_for_calls: Vec<Pack> = [active_pack, Pack::Recognition]
            .into_iter()
            .filter(|pack| !pack.installed())
            .collect();

        let missing_pocket_clips = self
            .voice
            .scan
            .as_ref()
            .map_or_else(models::missing_pocket_clips, |s| s.missing_pocket_clips);

        let mut rows: Vec<AnyElement> = PACKS
            .iter()
            .enumerate()
            .filter(|(_, (pack, ..))| enabled || pack.installed())
            .map(|(i, &(pack, title, role, remove_id, download))| {
                let installed = pack.installed();
                let installing_this = installing.is_some_and(|list| list.contains(&pack));
                let missing_clips = if pack == Pack::Pocket && installed {
                    missing_pocket_clips
                } else {
                    0
                };
                let detail = if installing_this {
                    self.voice.activity.clone()
                } else if installed {
                    let size = self.voice.scan.as_ref().map_or(0, |s| s.sizes[i]);
                    let base = if size > 0 {
                        format!("{role} · Ready offline, {}", megabytes(size))
                    } else {
                        format!("{role} · Ready offline")
                    };
                    if missing_clips > 0 {
                        let noun = if missing_clips == 1 {
                            "voice sample"
                        } else {
                            "voice samples"
                        };
                        format!("{base} ({missing_clips} {noun} missing)")
                    } else {
                        base
                    }
                } else {
                    format!("{role} · Not downloaded, {download}")
                };
                let row = described_token_row(remove_id, title, detail, t);
                if installed {
                    let confirm = self.voice.removing == Some(RemoveTarget::Pack(pack));
                    let retry = (missing_clips > 0).then(|| {
                        button("retry-pocket-clips")
                            .label("Fetch samples")
                            .disabled(busy)
                            .on_click(cx.listener(|d, _, _, cx| {
                                d.download_packs(vec![Pack::Pocket], cx);
                            }))
                            .into_any_element()
                    });
                    row.children(retry)
                        .child(remove_button(
                            remove_id,
                            "Confirm",
                            confirm,
                            busy,
                            move |d, confirm, cx| {
                                d.remove_pack(RemoveTarget::Pack(pack), confirm, cx);
                            },
                            cx,
                        ))
                        .into_any_element()
                } else {
                    row.child(
                        button(SharedString::from(format!("download-{remove_id}")))
                            .label("Download")
                            .disabled(busy)
                            .on_click(cx.listener(move |d, _, _, cx| {
                                d.download_packs(vec![pack], cx);
                            })),
                    )
                    .into_any_element()
                }
            })
            .collect();

        let legacy_rows: Vec<(models::LegacyPack, u64)> = match &self.voice.scan {
            Some(scan) => scan.legacy.clone(),
            None => models::LEGACY_PACKS
                .iter()
                .copied()
                .filter(|pack| models::legacy_installed(*pack))
                .map(|pack| (pack, 0))
                .collect(),
        };
        for (legacy, legacy_size) in legacy_rows {
            let detail = if legacy_size > 0 {
                format!("{}, {}", legacy.note, megabytes(legacy_size))
            } else {
                legacy.note.to_owned()
            };
            let confirm = self.voice.removing == Some(RemoveTarget::Legacy(legacy));
            rows.push(
                described_token_row(legacy.id, legacy.title, detail, t)
                    .child(remove_button(
                        legacy.id,
                        "Confirm",
                        confirm,
                        busy,
                        move |d, confirm, cx| {
                            d.remove_pack(RemoveTarget::Legacy(legacy), confirm, cx);
                        },
                        cx,
                    ))
                    .into_any_element(),
            );
        }

        let action = if installing.is_some() {
            Some(
                button("cancel-voice-packs")
                    .label("Cancel")
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.voice.stop();
                        d.rescan(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        } else if enabled && !needed_for_calls.is_empty() {
            let packs = needed_for_calls.clone();
            Some(
                button("download-voice-packs")
                    .primary()
                    .icon(IconName::DownloadSimple)
                    .label("Download voice packs")
                    .disabled(busy)
                    .on_click(cx.listener(move |d, _, _, cx| d.download_packs(packs.clone(), cx)))
                    .into_any_element(),
            )
        } else {
            None
        };

        Section::new("Models")
            .action(
                div().flex().gap_2().children(action).child(
                    button("voice-folder")
                        .label("Show folder")
                        .on_click(cx.listener(|d, _, _, cx| match Pack::folder() {
                            Ok(folder) => {
                                let _ = std::fs::create_dir_all(&folder);
                                patchwork_ui::open_with_system(&folder, cx);
                            }
                            Err(error) => {
                                d.error = Some(format!("{error:#}"));
                                cx.notify();
                            }
                        })),
                ),
            )
            .child(list_box(rows, t))
            .into_any_element()
    }
}

pub(super) fn sections(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Vec<AnyElement> {
    let t = *theme(cx);
    if d.voice.scan.is_none() && d.voice.scanning.is_none() {
        d.rescan(cx);
    }
    let mut out = vec![d.voice_toggle(&t, cx)];
    if d.settings.voice.enabled {
        out.push(d.voices(&t, window, cx));
        out.push(d.voice_playback(&t, window, cx));
        out.push(d.voice_conversation(&t, window, cx));
        out.push(d.voice_aliases(&t, window, cx));
        out.push(d.voice_models(&t, cx));
    } else if PACKS.iter().any(|(pack, ..)| pack.installed()) || models::any_legacy_installed() {
        out.push(d.voice_models(&t, cx));
    }
    out
}
