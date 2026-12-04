//! Drawing the shown screen, the page it goes back to, the menu, and the overlay over them.

// Rust guideline compliant 2026-10-09

use std::time::Instant;

use gpui::base::TextSelection;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    BoxShadow, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, point, px,
};
use loom_motion::transition::{Frame, PARALLAX};
use patchwork_design_theme::{font_ui, fs_md, theme};
use patchwork_mobile_settings::hud::Hud;
use patchwork_mobile_shared::overlay;

use super::touch::clear_gesture_exclusion;
use super::{Nav, Screen, full};

impl Render for Nav {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        #[cfg(target_os = "android")]
        log::debug!(
            "PWPERF views chat={} drawer={} overlay={}",
            patchwork_mobile_shared::PWPERF[0].swap(0, std::sync::atomic::Ordering::Relaxed),
            patchwork_mobile_shared::PWPERF[1].swap(0, std::sync::atomic::Ordering::Relaxed),
            patchwork_mobile_shared::PWPERF[2].swap(0, std::sync::atomic::Ordering::Relaxed)
        );
        if std::mem::take(&mut self.hide_keyboard) {
            TextSelection::clear(window, cx);
            window.dismiss_virtual_keyboard();
        }
        // The keyboard put away with the system's own button leaves the field typed in; take
        // its focus, so it hears Blur and its screen answers, as the search closing.
        #[cfg(target_os = "android")]
        let hiding = patchwork_android_platform::keyboard_hiding();
        #[cfg(not(target_os = "android"))]
        let hiding = false;
        let up = window.insets().ime.bottom > gpui::px(0.) && !hiding;
        if std::mem::replace(&mut self.keyboard_up, up) && !up {
            window.defer(cx, Window::blur);
        }
        // The status bar above and the gesture bar or keyboard below draw over the window; the
        // screens sit between them.
        let safe = window.insets().effective();
        let width = f32::from(window.viewport_size().width);
        let now = Instant::now();
        let offset = match self.pull.frame(now, width) {
            Frame::At { offset, moving } => {
                if moving {
                    window.request_animation_frame();
                }
                offset
            }
            Frame::Gone => {
                self.go_back(window, cx);
                0.
            }
        };
        self.slide
            .set_scale(patchwork_mobile_shared::animation_scale(cx));
        let (drawer_at, sliding) = self.slide.frame(now);
        if sliding {
            window.request_animation_frame();
        }
        let top = safe.top;
        let inset = |screen: Screen| if screen == Screen::Chat { px(0.) } else { top };
        let drawer = self.drawer_layer(drawer_at, width, top, cx);
        // The swipe listens on a first screen, to draw the menu out or push it back, unless a
        // dialog or popover is up and has the touch.
        let swipe =
            (self.can_open_drawer(cx) && !overlay::is_open(cx)).then(|| self.swipe_listener(cx));
        let t = theme(cx);
        let under = self.history.peek().filter(|_| offset > 0.);
        let screen = self.view(self.shown);
        // The page sliding off, over the one it goes back to, which slides in from the left and
        // brightens as the page above leaves.
        let share = (offset / width.max(1.)).clamp(0., 1.);
        let stage = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .children(under.map(|under| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w_full()
                    .pt(inset(under))
                    .left(px(-(width - offset) * PARALLAX))
                    .child(self.view(under).cached(full()))
            }))
            .when(offset > 0., |stage| {
                stage.child(
                    div()
                        .id("back-scrim")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui::black().opacity(0.45 * (1. - share))),
                )
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .left(px(offset))
                    .pt(inset(self.shown))
                    .bg(t.bg_app)
                    .when(offset > 0., |page| {
                        page.shadow(vec![BoxShadow {
                            color: gpui::black().opacity(0.35 * (1. - share)),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(24.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                    })
                    .child(screen.cached(full())),
            )
            .child(drawer)
            .children(swipe);
        let can_go_back = self.can_go_back(window, cx);
        if self.shown != Screen::Chat {
            clear_gesture_exclusion();
        }
        #[cfg(target_os = "android")]
        patchwork_android_platform::set_back_enabled(can_go_back);
        div()
            .size_full()
            .flex()
            .flex_col()
            .pb(safe.bottom)
            .pl(safe.left)
            .pr(safe.right)
            .bg(t.bg_app)
            .text_color(t.text)
            .font_family(font_ui())
            .text_size(gpui::px(fs_md()))
            .relative()
            .child(stage)
            .when(can_go_back, |root| root.child(Self::back_listener(cx)))
            .child(self.overlay.clone())
            .when(Hud::get(cx).shown, |root| root.child(self.fps.clone()))
    }
}
