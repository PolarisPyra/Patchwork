//! Reusable GPUI inline, canvas, and lightbox video player view.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ObjectFit, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div, img,
    prelude::FluentBuilder as _, px,
};
use quilt::Sizable as _;
use quilt::{Slider, SliderEvent, SliderState};

use super::lightbox::open_video_preview;
use super::video::{SEEK_STEP_SECS, VideoController, VideoStatus, video_controller};
use crate::icons::{IconName, Spinner, icon};
use crate::{button, fs_xs, icon_button, open_with_system, radius, radius_sm, tabular_figures, theme};

/// Width of an inline video tile in the chat transcript.
const INLINE_WIDTH: f32 = 360.;
/// Minimum and maximum stage heights for an inline video tile.
const INLINE_STAGE_MIN_H: f32 = 160.;
const INLINE_STAGE_MAX_H: f32 = 240.;
/// Width of the volume slider track.
const VOLUME_SLIDER_W: f32 = 68.;

/// Where a [`VideoPlayerView`] is being rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoPresentation {
    /// Compact inline embed inside a chat message, with an expand-to-lightbox button.
    Inline,
    /// Full-bleed view inside the expanded media lightbox.
    Lightbox,
    /// Full-pane view inside the file canvas.
    Canvas,
}

/// Interactive video player backed by a shared [`VideoController`].
pub struct VideoPlayerView {
    id_prefix: SharedString,
    controller: Entity<VideoController>,
    name: SharedString,
    presentation: VideoPresentation,
    progress: Entity<SliderState>,
    volume: Entity<SliderState>,
    scrubbing: Option<f32>,
    subscriptions: Vec<Subscription>,
}

impl std::fmt::Debug for VideoPlayerView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoPlayerView")
            .field("id_prefix", &self.id_prefix)
            .field("name", &self.name)
            .field("presentation", &self.presentation)
            .finish_non_exhaustive()
    }
}

impl VideoPlayerView {
    /// Creates a player view bound to `controller`.
    pub fn new(
        id_prefix: impl Into<SharedString>,
        controller: Entity<VideoController>,
        name: impl Into<SharedString>,
        presentation: VideoPresentation,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_volume = controller.read(cx).effective_volume();
        let initial_progress = normalized_progress(controller.read(cx));

        let progress = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.0)
                .default_value(initial_progress)
        });
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.01)
                .default_value(initial_volume)
        });

        let mut subscriptions = Vec::with_capacity(3);
        subscriptions.push(cx.observe(&controller, |_, _, cx| cx.notify()));

        subscriptions.push(cx.subscribe(
            &progress,
            |this, _, event: &SliderEvent, cx| match *event {
                SliderEvent::Change(val) => {
                    this.scrubbing = Some(val.end().clamp(0.0, 1.0));
                    cx.notify();
                }
                SliderEvent::Release(val) => {
                    let frac = val.end().clamp(0.0, 1.0);
                    this.scrubbing = None;
                    let duration = this.controller.read(cx).duration();
                    if duration > 0.0 {
                        let target = f64::from(frac) * duration;
                        this.controller.update(cx, |c, cx| c.seek(target, cx));
                    }
                    cx.notify();
                }
            },
        ));

        subscriptions.push(cx.subscribe(&volume, |this, _, event: &SliderEvent, cx| {
            let val = match *event {
                SliderEvent::Change(v) | SliderEvent::Release(v) => v.end().clamp(0.0, 1.0),
            };
            this.controller.update(cx, |c, cx| c.set_volume(val, cx));
        }));

        Self {
            id_prefix: id_prefix.into(),
            controller,
            name: name.into(),
            presentation,
            progress,
            volume,
            scrubbing: None,
            subscriptions,
        }
    }

    /// Rebinds this view if the keyed slot now points to a different video file.
    pub fn sync_target(
        &mut self,
        controller: Entity<VideoController>,
        name: SharedString,
        cx: &mut Context<Self>,
    ) {
        if self.controller.entity_id() == controller.entity_id() && self.name == name {
            return;
        }
        self.controller = controller;
        self.name = name;
        self.scrubbing = None;
        if let Some(first) = self.subscriptions.first_mut() {
            *first = cx.observe(&self.controller, |_, _, cx| cx.notify());
        }
        cx.notify();
    }

    fn sync_sliders(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (target_progress, target_vol) = {
            let controller = self.controller.read(cx);
            (
                normalized_progress(controller),
                controller.effective_volume(),
            )
        };
        if self.scrubbing.is_none() {
            let current = self.progress.read(cx).value().end();
            if (current - target_progress).abs() > 0.001 {
                self.progress
                    .update(cx, |state, cx| state.set_value(target_progress, window, cx));
            }
        }
        let current_vol = self.volume.read(cx).value().end();
        if (current_vol - target_vol).abs() > 0.005 {
            self.volume
                .update(cx, |state, cx| state.set_value(target_vol, window, cx));
        }
    }
}

