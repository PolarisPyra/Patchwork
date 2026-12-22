use gpui::{AnyElement, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::settings::{VoiceCadence, VoiceEngine, VoiceGender};
use patchwork_ui::icons::{IconName, Spinner};
use patchwork_ui::{Theme, fs_md, fs_sm, radius};
use quilt::Disableable as _;
use quilt::Radio;
use quilt::Selectable as _;
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;

use super::Onboarding;
use super::rows::{heading, picked};
use crate::chat::composer::voice::engine::{Audio, Event, FRAME, Job};
use crate::chat::composer::voice::level_meter;
use crate::chat::composer::voice::models::{self, Pack};

const SAMPLE: &str = "Hi, this is Patchwork. What would you like to work on today?";

const ENGINES: [VoiceEngine; 2] = [VoiceEngine::Pocket, VoiceEngine::Kokoro];

const GENDERS: [(VoiceGender, &str); 3] = [
    (VoiceGender::All, "All"),
    (VoiceGender::Female, "Female"),
    (VoiceGender::Male, "Male"),
];

const CADENCES: [(VoiceCadence, &str); 3] = [
    (VoiceCadence::Natural, "Natural"),
    (VoiceCadence::Calm, "Calm"),
    (VoiceCadence::Crisp, "Crisp"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VoiceRun {
    Download,
    Preview,
    Test,
}

impl Onboarding {
    pub(super) fn downloading_voice(&self) -> bool {
        self.voice_task.is_some() && self.voice_run == VoiceRun::Download
    }

    fn run_voice(&mut self, job: Job, cx: &mut Context<Self>) {
        self.voice_error = None;
        self.voice_run = match job {
            Job::Test => VoiceRun::Test,
            Job::Read(_) => VoiceRun::Preview,
            _ => VoiceRun::Download,
        };
        self.voice_heard = None;
        self.voice_level = 0.;
        let audio = match Audio::start(job, self.settings.voice.clone()) {
            Ok(audio) => audio,
            Err(error) => {
                self.voice_error = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        "Starting".clone_into(&mut self.voice_status);
        self.voice_task = Some(cx.spawn(async move |this, cx| {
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
                let alive = this.update(cx, |this, cx| {
                    if let Some(level) = level {
                        this.voice_level = level;
                    }
                    if heard.is_some() {
                        this.voice_heard = heard;
                    }
                    if let Some(error) = done {
                        if this.voice_run == VoiceRun::Test && error.is_none() {
                            this.voice_heard.get_or_insert_default();
                        }
                        this.voice_error = error;
                        this.voice_task = None;
                    } else if let Some(status) = status {
                        this.voice_status = status;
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

    fn cancel_voice(&mut self, cx: &mut Context<Self>) {
        self.voice_task = None;
        cx.notify();
    }
}

pub fn voice_step(this: &Onboarding, t: &Theme, cx: &mut Context<Onboarding>) -> AnyElement {
    let voice = &this.settings.voice;
    let enabled = voice.enabled;
    let toggle_row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(heading("Enable voice mode"))
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(if enabled {
                            "Choose a model and download only the packs you want."
                        } else {
                            "No models are installed. You can turn this on later in Settings > Voice."
                        }),
                ),
        )
        .child(
            patchwork_ui::switch("setup-voice-enabled", "Enable voice mode", enabled, t).on_click(
                cx.listener(move |this, _, _, cx| {
                    let next = !enabled;
                    if !next {
                        this.voice_task = None;
                    }
                    this.save(|s| s.voice.enabled = next, cx);
                }),
            ),
        );

    if !enabled {
        return div()
            .flex()
            .flex_col()
            .gap_4()
            .child(toggle_row)
            .into_any_element();
    }

    let engine = voice.engine;
    let gender = voice.gender;
    let cadence = voice.cadence;
    let selected_voice = models::resolve_voice(engine, gender, &voice.reply);
    let downloading = this.downloading_voice();
    let previewing = this.voice_task.is_some() && this.voice_run == VoiceRun::Preview;
    let testing = this.voice_task.is_some() && this.voice_run == VoiceRun::Test;
    let busy = this.saving || this.voice_task.is_some();

    let engine_cards: Vec<_> = ENGINES
        .iter()
        .map(|&candidate| {
            let (name, best_at, size) = models::engine_info(candidate);
            let active = candidate == engine;
            let installed = Pack::for_engine(candidate).installed();
            let meta = if installed {
                format!("Ready offline, {size}")
            } else {
                size.to_owned()
            };
            let card = Radio::new(SharedString::from(format!("setup-voice-engine-{name}")))
                .accessibility_label(name)
                .checked(active)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .rounded(px(radius()))
                .border_1()
                .p_3()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.save(
                        |s| {
                            s.voice.engine = candidate;
                            s.voice.reply =
                                models::resolve_voice(candidate, s.voice.gender, &s.voice.reply)
                                    .reply();
                        },
                        cx,
                    );
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(fs_md()))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if active { t.text } else { t.text_muted })
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(px(fs_sm()))
                                .text_color(t.text_subtle)
                                .child(meta),
                        ),
                )
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(best_at),
                );
            if active {
                picked(card, t)
            } else {
                card.border_color(t.border)
            }
        })
        .collect();

    let gender_group = segmented_choices(
        "setup-voice-gender",
        "Voice gender",
        gender,
        &GENDERS,
        t,
        |this, next, cx| {
            this.save(
                |s| {
                    s.voice.gender = next;
                    s.voice.reply =
                        models::resolve_voice(s.voice.engine, next, &s.voice.reply).reply();
                },
                cx,
            );
        },
        cx,
    );

    let catalog = models::catalog(engine, gender);
    let voice_values: Vec<_> = catalog.iter().map(models::VoiceOption::reply).collect();
    let (fg, muted) = (t.text, t.text_muted);
    let voice_buttons = quilt::button_group(
        "setup-voice-names",
        catalog.iter().enumerate().map(|(i, option)| {
            let checked = option.voice == selected_voice.voice;
            patchwork_ui::button(SharedString::from(format!("setup-voice-name-{i}")))
                .label(option.name)
                .accessibility_label(format!("{}, {}", option.name, option.detail))
                .selected(checked)
                .h_7()
                .flex_none()
                .px_3()
                .text_size(px(fs_sm()))
                .text_color(if checked { fg } else { muted })
        }),
        cx.listener(move |this, &i: &usize, _, cx| {
            if let Some(reply) = voice_values.get(i).cloned() {
                this.save(|s| s.voice.reply = reply, cx);
            }
        }),
    )
    .flex_wrap()
    .gap_1p5();

    let cadence_group = segmented_choices(
        "setup-voice-cadence",
        "Cadence",
        cadence,
        &CADENCES,
        t,
        |this, next, cx| {
            this.save(|s| s.voice.cadence = next, cx);
        },
        cx,
    );

    let voice_pack = Pack::for_engine(engine);
    let voice_installed = voice_pack.installed();
    let rec_installed = Pack::Recognition.installed();
    let (engine_name, _, engine_size) = models::engine_info(engine);

    let preview_action = voice_installed.then(|| {
        if previewing {
            patchwork_ui::button("setup-voice-preview-stop")
                .small()
                .icon(IconName::Stop)
                .label("Stop preview")
                .on_click(cx.listener(|this, _, _, cx| this.cancel_voice(cx)))
        } else {
            patchwork_ui::button("setup-voice-preview")
                .small()
                .icon(IconName::Play)
                .label(format!("Preview {}", selected_voice.name))
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.run_voice(Job::Read(SAMPLE.into()), cx);
                }))
        }
    });

    let packs = [
        (voice_pack, engine_name, engine_size),
        (Pack::Recognition, "Speech recognition", "54 MB"),
    ];
    let missing: Vec<Pack> = packs
        .iter()
        .map(|(pack, ..)| *pack)
        .filter(|pack| !pack.installed())
        .collect();
    let missing_mb: u32 = missing.iter().copied().map(Pack::download_mb).sum();
    let missing_pocket_clips = models::missing_pocket_clips();

    let pack_rows = packs.iter().map(|&(pack, name, size)| {
        let installed = pack.installed();
        let missing_clips = if pack == Pack::Pocket && installed {
            missing_pocket_clips
        } else {
            0
        };
        let detail = if downloading && (!installed || missing_clips > 0) {
            this.voice_status.clone()
        } else if installed && missing_clips > 0 {
            let noun = if missing_clips == 1 {
                "voice sample"
            } else {
                "voice samples"
            };
            format!("Ready offline ({missing_clips} {noun} missing)")
        } else if installed {
            "Ready offline".to_owned()
        } else {
            format!("Not downloaded, {size}")
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(fs_md()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .when(downloading && (!installed || missing_clips > 0), |d| {
                                d.child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
                            })
                            .child(detail),
                    ),
            )
            .when(!installed && !downloading, |row| {
                row.child(
                    patchwork_ui::button(SharedString::from(format!("setup-download-{name}")))
                        .small()
                        .label(format!("Download ({size})"))
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_voice(Job::Install(vec![pack]), cx);
                        })),
                )
            })
            .when(installed && missing_clips > 0 && !downloading, |row| {
                row.child(
                    patchwork_ui::button("setup-retry-pocket-clips")
                        .small()
                        .label("Fetch samples")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_voice(Job::Install(vec![Pack::Pocket]), cx);
                        })),
                )
            })
    });
    let pack_rows: Vec<_> = pack_rows.collect();

    let primary_download = if downloading {
        Some(
            patchwork_ui::action_button("setup-voice-cancel")
                .outline()
                .label("Cancel")
                .on_click(cx.listener(|this, _, _, cx| this.cancel_voice(cx))),
        )
    } else if missing.len() > 1 {
        let to_install = missing.clone();
        Some(
            patchwork_ui::action_button("setup-voice-download-all")
                .primary()
                .label(format!("Download for voice calls ({missing_mb} MB)"))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_voice(Job::Install(to_install.clone()), cx);
                })),
        )
    } else {
        None
    };

    let test = (rec_installed && !downloading).then(|| microphone_test(this, testing, t, cx));

    div()
        .flex()
        .flex_col()
        .gap_5()
        .child(toggle_row)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(heading("Voice model"))
                .child(
                    div()
                        .id("setup-voice-engines")
                        .role(Role::RadioGroup)
                        .aria_label("Voice model")
                        .flex()
                        .gap_3()
                        .children(engine_cards),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(heading("Voice"))
                        .child(gender_group),
                )
                .child(voice_buttons)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(div().text_size(px(fs_sm())).text_color(t.text_muted).child(
                            format!("{} · {}", selected_voice.name, selected_voice.detail),
                        ))
                        .children(preview_action),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .text_size(px(fs_sm()))
                                .text_color(t.text_muted)
                                .child("Cadence"),
                        )
                        .child(cadence_group),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("Downloads"))
                .child(
                    div()
                        .id("setup-voice-packs")
                        .role(Role::Status)
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(pack_rows),
                )
                .when_some(primary_download, |d, action| d.child(div().child(action))),
        )
        .children(test)
        .when_some(this.voice_error.clone(), |d, e| {
            d.child(
                div()
                    .id("setup-voice-error")
                    .role(Role::Alert)
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(e),
            )
        })
        .into_any_element()
}

