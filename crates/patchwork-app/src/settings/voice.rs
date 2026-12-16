use gpui::component::Disableable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::{AnyElement, SharedString, Task, Window, div, prelude::*, px};
use patchwork_client::local::core::settings::{ReplyVoice, VoiceSettings};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, button, fs_sm, theme};

use super::SettingsDialog;
use super::controls::{
    Section, described_token_row, list_box, remove_button, segmented, switch_row, token_row,
};
use crate::chat::composer::voice::{
    engine::{self, Audio, Event, FRAME, Job},
    level_meter,
    models::Pack,
};

const SAMPLE: &str = "Hi, this is Patchwork. What would you like to work on today?";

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

const PACKS: [(Pack, &str, &str, &str); 3] = [
    (Pack::Voices, "Kokoro voices", "remove-kokoro", "320 MB"),
    (
        Pack::Recognition,
        "Speech recognition",
        "remove-recognition",
        "310 MB",
    ),
    (
        Pack::Whisper,
        "Dictation languages",
        "remove-whisper",
        "210 MB",
    ),
];

fn built_in() -> [(ReplyVoice, &'static str, &'static str); 11] {
    use ReplyVoice::{Adam, Bella, Blend, Emma, George, Isabella, Lewis, Michael, Nicole, Sarah, Sky};
    [
        (Bella, "Bella", "American English, female"),
        (Michael, "Michael", "American English, male"),
        (Sarah, "Sarah", "American English, female"),
        (Nicole, "Nicole", "American English, female, soft"),
        (Sky, "Sky", "American English, female"),
        (Adam, "Adam", "American English, male"),
        (Blend, "Blend", "American English, female"),
        (Emma, "Emma", "British English, female"),
        (Isabella, "Isabella", "British English, female"),
        (George, "George", "British English, male"),
        (Lewis, "Lewis", "British English, male"),
    ]
}

#[derive(Clone, PartialEq)]
enum Running {
    Preview(ReplyVoice),
    Install,
    Test,
}

struct Scan {
    sizes: [u64; PACKS.len()],
    microphones: Vec<String>,
    speakers: Vec<String>,
}

pub(super) struct Library {
    running: Option<Running>,
    activity: String,
    task: Option<Task<()>>,
    scan: Option<Scan>,
    scanning: Option<Task<()>>,
    removing: Option<Pack>,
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
                    Scan {
                        sizes: PACKS.map(|(pack, ..)| pack.disk_size()),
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
                let mut status = None;
                let mut level = None;
                let mut heard = None;
                let done = loop {
                    match audio.events.try_recv() {
                        Ok(Event::Status(next)) => {
                            next.label().clone_into(&mut phase);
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
                        Err(std::sync::mpsc::TryRecvError::Empty) => break None,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break Some(None),
                    }
                };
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
                .child("Download voice packs first")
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

    fn download_packs(&mut self, cx: &mut Context<Self>) {
        self.run_voice(
            Running::Install,
            Job::Install(vec![Pack::Voices, Pack::Recognition]),
            self.settings.voice.clone(),
            cx,
        );
    }

    fn set_voice(&mut self, change: impl FnOnce(&mut VoiceSettings), cx: &mut Context<Self>) {
        self.update(|s| change(&mut s.voice), cx);
    }

    fn remove_pack(&mut self, pack: Pack, confirm: bool, cx: &mut Context<Self>) {
        if !confirm {
            self.voice.removing = Some(pack);
            cx.notify();
            return;
        }
        self.voice.removing = None;
        if let Err(error) = pack.remove() {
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
        let playing = self.voice.running.as_ref() == Some(&Running::Preview(voice.clone()));
        let installing = self.voice.running == Some(Running::Install);
        let label = if playing {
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
            .disabled(installing)
            .on_click(cx.listener(move |d, _, _, cx| {
                cx.stop_propagation();
                d.preview_voice(voice.clone(), cx);
            }))
            .into_any_element()
    }

    fn voices(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.settings.voice.reply.clone();
        let voices = built_in();
        let title = voices
            .iter()
            .find(|(v, ..)| *v == chosen)
            .map_or("Bella", |(_, title, _)| *title);
        let options: Vec<(ReplyVoice, SharedString)> = voices
            .into_iter()
            .map(|(voice, title, detail)| (voice, format!("{title} · {detail}").into()))
            .collect();
        let row = match &self.voice.running {
            Some(Running::Preview(v)) if *v == chosen => {
                described_token_row("voice", "Voice", self.voice.activity.clone(), t)
            }
            _ => token_row("Voice", t),
        };
        let picker = row
            .child(self.preview_button("voice", title, chosen.clone(), cx))
            .child(
                self.select(
                    "voice-reply",
                    "Voice",
                    title,
                    options,
                    &chosen,
                    |d, picked, cx| d.set_voice(|v| v.reply = picked, cx),
                    window,
                    cx,
                )
                .w_64(),
            );
        Section::new("Reply voice")
            .child(list_box(vec![picker.into_any_element()], t))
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
            .child(
                token_row("Offline conversations", t).child(
                    button("voice-local-providers")
                        .label("Local providers")
                        .on_click(cx.listener(|d, _, _, cx| d.open_section("providers", cx))),
                ),
            )
            .into_any_element()
    }

    fn voice_models(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.voice.running.is_some();
        let installing = self.voice.running == Some(Running::Install);
        let missing = PACKS.iter().any(|(pack, ..)| !pack.installed());
        let rows = PACKS
            .iter()
            .enumerate()
            .map(|(i, &(pack, title, remove_id, download))| {
                let installed = pack.installed();
                let detail = if installing && !installed {
                    self.voice.activity.clone()
                } else if installed {
                    let size = self.voice.scan.as_ref().map_or(0, |s| s.sizes[i]);
                    if size > 0 {
                        format!("Ready offline, {}", megabytes(size))
                    } else {
                        "Ready offline".to_owned()
                    }
                } else {
                    format!("Not downloaded, {download}")
                };
                let row = described_token_row(remove_id, title, detail, t);
                if installed {
                    let confirm = self.voice.removing == Some(pack);
                    row.child(remove_button(
                        remove_id,
                        "Confirm",
                        confirm,
                        busy,
                        move |d, confirm, cx| d.remove_pack(pack, confirm, cx),
                        cx,
                    ))
                    .into_any_element()
                } else {
                    row.into_any_element()
                }
            })
            .collect();
        let action = if installing {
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
        } else if missing {
            Some(
                button("download-voice-packs")
                    .primary()
                    .icon(IconName::DownloadSimple)
                    .label("Download voice packs")
                    .disabled(busy)
                    .on_click(cx.listener(|d, _, _, cx| d.download_packs(cx)))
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
                                cx.open_with_system(&folder);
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
    vec![
        d.voices(&t, window, cx),
        d.voice_playback(&t, window, cx),
        d.voice_conversation(&t, window, cx),
        d.voice_models(&t, cx),
    ]
}