impl Render for VideoPlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_sliders(window, cx);

        let t = *theme(cx);
        let controller_ref = self.controller.read(cx);
        let status = controller_ref.status().clone();
        let playing = controller_ref.is_playing();
        let duration = controller_ref.duration();
        let position = self
            .scrubbing
            .map_or(controller_ref.position(), |frac| f64::from(frac) * duration);
        let muted = controller_ref.is_muted();
        let volume = controller_ref.effective_volume();
        let aspect = controller_ref.aspect_ratio().clamp(0.4, 2.6);
        let frame = controller_ref.frame();
        let path = controller_ref.path().to_path_buf();
        let has_audio = controller_ref.meta().is_none_or(|m| m.has_audio);

        let id_prefix = self.id_prefix.clone();
        let name = self.name.clone();
        let presentation = self.presentation;

        if let VideoStatus::Unavailable(reason) = status {
            let open_path = path.clone();
            return div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{id_prefix}-unavailable"
                ))))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .p_4()
                .when(presentation == VideoPresentation::Inline, |d| {
                    d.w(px(INLINE_WIDTH)).max_w_full()
                })
                .when(
                    presentation != VideoPresentation::Inline,
                    gpui::Styled::size_full,
                )
                .rounded(px(radius()))
                .bg(t.bg_panel)
                .border_1()
                .border_color(t.border)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(IconName::FilmStrip, 24.).text_color(t.text_muted))
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(px(fs_xs()))
                        .text_color(t.text)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .text_center()
                        .child(reason),
                )
                .child(
                    button(SharedString::from(format!("{id_prefix}-open-external")))
                        .small()
                        .accessibility_label("Open in default app")
                        .child(icon(IconName::ArrowSquareOut, 14.))
                        .child("Open")
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            open_with_system(&open_path, cx);
                        }),
                )
                .into_any_element();
        }

        let is_ready = status == VideoStatus::Ready;
        let controller_stage = self.controller.clone();
        let inline_stage_h = (INLINE_WIDTH / aspect).clamp(INLINE_STAGE_MIN_H, INLINE_STAGE_MAX_H);

        let stage = div()
            .id(ElementId::Name(SharedString::from(format!(
                "{id_prefix}-stage"
            ))))
            .relative()
            .w_full()
            .when(presentation == VideoPresentation::Inline, |d| {
                d.h(px(inline_stage_h))
            })
            .when(presentation != VideoPresentation::Inline, |d| {
                d.flex_1().min_h_0()
            })
            .flex()
            .items_center()
            .justify_center()
            .bg(t.bg_app)
            .overflow_hidden()
            .when(is_ready, |d| {
                d.cursor_pointer().on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    controller_stage.update(cx, VideoController::toggle_play);
                })
            })
            .when_some(frame, |d, frame| {
                d.child(
                    img(frame)
                        .id(ElementId::Name(SharedString::from(format!(
                            "{id_prefix}-frame"
                        ))))
                        .role(Role::Image)
                        .aria_label(name.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            })
            .when(status == VideoStatus::Loading, |d| {
                d.child(Spinner::new().with_size(px(18.)).color(t.text_muted))
            })
            .when(is_ready && !playing, |d| {
                d.child(
                    div()
                        .absolute()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(44.))
                        .rounded(px(radius()))
                        .bg(t.bg_elevated.opacity(0.88))
                        .text_color(t.text)
                        .child(icon(IconName::Play, 20.)),
                )
            });

        let controller_rewind = self.controller.clone();
        let controller_play = self.controller.clone();
        let controller_forward = self.controller.clone();
        let controller_mute = self.controller.clone();
        let controller_expand = self.controller.clone();
        let expand_name = name.clone();

        let play_icon = if playing {
            IconName::Pause
        } else {
            IconName::Play
        };
        let play_label = if playing { "Pause" } else { "Play" };
        let mute_icon = if muted || volume <= 0.001 || !has_audio {
            IconName::SpeakerSlash
        } else {
            IconName::SpeakerHigh
        };
        let mute_label = if muted { "Unmute" } else { "Mute" };

        let time_text = if duration > 0.0 {
            format!("{} / {}", format_time(position), format_time(duration))
        } else {
            format_time(position)
        };

        let controls = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1p5()
            .bg(t.bg_panel)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Slider::new(&self.progress).accessibility_label("Seek video")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .font_features(tabular_figures())
                            .child(time_text),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                icon_button(
                                    SharedString::from(format!("{id_prefix}-rewind")),
                                    IconName::Rewind,
                                    "Rewind 5s",
                                    false,
                                    cx,
                                )
                                .tooltip("Rewind 5s")
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    controller_rewind.update(cx, |c, cx| {
                                        c.step(-SEEK_STEP_SECS, cx);
                                    });
                                }),
                            )
                            .child(
                                icon_button(
                                    SharedString::from(format!("{id_prefix}-play")),
                                    play_icon,
                                    play_label,
                                    playing,
                                    cx,
                                )
                                .tooltip(play_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    controller_play.update(cx, VideoController::toggle_play);
                                }),
                            )
                            .child(
                                icon_button(
                                    SharedString::from(format!("{id_prefix}-forward")),
                                    IconName::FastForward,
                                    "Forward 5s",
                                    false,
                                    cx,
                                )
                                .tooltip("Forward 5s")
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    controller_forward.update(cx, |c, cx| {
                                        c.step(SEEK_STEP_SECS, cx);
                                    });
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                icon_button(
                                    SharedString::from(format!("{id_prefix}-mute")),
                                    mute_icon,
                                    mute_label,
                                    false,
                                    cx,
                                )
                                .tooltip(mute_label)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    controller_mute.update(cx, VideoController::toggle_mute);
                                }),
                            )
                            .child(
                                div()
                                    .w(px(VOLUME_SLIDER_W))
                                    .px_1()
                                    .child(Slider::new(&self.volume).accessibility_label("Volume")),
                            )
                            .when(presentation == VideoPresentation::Inline, |d| {
                                d.child(
                                    icon_button(
                                        SharedString::from(format!("{id_prefix}-expand")),
                                        IconName::ArrowsOutSimple,
                                        "Expand video",
                                        false,
                                        cx,
                                    )
                                    .tooltip("Expand")
                                    .on_click(
                                        move |_, window, cx| {
                                            cx.stop_propagation();
                                            open_video_preview(
                                                controller_expand.clone(),
                                                expand_name.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                            }),
                    ),
            );

        div()
            .id(ElementId::Name(id_prefix))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(match presentation {
                VideoPresentation::Inline => radius(),
                VideoPresentation::Lightbox | VideoPresentation::Canvas => radius_sm(),
            }))
            .bg(t.bg_panel)
            .when(presentation == VideoPresentation::Inline, |d| {
                d.w(px(INLINE_WIDTH))
                    .max_w_full()
                    .border_1()
                    .border_color(t.border)
            })
            .when(
                presentation != VideoPresentation::Inline,
                gpui::Styled::size_full,
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(stage)
            .child(controls)
            .into_any_element()
    }
}

/// Renders a stateful video player keyed by `id`, sharing its underlying [`VideoController`]
/// across transcript re-renders and the expanded media lightbox.
pub fn inline_video(
    id: impl Into<SharedString>,
    path: impl Into<PathBuf>,
    name: impl Into<SharedString>,
    presentation: VideoPresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = id.into();
    let name = name.into();
    let controller = video_controller(path, cx);
    let view = window.use_keyed_state(
        ElementId::Name(SharedString::from(format!("video-view-{id}"))),
        cx,
        {
            let id = id.clone();
            let controller = controller.clone();
            let name = name.clone();
            move |_, cx| VideoPlayerView::new(id, controller, name, presentation, cx)
        },
    );
    view.update(cx, |v, cx| v.sync_target(controller, name, cx));
    view.into_any_element()
}

fn normalized_progress(controller: &VideoController) -> f32 {
    let duration = controller.duration();
    if duration <= 0.0 {
        0.0
    } else {
        (controller.position() / duration).clamp(0.0, 1.0) as f32
    }
}

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}