fn segmented_choices<T: Copy + PartialEq + 'static>(
    id: &'static str,
    label: &'static str,
    value: T,
    options: &[(T, &'static str)],
    t: &Theme,
    pick: impl Fn(&mut Onboarding, T, &mut Context<Onboarding>) + 'static,
    cx: &mut Context<Onboarding>,
) -> AnyElement {
    let values: Vec<T> = options.iter().map(|(option, _)| *option).collect();
    let (fg, muted) = (t.text, t.text_muted);
    div()
        .id(SharedString::from(format!("{id}-group")))
        .role(Role::RadioGroup)
        .aria_label(label)
        .child(
            quilt::button_group(
                SharedString::from(format!("{id}-buttons")),
                options.iter().enumerate().map(|(i, &(option, text))| {
                    let checked = option == value;
                    patchwork_ui::button(SharedString::from(format!("{id}-{i}")))
                        .label(text)
                        .accessibility_label(text)
                        .selected(checked)
                        .h_7()
                        .flex_none()
                        .px_3()
                        .text_size(px(fs_sm()))
                        .text_color(if checked { fg } else { muted })
                }),
                cx.listener(move |this, &i: &usize, _, cx| pick(this, values[i], cx)),
            )
            .gap_1p5(),
        )
        .into_any_element()
}

fn microphone_test(
    this: &Onboarding,
    testing: bool,
    t: &Theme,
    cx: &mut Context<Onboarding>,
) -> AnyElement {
    let words = if testing {
        Some(match this.voice_status.strip_prefix("Listening") {
            Some(words) if words.trim().is_empty() => "Say something".to_owned(),
            Some(words) => words.trim().to_owned(),
            None => this.voice_status.clone(),
        })
    } else {
        this.voice_heard.as_ref().map(|text| {
            if text.is_empty() {
                "Didn't hear anything".to_owned()
            } else {
                format!("Heard \u{201c}{text}\u{201d}")
            }
        })
    };
    let action = if testing {
        patchwork_ui::action_button("setup-voice-test-stop")
            .outline()
            .label("Stop")
            .on_click(cx.listener(|this, _, _, cx| this.cancel_voice(cx)))
    } else {
        patchwork_ui::action_button("setup-voice-test")
            .outline()
            .label(if this.voice_heard.is_some() {
                "Test again"
            } else {
                "Test microphone"
            })
            .on_click(cx.listener(|this, _, _, cx| this.run_voice(Job::Test, cx)))
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(heading("Microphone"))
        .child(
            div()
                .id("setup-voice-test")
                .role(Role::Status)
                .flex()
                .items_center()
                .gap_3()
                .child(action)
                .when(testing, |d| d.child(level_meter(this.voice_level, t)))
                .when_some(words, |d, words| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child(words),
                    )
                }),
        )
        .into_any_element()
}
