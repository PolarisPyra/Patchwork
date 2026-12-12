use gpui::{AnyElement, FontWeight, Role, div, prelude::*, px};
use gpui::component::Disableable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use patchwork_ui::icons::Spinner;
use patchwork_ui::{Theme, fs_lg, fs_sm};

use super::Onboarding;
use super::rows::heading;
use crate::chat::composer::voice::engine::{Audio, Event, FRAME, Job};
use crate::chat::composer::voice::level_meter;
use crate::chat::composer::voice::models::Pack;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VoiceRun {
    Download,
    Test,
}

const PACKS: [(Pack, &str, &str); 2] = [
    (Pack::Voices, "Kokoro voices", "320 MB"),
    (Pack::Recognition, "Speech recognition", "310 MB"),
];

impl Onboarding {
    pub(super) fn downloading_voice(&self) -> bool {
        self.voice_task.is_some() && self.voice_run == VoiceRun::Download
    }

    fn run_voice(&mut self, job: Job, cx: &mut Context<Self>) {
        self.voice_error = None;
        self.voice_run = if matches!(job, Job::Test) {
            VoiceRun::Test
        } else {
            VoiceRun::Download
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
    let downloading = this.downloading_voice();
    let testing = this.voice_task.is_some() && this.voice_run == VoiceRun::Test;
    let mut missing = false;
    let rows = PACKS.iter().map(|&(pack, name, size)| {
        let installed = pack.installed();
        missing |= !installed;
        let detail = if installed {
            "Ready offline".to_owned()
        } else if downloading {
            this.voice_status.clone()
        } else {
            format!("Not downloaded, {size}")
        };
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_size(px(fs_lg()))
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
                    .when(downloading && !installed, |d| {
                        d.child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
                    })
                    .child(detail),
            )
    });
    let rows: Vec<_> = rows.collect();
    let test = (!missing && !downloading).then(|| microphone_test(this, testing, t, cx));
    let action = if downloading {
        Some(
            patchwork_ui::action_button("setup-voice-cancel")
                .outline()
                .label("Cancel")
                .on_click(cx.listener(|this, _, _, cx| this.cancel_voice(cx))),
        )
    } else if missing {
        Some(
            patchwork_ui::action_button("setup-voice-download")
                .primary()
                .label("Download voice packs")
                .disabled(this.saving || testing)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.run_voice(Job::Install(vec![Pack::Voices, Pack::Recognition]), cx);
                })),
        )
    } else {
        None
    };
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(heading("Voice packs"))
        .child(
            div()
                .id("setup-voice-packs")
                .role(Role::Status)
                .flex()
                .flex_col()
                .gap_4()
                .children(rows),
        )
        .when_some(action, |d, action| d.child(div().child(action)))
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
