use std::sync::atomic::Ordering;
use gpui::{Anchor, AnyElement, Focusable as _, div, prelude::*, px, relative};
use quilt::Sizable as _;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::editor::Input;
use quilt::overlay::Popover;
use patchwork_ui::{Theme, fs_md, fs_sm, fs_xs, radius, radius_lg, radius_sm, icons::IconName};
use patchwork_client::AppState;
use super::{Composer, Session, Phase};
use gpui::{Animation, AnimationExt as _, ease_out_quint};

impl Phase {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Starting => "Starting voice",
            Self::Downloading => "Downloading",
            Self::Preparing => "Preparing voice models",
            Self::Listening => "Listening",
            Self::Muted => "Paused",
            Self::Waiting => "Thinking",
            Self::Synthesizing => "Preparing audio",
            Self::Speaking => "Speaking",
        }
    }
}

impl Composer {
    pub(in crate::chat::composer) fn voice_button(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.is_live_voice() {
            return self.call_controls(t, cx);
        }
        let dictating = self.voice.as_ref().is_some_and(|v| v.dictate);
        let split =
            (self.voice.is_none() || dictating).then(|| self.dictate_split(dictating, t, cx));
        let split = match split {
            Some(split) if dictating => return split,
            split => split,
        };
        let reading = self
            .voice
            .as_ref()
            .is_some_and(|v| v.read_only && v.then.is_none());
        let installing = self.voice.as_ref().is_some_and(|v| v.then.is_some());
        let (label, glyph) = if installing {
            ("Cancel download", IconName::X)
        } else if reading {
            ("Stop reading", IconName::SpeakerSlash)
        } else if self.voice.is_some() {
            ("End voice mode", IconName::PhoneDisconnect)
        } else {
            ("Live voice conversation", IconName::Headset)
        };
        let button = patchwork_ui::button("composer-voice")
            .size_7()
            .p_0()
            .flex_none()
            .accessibility_label(label)
            .tooltip_with_action(label, &patchwork_ui::actions::ToggleVoice, None)
            .icon(glyph)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_voice(None, window, cx)));
        // The headset sits in a white circle.
        let button = button
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(t.bg_editor)
                    .hover(t.text.opacity(0.9))
                    .active(t.text.opacity(0.9)),
            )
            .rounded_full()
            .bg(t.text)
            .text_color(t.bg_editor);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2p5()
            .children(split)
            .child(button)
            .into_any_element()
    }

    /// The dictation microphone and its arrow, joined on one tinted surface.
    ///
    /// The microphone writes what is said into the draft; the arrow picks the microphone and shows
    /// how loud it hears you.
    fn dictate_split(&self, dictating: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let variant = || {
            ButtonCustomVariant::new(cx)
                .foreground(if dictating { t.text } else { t.text_muted })
                .hover_foreground(t.text)
        };
        let (label, glyph) = if dictating {
            ("Stop dictating", IconName::Stop)
        } else {
            ("Dictate", IconName::Microphone)
        };
        let mic = patchwork_ui::button("composer-dictate")
            .custom(variant())
            .h_7()
            .w_4()
            .p_0()
            .flex_none()
            .child(patchwork_ui::icons::icon(glyph, 16.))
            .accessibility_label(label)
            .tooltip(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                if dictating {
                    this.end_voice(cx);
                } else {
                    let language = AppState::get(cx).settings.voice.dictation_language.clone();
                    this.start_voice_job(super::Job::Dictate(language), None, window, cx);
                }
            }));
        // Look the microphones up ahead of time, so the menu opens with them at once.
        super::engine::prefetch_inputs();
        let picker = self.dictation_menu(variant(), t, cx);
        div()
            .flex()
            .flex_none()
            // 10px at both ends and 8px between the microphone and its arrow.
            .items_center()
            .gap_2()
            .h_7()
            .px_2p5()
            .rounded(px(radius()))
            .bg(t.bg_tint())
            .child(mic)
            .child(div().flex_none().w_px().h_3p5().bg(t.border))
            .child(picker)
            .into_any_element()
    }

    /// The arrow beside the dictation microphone: a live level meter, the microphones to pick
    /// from, and the language dictation listens for.
    fn dictation_menu(
        &self,
        variant: ButtonCustomVariant,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.dictation_menu.open;
        let trigger = patchwork_ui::button("composer-dictate-picker")
            .custom(variant)
            .h_7()
            .w_3()
            .p_0()
            .flex_none()
            .child(patchwork_ui::icons::icon(IconName::CaretDown, 12.))
            .accessibility_label("Choose microphone")
            .tooltip("Choose microphone");
        let body = open.then(|| self.dictation_body(t, cx));
        let composer = cx.entity().downgrade();
        Popover::new("composer-dictate-menu")
            .anchor(Anchor::BottomRight)
            .offset(px(6.))
            .open(open)
            .on_open_change(move |&open, _, cx| {
                _ = composer.update(cx, |c, cx| c.show_dictation_menu(open, cx));
            })
            .trigger(trigger)
            .w(px(260.))
            .p_1()
            .text_color(t.text)
            .children(body)
            .into_any_element()
    }

    /// The open dictation menu: the level meter, the microphones, and the Language row.
    fn dictation_body(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let voice = &AppState::get(cx).settings.voice;
        let chosen = voice.microphone.clone();
        let language = voice.dictation_language.clone();
        let inputs = super::engine::inputs();
        let mut options: Vec<(Option<String>, String)> = vec![(None, "Default".into())];
        options.extend(inputs.iter().map(|name| (Some(name.clone()), name.clone())));
        if let Some(missing) = chosen.as_ref().filter(|c| !inputs.contains(c)) {
            options.push((Some(missing.clone()), format!("{missing} (not connected)")));
        }
        let level = super::engine::input_level(chosen.as_deref()).clamp(0., 1.);
        let meter = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .text_color(t.text_muted)
            .child(patchwork_ui::icons::icon(IconName::Microphone, 14.))
            .child(
                div()
                    .flex_1()
                    .h_1()
                    .rounded(px(radius_sm()))
                    .bg(t.text.opacity(0.12))
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(level))
                            .rounded(px(radius_sm()))
                            .bg(t.accent),
                    ),
            )
            // Draw again next frame while the menu is open, so the bar follows the voice.
            .child(gpui::canvas(
                |_, window, _| window.request_animation_frame(),
                |_, (), _, _| {},
            ));
        let microphones = options.into_iter().enumerate().map(|(i, (name, label))| {
            let picked = name == chosen;
            menu_row(("dictate-microphone", i), label, picked, t).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.pick_microphone(name.clone(), cx);
                    this.show_dictation_menu(false, cx);
                },
            ))
        });
        div()
            .flex()
            .flex_col()
            .text_size(px(fs_sm()))
            .child(meter)
            .children(microphones)
            .child(div().h_px().mx_2().my_1().bg(t.border))
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .pb_0p5()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .child("Dictation settings"),
            )
            .child(self.language_row(&language, t, cx))
    }

    /// The Language row, which names the language dictation listens for and opens the list of
    /// languages beside the menu.
    fn language_row(&self, language: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let picker = self.dictation_menu.languages.as_ref();
        let open = picker.is_some();
        let focus = picker.map(|p| p.search.focus_handle(cx));
        let list = picker.map(|p| language_list(p, language, t, cx));
        let row = div()
            .id("dictate-language-row")
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(px(radius_sm()))
            .cursor_pointer()
            .hover(|row| row.bg(t.bg_hover))
            .child(div().flex_1().child("Language"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(t.text_muted)
                    .child(language_name(language))
                    .child(patchwork_ui::icons::icon(IconName::CaretRight, 12.)),
            );
        let composer = cx.entity().downgrade();
        Popover::new("composer-dictate-languages")
            .anchor(Anchor::LeftCenter)
            .offset(px(6.))
            .open(open)
            .on_open_change(move |&open, window, cx| {
                _ = composer.update(cx, |c, cx| c.show_languages(open, window, cx));
            })
            .when_some(focus, |popover, focus| popover.track_focus(&focus))
            .trigger(LanguageRow {
                row,
                open,
                tint: t.bg_hover,
            })
            .w(px(240.))
            .p_1()
            .text_color(t.text)
            .children(list)
            .into_any_element()
    }
}

