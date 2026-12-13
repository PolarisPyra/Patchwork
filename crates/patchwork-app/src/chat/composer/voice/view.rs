use std::sync::atomic::Ordering;
use gpui::{AnyElement, div, prelude::*, px, relative};
use gpui::component::Sizable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::{Theme, fs_md, radius_lg, radius_sm, icons::PhosphorIcon};
use super::{Composer, Session, Phase};
use gpui::{Animation, AnimationExt as _, ease_out_quint};

impl Phase {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Starting => "Starting voice",
            Self::Downloading => "Downloading",
            Self::Preparing => "Preparing voice models",
            Self::Listening => "Listening",
            Self::Waiting => "Thinking",
            Self::Synthesizing => "Preparing audio",
            Self::Speaking => "Speaking",
        }
    }
}

impl Composer {
    fn last_reply<'a>(&self, cx: &'a gpui::App) -> Option<&'a str> {
        self.host
            .chat(cx)?
            .messages
            .iter()
            .rfind(|m| {
                m.role == patchwork_domain::chats::Role::Assistant
                    && m.status == patchwork_domain::chats::MessageStatus::Complete
                    && !m.text.trim().is_empty()
            })
            .map(|m| m.text.as_str())
    }

    pub(in crate::chat::composer) fn voice_button(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reading = self
            .voice
            .as_ref()
            .is_some_and(|v| v.read_only && v.then.is_none());
        let installing = self.voice.as_ref().is_some_and(|v| v.then.is_some());
        let has_reply = self.voice.is_none() && self.last_reply(cx).is_some();
        let speaker = has_reply.then(|| {
            patchwork_ui::button("read-aloud")
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(t.text)
                        .hover(t.bg_hover)
                        .active(t.bg_hover),
                )
                .size_7()
                .p_0()
                .rounded_full()
                .icon(PhosphorIcon::SpeakerHigh)
                .tooltip("Read last reply aloud")
                .accessibility_label("Read last reply aloud")
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(text) = this.last_reply(cx).map(str::to_owned) {
                        this.toggle_voice(Some(text), window, cx);
                    }
                }))
        });
        let (label, glyph) = if installing {
            ("Cancel download", PhosphorIcon::X)
        } else if reading {
            ("Stop reading", PhosphorIcon::SpeakerSlash)
        } else if self.voice.is_some() {
            ("End voice mode", PhosphorIcon::PhoneDisconnect)
        } else {
            (
                "Voice conversation (sends automatically)",
                PhosphorIcon::Waveform,
            )
        };
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .children(speaker)
            .when(
                self.voice.is_none() && self.voice_offer.is_none(),
                |controls| {
                    controls.child(
                        patchwork_ui::button("composer-dictate")
                            .ghost()
                            .size_7()
                            .p_0()
                            .icon(PhosphorIcon::Microphone)
                            .accessibility_label("Dictate a draft")
                            .tooltip("Dictate a draft to review before sending")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_voice_job(super::Job::Dictate, window, cx);
                            })),
                    )
                },
            )
            .child(
                patchwork_ui::button("composer-voice")
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .foreground(t.bg_editor)
                            .hover(t.text.opacity(0.9))
                            .active(t.text.opacity(0.9)),
                    )
                    .size_7()
                    .p_0()
                    .rounded_full()
                    .bg(t.text)
                    .text_color(t.bg_editor)
                    .accessibility_label(label)
                    .tooltip_with_action(label, &patchwork_ui::actions::ToggleVoice, None)
                    .icon(glyph)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle_voice(None, window, cx)),
                    ),
            )
            .into_any_element()
    }
}

impl Composer {
    pub(in crate::chat::composer) fn offer_bubble(
        &self,
        t: &Theme,
        cx: &mut Context<Composer>,
    ) -> AnyElement {
        use super::models::Pack;
        let size: u32 = self
            .voice_offer
            .as_ref()
            .map(super::missing_packs)
            .unwrap_or_default()
            .into_iter()
            .map(|pack| match pack {
                Pack::Voices => 320,
                Pack::Recognition => 310,
            })
            .sum();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .px_2()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(px(radius_lg()))
                    .rounded_br(px(radius_sm()))
                    .bg(t.bg_selected_muted)
                    .text_color(t.text)
                    .text_size(px(fs_md()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("Voice needs a one-time {size} MB download")),
                    )
                    .child(
                        patchwork_ui::button("voice-offer-later")
                            .ghost()
                            .small()
                            .label("Not now")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.voice_offer = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        patchwork_ui::button("voice-offer-download")
                            .primary()
                            .small()
                            .label("Download")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.download_voice(window, cx)),
                            ),
                    ),
            )
            .with_animation(
                "voice-offer",
                Animation::new(std::time::Duration::from_millis(160)).with_easing(ease_out_quint()),
                gpui::Styled::opacity,
            )
            .into_any_element()
    }
}

impl Session {
    pub(in crate::chat::composer) fn bubble(
        &self,
        t: &Theme,
        cx: &mut Context<Composer>,
    ) -> AnyElement {
        let speaking = self.status == Phase::Speaking;
        let side = if speaking {
            t.text
        } else {
            t.bg_selected_muted
        };
        let ink = if speaking { t.bg_editor } else { t.text };
        let caption = if self.caption.is_empty() && self.status == Phase::Listening {
            "Speak now, Esc to stop".to_owned()
        } else {
            self.caption.clone()
        };
        let waveform = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_0p5()
            .h_5()
            .children(self.levels.iter().map(|level| {
                div()
                    .rounded_full()
                    .w_0p5()
                    .h(relative(0.14 + level * 0.86))
                    .bg(ink)
            }));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .px_2()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1p5()
                    .rounded(px(radius_lg()))
                    .when(speaking, |bubble| bubble.rounded_bl(px(radius_sm())))
                    .when(!speaking, |bubble| bubble.rounded_br(px(radius_sm())))
                    .bg(side)
                    .text_color(ink)
                    .text_size(px(fs_md()))
                    .when(
                        matches!(self.status, Phase::Listening | Phase::Speaking),
                        |row| row.child(waveform),
                    )
                    .child(div().min_w_0().truncate().child(self.status.label()))
                    .when(!caption.is_empty(), |row| {
                        row.child(div().min_w_0().truncate().opacity(0.8).child(caption))
                    }),
            )
            .when(
                !self.read_only && matches!(self.status, Phase::Speaking | Phase::Synthesizing),
                |row| {
                    row.child(
                        patchwork_ui::button("skip-speech")
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .foreground(t.text)
                                    .hover(t.bg_hover)
                                    .active(t.bg_hover),
                            )
                            .size_7()
                            .p_0()
                            .rounded_full()
                            .icon(PhosphorIcon::SpeakerSlash)
                            .tooltip("Skip to listening")
                            .accessibility_label("Skip to listening")
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(session) = &this.voice {
                                    session.audio.skip.store(true, Ordering::Relaxed);
                                }
                            })),
                    )
                },
            )
            .with_animation(
                ("voice-phase", self.status as usize),
                Animation::new(std::time::Duration::from_millis(160)).with_easing(ease_out_quint()),
                gpui::Styled::opacity,
            )
            .into_any_element()
    }
}

pub(crate) fn level_meter(level: f32, t: &Theme) -> gpui::Div {
    div()
        .flex_none()
        .w_24()
        .h_1p5()
        .rounded_full()
        .bg(t.bg_selected_muted)
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(relative(level.clamp(0., 1.)))
                .bg(t.text),
        )
}
