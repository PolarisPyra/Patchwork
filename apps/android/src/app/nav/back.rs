//! Going back: the system back button, its predictive scrub, and the page sliding off to the
//! right.

// Rust guideline compliant 2026-10-09

use gpui::base::TextSelection;
use gpui::{
    App, BackGestureEvent, BackGesturePhase, Context, DispatchPhase, IntoElement, Styled as _,
    Window, canvas,
};
use loom_motion::sheet::reach;
use patchwork_mobile_shared::overlay;
use patchwork_mobile_settings::SettingsScreen;

use super::{Nav, Screen};

impl Nav {
    /// Whether the system back button has a step to go back. With no page behind the shown one,
    /// no menu out and on pairing with no camera open, it has none, so it leaves the app as
    /// Android's back does.
    pub(super) fn can_go_back(&self, window: &Window, cx: &App) -> bool {
        if overlay::is_open(cx)
            || TextSelection::touch_selection(window, cx).is_some()
            || self.slide.is_open()
        {
            return true;
        }
        match self.shown {
            Screen::Pairing => self.pairing.read(cx).scanning(),
            Screen::Settings => self.settings.read(cx).in_subpage() || self.history.any(),
            _ => self.history.any(),
        }
    }

    /// Goes back one step for the system back button: shuts a menu or the app's menu first,
    /// closes the camera on pairing, exits a Settings sub-page, else returns to the page the
    /// shown one was opened from.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if overlay::is_open(cx) {
            overlay::back(window, cx);
        } else if TextSelection::touch_selection(window, cx).is_some()
            || TextSelection::has_selection(window, cx)
        {
            TextSelection::clear(window, cx);
        } else if self.slide.is_open() {
            self.close_drawer(window, cx);
        } else if self.shown == Screen::Pairing {
            self.pairing
                .update(cx, |pairing, cx| pairing.back(window, cx));
        } else if self.shown == Screen::Settings && self.settings.read(cx).in_subpage() {
            self.settings.update(cx, SettingsScreen::go_back);
        } else {
            self.back(cx);
        }
    }

    /// Returns to the page the shown one was opened from, closing the chat when leaving it.
    pub(super) fn back(&mut self, cx: &mut Context<'_, Self>) {
        let Some(previous) = self.history.back() else {
            return;
        };
        self.leave_chat(cx);
        self.show(previous, cx);
    }

    /// Takes the system back button, going back one step when it is let go.
    ///
    /// It listens on the window rather than through `on_back_gesture`: that one acts only while
    /// its element is hovered, and GPUI counts nothing as hovered once a key was typed, so after
    /// typing in the composer back went to Android and closed the app.
    pub(super) fn back_listener(cx: &mut Context<'_, Self>) -> impl IntoElement {
        let nav = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let nav = nav.clone();
                window.on_mouse_event(move |event: &BackGestureEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    match event.phase {
                        BackGesturePhase::Started | BackGesturePhase::Progressed => {
                            let progress = event.progress.clamp(0., 1.);
                            let _ = nav.update(cx, |nav, cx| nav.scrub_back(progress, window, cx));
                            window.refresh();
                        }
                        BackGesturePhase::Cancelled => {
                            let _ = nav.update(cx, |nav, cx| nav.cancel_back(window, cx));
                            window.refresh();
                        }
                        BackGesturePhase::Committed => {
                            let _ = nav.update(cx, |nav, cx| nav.commit_back(window, cx));
                        }
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    pub(super) fn scrub_back(
        &mut self,
        progress: f32,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if progress <= 0. && !self.back_scrubbing {
            return;
        }
        if overlay::is_open(cx) {
            return;
        }
        self.back_scrubbing = true;
        if self.slide.is_open() {
            let width = f32::from(window.viewport_size().width);
            let target = (reach(width) * (1. - progress)).max(1.);
            self.slide.hold(target);
            cx.notify();
        } else if self.can_pull(cx) {
            self.pull.hold(progress);
            cx.notify();
        }
    }

    pub(super) fn cancel_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !std::mem::take(&mut self.back_scrubbing) {
            return;
        }
        if self.slide.is_open() {
            self.slide.open(f32::from(window.viewport_size().width));
            cx.notify();
        } else if self.can_pull(cx) {
            self.pull.cancel();
            cx.notify();
        }
    }

    pub(super) fn commit_back(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.back_scrubbing = false;
        self.leave(window, cx);
    }

    /// Goes back for the system back button: a page slides off to the right first, so the move
    /// reads as going back.
    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.can_pull(cx)
            && !overlay::is_open(cx)
            && TextSelection::touch_selection(window, cx).is_none()
            && !TextSelection::has_selection(window, cx)
        {
            self.pull.leave();
            cx.notify();
        } else {
            self.go_back(window, cx);
        }
    }

    /// Whether the shown page slides off to go back: any but pairing (or a Settings sub-page),
    /// with a page behind.
    pub(super) fn can_pull(&self, cx: &App) -> bool {
        self.shown != Screen::Pairing
            && !(self.shown == Screen::Settings && self.settings.read(cx).in_subpage())
            && self.history.any()
    }
}