/// The dictation menu's Language row, as the trigger of the language list.
#[derive(IntoElement)]
struct LanguageRow {
    row: gpui::Stateful<gpui::Div>,
    /// Whether the language list is open, which keeps the row tinted.
    open: bool,
    tint: gpui::Hsla,
}

impl quilt::overlay::PopoverTrigger for LanguageRow {
    fn popover_open(mut self, open: bool) -> Self {
        self.open = self.open || open;
        self
    }
}

impl RenderOnce for LanguageRow {
    fn render(self, _: &mut gpui::Window, _: &mut gpui::App) -> impl IntoElement {
        let tint = self.tint;
        self.row.when(self.open, |row| row.bg(tint))
    }
}

/// A row of a dictation menu: its label, then a check when it is the one picked.
fn menu_row(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    picked: bool,
    t: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(radius_sm()))
        .cursor_pointer()
        .hover(|row| row.bg(t.bg_hover))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .child(div().flex_none().w(px(14.)).when(picked, |slot| {
            slot.child(patchwork_ui::icons::icon(IconName::Check, 14.))
        }))
}

/// The languages dictation can listen for, by code.
///
/// A plain code is a Whisper language. A regional code shares its base language's Whisper
/// model, except that every English variant other than plain English goes to Whisper instead
/// of the live English model, which only knows American English.
pub(super) const LANGUAGES: [(&str, &str); 42] = [
    ("auto", "Auto"),
    ("en", "English"),
    ("en-IN", "English (India)"),
    ("en-GB", "English (United Kingdom)"),
    ("am", "Amharic"),
    ("ar", "Arabic"),
    ("zh", "Chinese (Mandarin)"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("fr-CA", "French (Canada)"),
    ("de", "German"),
    ("de-AT", "German (Austria)"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ms", "Malay"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("pt-PT", "Portuguese (Portugal)"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("es-419", "Spanish (Latin America)"),
    ("sw", "Swahili"),
    ("sv", "Swedish"),
    ("tl", "Tagalog"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
];

/// The name shown for a language code, or the code itself when it is not in the list.
fn language_name(code: &str) -> gpui::SharedString {
    LANGUAGES
        .iter()
        .find(|(c, _)| *c == code)
        .map_or_else(|| code.to_owned().into(), |(_, name)| (*name).into())
}

/// The languages whose names contain `query`, ignoring case.
pub(super) fn matching_languages(query: &str) -> Vec<(&'static str, &'static str)> {
    let query = query.trim().to_lowercase();
    LANGUAGES
        .iter()
        .copied()
        .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
        .collect()
}

/// The language list beside the dictation menu: a search field, then the matching languages.
fn language_list(
    picker: &super::LanguagePicker,
    language: &str,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> gpui::Div {
    let found = matching_languages(picker.search.read(cx).value());
    let rows: Vec<_> = found
        .iter()
        .enumerate()
        .map(|(i, &(code, name))| {
            menu_row(("dictate-language", i), name, code == language, t)
                .when(i == picker.highlight, |row| row.bg(t.bg_hover))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some(picker) = this.dictation_menu.languages.as_mut()
                        && picker.highlight != i
                    {
                        picker.highlight = i;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_language(code, cx)))
        })
        .collect();
    let empty = rows.is_empty().then(|| {
        div()
            .px_2()
            .py_1()
            .text_color(t.text_muted)
            .child("No matching languages")
    });
    div()
        .flex()
        .flex_col()
        .text_size(px(fs_sm()))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .pb_1()
                .text_color(t.text_muted)
                .child(patchwork_ui::icons::icon(IconName::MagnifyingGlass, 14.))
                .child(
                    div()
                        .flex_1()
                        .text_color(t.text)
                        .child(Input::new(&picker.search).appearance(false).small()),
                ),
        )
        .child(
            div()
                .id("dictate-languages")
                .flex()
                .flex_col()
                .max_h(px(320.))
                .overflow_y_scroll()
                .track_scroll(&picker.scroll)
                .children(rows),
        )
        .children(empty)
}

impl Composer {
    pub(in crate::chat::composer) fn offer_bubble(
        &self,
        t: &Theme,
        cx: &mut Context<Composer>,
    ) -> AnyElement {
        let voice = &AppState::get(cx).settings.voice;
        let size = self.voice_offer.as_ref().map_or(0, |job| {
            super::missing_size(job, voice.engine, &voice.dictation_language)
        });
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
                                this.dismiss_voice_offer(cx);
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

impl Composer {
    /// The controls at the composer's right during a live conversation: the microphone, and the
    /// button that ends the call, or cancels it while voice is still starting.
    fn call_controls(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let session = self.voice.as_ref().filter(|v| v.live);
        let connected = session.is_some_and(|v| {
            v.then.is_none()
                && !matches!(
                    v.status,
                    Phase::Starting | Phase::Downloading | Phase::Preparing
                )
        });
        let muted = session.is_some_and(|v| v.audio.muted.load(Ordering::Relaxed));
        let (mic_label, mic_glyph) = if muted {
            ("Turn microphone on", IconName::MicrophoneSlash)
        } else {
            ("Turn microphone off", IconName::Microphone)
        };
        let quiet = |cx: &mut Context<Self>| {
            ButtonCustomVariant::new(cx)
                .foreground(t.text)
                .hover(t.bg_tint())
                .active(t.bg_tint())
        };
        // The microphone and its arrow stay where the dictation ones were from the moment the
        // call starts, so starting a call swaps only the button beside them.
        let picker = self.microphone_menu(quiet(cx), t, cx);
        let (hold, talking) = session.map_or((false, false), Session::holds_to_record);
        let held_mic = hold.then(|| self.held_mic(talking, t, cx));
        let mic = (!hold).then(|| {
            patchwork_ui::button("composer-call-mic")
                .custom(quiet(cx))
                .h_7()
                .w_4()
                .p_0()
                .flex_none()
                .text_color(t.text_muted)
                .child(patchwork_ui::icons::icon(mic_glyph, 16.))
                .accessibility_label(mic_label)
                .tooltip(mic_label)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_live_mic(cx)))
        });
        // Three dots that follow the sound of the call, as the call's own indicator.
        let levels = session.map_or([0.; 3], |v| {
            let n = v.levels.len();
            [v.levels[n - 5], v.levels[n - 3], v.levels[n - 1]]
        });
        let dots =
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_0p5()
                .children(levels.into_iter().map(|level| {
                    div()
                        .size_1()
                        .rounded_full()
                        .bg(t.accent)
                        .opacity(0.45 + 0.55 * level.clamp(0., 1.))
                }));
        let label = "End call";
        let tip = if connected {
            "End call (Esc)"
        } else {
            "Cancel the call (Esc)"
        };
        let end = patchwork_ui::button("composer-end-call")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(t.bg_hover)
                    .foreground(t.text)
                    .hover(t.bg_hover)
                    .active(t.bg_hover),
            )
            .h_7()
            .px_2p5()
            .flex_none()
            .rounded(px(radius()))
            .text_size(px(fs_sm()))
            .accessibility_label(label)
            .tooltip(tip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(dots)
                    .child(label),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.end_voice(cx);
            }));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h_7()
                    .px_2p5()
                    .rounded(px(radius()))
                    .bg(t.bg_tint())
                    .children(mic)
                    .children(held_mic)
                    .child(div().flex_none().w_px().h_3p5().bg(t.border))
                    .child(picker),
            )
            .child(end)
            .into_any_element()
    }

    /// The call's microphone while it holds to record: held down, the user talks, and letting
    /// go sends the turn. A quick tap leaves it on until the next tap.
    fn held_mic(&self, talking: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        use gpui::MouseButton;
        let label = "Press and hold to record";
        div()
            .id("composer-call-mic")
            .h_7()
            .w_4()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(radius()))
            .cursor_pointer()
            .text_color(if talking { t.text } else { t.text_muted })
            .hover(|s| s.text_color(t.text))
            .child(patchwork_ui::icons::icon(IconName::Microphone, 16.))
            .tooltip(patchwork_ui::text_tooltip(label))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.press_live_mic(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release_live_mic(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release_live_mic(cx)),
            )
            .into_any_element()
    }

    /// The small arrow beside the call's microphone, which picks the microphone to listen on.
    fn microphone_menu(
        &self,
        variant: ButtonCustomVariant,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use quilt::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
        let chosen = AppState::get(cx).settings.voice.microphone.clone();
        let cached = super::engine::inputs_snapshot();
        let inputs = if cached.is_empty() {
            self.voice
                .as_ref()
                .map(|v| v.inputs.clone())
                .unwrap_or_default()
        } else {
            cached
        };
        let mut options: Vec<(Option<String>, String)> = vec![(None, "System default".into())];
        options.extend(inputs.iter().map(|name| (Some(name.clone()), name.clone())));
        if let Some(missing) = chosen.as_ref().filter(|c| !inputs.contains(c)) {
            options.push((Some(missing.clone()), format!("{missing} (not connected)")));
        }
        let hold = AppState::get(cx).settings.voice.hold_to_record;
        let spoken = self.voice.as_ref().is_none_or(Session::speaks_replies);
        let composer = cx.entity().downgrade();
        patchwork_ui::button("composer-call-mic-picker")
            .custom(variant)
            .h_7()
            .w_3()
            .p_0()
            .flex_none()
            .text_color(t.text_muted)
            .child(patchwork_ui::icons::icon(IconName::CaretDown, 12.))
            .accessibility_label("Choose microphone")
            .tooltip("Choose microphone")
            .dropdown_menu(move |menu, _, cx| {
                let _ = composer.update(cx, |c, cx| c.refresh_voice_inputs(cx));
                let live_inputs = super::engine::inputs();
                let active_options = if live_inputs.is_empty() {
                    options.clone()
                } else {
                    let mut fresh: Vec<(Option<String>, String)> =
                        vec![(None, "System default".into())];
                    fresh.extend(
                        live_inputs
                            .iter()
                            .map(|name| (Some(name.clone()), name.clone())),
                    );
                    if let Some(missing) = chosen.as_ref().filter(|c| !live_inputs.contains(c)) {
                        fresh.push((Some(missing.clone()), format!("{missing} (not connected)")));
                    }
                    fresh
                };
                active_options
                    .iter()
                    .map(|(name, label)| {
                        let composer = composer.clone();
                        let pick = name.clone();
                        PopupMenuItem::new(label.clone())
                            .checked(*name == chosen)
                            .on_click(move |_, _, cx| {
                                let pick = pick.clone();
                                let _ = composer.update(cx, |c, cx| c.pick_microphone(pick, cx));
                            })
                    })
                    .fold(menu.min_w(px(200.)), PopupMenu::item)
                    .item({
                        let composer = composer.clone();
                        PopupMenuItem::new("Hold to record").checked(hold).on_click(
                            move |_, _, cx| {
                                let _ = composer.update(cx, Composer::toggle_hold_to_record);
                            },
                        )
                    })
                    .item({
                        let composer = composer.clone();
                        PopupMenuItem::new("Speak replies")
                            .checked(spoken)
                            .on_click(move |_, _, cx| {
                                let _ = composer.update(cx, Composer::toggle_spoken_replies);
                            })
                    })
            })
            .into_any_element()
    }
}

/// A reply's text while it is read aloud: the words said so far in full color, the rest muted,
/// one paragraph per line of `text`. `lit` is how many bytes of `text` have been said.
pub(crate) fn spoken_text(
    text: &str,
    lit: usize,
    fading: &[(std::ops::Range<usize>, f32)],
    t: &Theme,
) -> gpui::Div {
    use gpui::{HighlightStyle, StyledText, rems};
    let mut start = 0;
    let paragraphs = text.split('\n').filter_map(|line| {
        let from = start;
        start += line.len() + 1;
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            return None;
        }
        let boundary = |at: usize| {
            (0..=at.min(trimmed.len()))
                .rev()
                .find(|&i| trimmed.is_char_boundary(i))
                .unwrap_or_default()
        };
        let said = boundary(lit.saturating_sub(from));
        let tint = |color| HighlightStyle {
            color: Some(color),
            ..HighlightStyle::default()
        };
        // Words said a moment ago are still on their way from the dim color to the full one.
        let mut highlights: Vec<_> = fading
            .iter()
            .filter_map(|(words, along)| {
                let words = boundary(words.start.saturating_sub(from))
                    ..boundary(words.end.saturating_sub(from)).min(said);
                (!words.is_empty()).then(|| (words, tint(mix(t.text_muted, t.text, *along))))
            })
            .collect();
        if said < trimmed.len() {
            highlights.push((said..trimmed.len(), tint(t.text_muted)));
        }
        let styled = StyledText::new(trimmed.to_owned()).with_highlights(highlights);
        Some(div().child(styled))
    });
    div().flex().flex_col().gap(rems(0.5)).children(paragraphs)
}

impl Session {
    /// The draft's line while a live conversation runs and nothing is typed: the words being
    /// heard as they are spoken, else whose turn it is.
    pub(in crate::chat::composer) fn live_line(
        &self,
        agent: &str,
        compact: bool,
        size: f32,
        line: f32,
        t: &Theme,
    ) -> AnyElement {
        let heard = self.status == Phase::Listening && !self.caption.trim().is_empty();
        let words = if heard {
            heard_tail(&self.caption)
        } else {
            match self.status {
                Phase::Listening if self.is_silent() => {
                    "Connect a microphone, then try again.".to_owned()
                }
                Phase::Listening => "Listening... or type a message".to_owned(),
                Phase::Muted if self.hold => "Press and hold to record".to_owned(),
                Phase::Muted => "You\u{2019}re muted".to_owned(),
                Phase::Waiting | Phase::Synthesizing if self.doing().is_some() => {
                    format!("{}...", self.doing().unwrap_or_default())
                }
                Phase::Waiting => "Thinking...".to_owned(),
                Phase::Synthesizing | Phase::Speaking => format!("{agent} is speaking..."),
                Phase::Starting | Phase::Downloading | Phase::Preparing => {
                    format!("{}...", self.status.label())
                }
            }
        };
        div()
            .absolute()
            .inset_0()
            .when(compact, |d| d.px_2p5().pt_1p5())
            .when(!compact, |d| d.px_3().pt_2p5())
            .text_size(px(size))
            .line_height(px(line))
            .text_color(t.text_muted)
            .when(heard, gpui::Styled::italic)
            .child(div().min_w_0().truncate().child(words))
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
                            .icon(IconName::SpeakerSlash)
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

/// The color `along` the way from `from` to `to`, from 0 to 1.
fn mix(from: gpui::Hsla, to: gpui::Hsla, along: f32) -> gpui::Hsla {
    let (a, b) = (gpui::Rgba::from(from), gpui::Rgba::from(to));
    let k = along.clamp(0., 1.);
    gpui::Hsla::from(gpui::Rgba {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    })
}

/// The most of the user's words the line shows; earlier ones give way to the newest.
const HEARD_TAIL: usize = 70;

/// The end of `caption`, led by an ellipsis when its start no longer fits.
fn heard_tail(caption: &str) -> String {
    let caption = caption.trim();
    let count = caption.chars().count();
    if count <= HEARD_TAIL {
        return caption.to_owned();
    }
    let tail: String = caption.chars().skip(count - HEARD_TAIL).collect();
    format!("\u{2026}{}", tail.trim_start())
}
