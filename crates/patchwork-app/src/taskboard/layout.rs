//! The board page drawn over its backdrop: the task columns or the timeline.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    AnyElement, Bounds, Entity, Hsla, ObjectFit, Pixels, Role, Subscription, WeakEntity, Window,
    div, hsla, img, point, prelude::*, px, size,
};
use patchwork_domain::themes::{Applied, Scene, Scheme, Shown};

use super::requests::Orchestrator;
use patchwork_ui::backgrounds::{Fallback, butterfly_field, preset_fill, scene_field};

use patchwork_ui::{applied, font_ui, glass_over, ink_over, theme};

/// The chat box: as wide as it grows, about as tall as it is empty, the room kept at its sides,
/// and the room under it, as a chat keeps them.
const BOX_W: f32 = 760.;
const BOX_H: f32 = 128.;
const GUTTER: f32 = 24.;
const BOX_BOTTOM: f32 = 16.;
/// Whether the page is over a light backdrop, so its text is dark. The page's render sets it
/// before anything on the page is drawn, and the one window draws on one chat.
static LIGHT: AtomicBool = AtomicBool::new(false);

fn light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// The page's text color, at this strength.
pub(super) fn ink(alpha: f32) -> Hsla {
    ink_over(!light(), alpha)
}

/// The page's glass, this opaque: dark over a dark backdrop, pale over a light one.
pub(super) fn glass(alpha: f32) -> Hsla {
    glass_over(!light(), alpha)
}

/// A card's surface, a little stronger under the pointer: pale glass over a light backdrop, and a
/// faint wash of the ink over a dark one, so a card reads as raised in the backdrop's own hue.
pub(super) fn card(hovered: bool) -> Hsla {
    match (light(), hovered) {
        (true, false) => glass(0.85),
        (true, true) => glass(1.),
        (false, false) => ink(0.05),
        (false, true) => ink(0.08),
    }
}

/// The color of something waiting on the person: the one warm color on the page.
pub(super) fn warm() -> Hsla {
    if light() {
        hsla(0.07, 0.90, 0.40, 1.)
    } else {
        hsla(0.09, 0.95, 0.66, 1.)
    }
}

/// The color of something that failed: a red that reads on the page's glass, as `warm` does.
pub(super) fn alarm() -> Hsla {
    if light() {
        hsla(0.0, 0.72, 0.45, 1.)
    } else {
        hsla(0.0, 0.85, 0.72, 1.)
    }
}

/// The scene the settings picked for the backdrop, when it is one.
fn shown_scene(look: &Arc<Applied>) -> Option<&Scene> {
    match &look.backdrop.shown {
        Shown::Scene(scene) => Some(scene),
        _ => None,
    }
}

/// Where the chat box is on a page with these bounds, which is where the layout below puts it.
/// The backdrop draws what is behind it as glows.
fn box_bounds(page: Bounds<Pixels>) -> Bounds<Pixels> {
    let width = (page.size.width - px(GUTTER * 2.)).clamp(px(0.), px(BOX_W));
    Bounds::new(
        point(
            page.center().x - width / 2.,
            page.bottom() - px(BOX_BOTTOM + BOX_H),
        ),
        size(width, px(BOX_H)),
    )
}

/// How much of the window's color is laid over a picture, so the page reads over it.
const PICTURE_DIM: f32 = 0.45;

impl Orchestrator {
    /// What is drawn behind the page: what the theme settings came to.
    fn backdrop(&mut self, cx: &Context<Self>) -> AnyElement {
        let look = applied(cx);
        let still = look.reduce_motion;
        let t = theme(cx);
        match &look.backdrop.shown {
            Shown::None => div().size_full().bg(t.bg_app).into_any_element(),
            Shown::Butterfly => {
                let flight = Rc::clone(&self.flight);
                butterfly_field(box_bounds, still, flight, None).into_any_element()
            }
            Shown::Image { path } => {
                // The picture before this one stays under it until this one is loaded, so
                // changing it never shows the bare page.
                if self.pictures[1].as_ref() != Some(path) {
                    self.pictures[0] = self.pictures[1].replace(path.clone());
                }
                let layer = |path: &PathBuf| {
                    img(patchwork_ui::thumbnails::thumbnail(
                        path.clone(),
                        patchwork_ui::thumbnails::Fit::Window,
                    ))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                };
                div()
                    .size_full()
                    .relative()
                    .bg(t.bg_app)
                    .children(self.pictures.iter().flatten().map(layer))
                    .child(div().absolute().inset_0().bg(t.bg_app.opacity(PICTURE_DIM)))
                    .into_any_element()
            }
            Shown::Preset(id) => div()
                .size_full()
                .relative()
                .bg(t.bg_app)
                .children(preset_fill(id, t))
                .into_any_element(),
            Shown::Scene(_) => {
                let fallback = Fallback {
                    surface: t.bg_app,
                    faint: t.text_muted,
                };
                scene_field(look, shown_scene, fallback, box_bounds, still, None).into_any_element()
            }
        }
    }
}

impl Render for Orchestrator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_orchestrator(window, cx)
    }
}

impl Orchestrator {
    fn render_orchestrator(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let dark = applied(cx)
            .backdrop
            .scheme
            .map_or_else(|| theme(cx).is_dark(), |scheme| scheme == Scheme::Dark);
        LIGHT.store(!dark, Ordering::Relaxed);
        let header = self.board_header(cx);
        let board = (!self.showing_activity).then(|| self.tickets_board(cx));
        let timeline = self.showing_activity.then(|| self.timeline(cx));
        div()
            .id("orchestrator")
            .role(Role::Main)
            .aria_label("Board")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(font_ui())
            .text_color(ink(0.9))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .flex_none()
                            .px(px(GUTTER))
                            .pt(px(GUTTER))
                            .child(header),
                    )
                    .when_some(board, |page, board| {
                        page.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .px(px(GUTTER))
                                .pb(px(GUTTER))
                                .child(board),
                        )
                    })
                    .when_some(timeline, |page, timeline| {
                        page.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .px(px(GUTTER))
                                .child(timeline),
                        )
                    }),
            )
    }
}

/// The page's backdrop as a view of its own, which the workspace draws under the page: a
/// backdrop that moves redraws only itself, and the chat box and cards over it keep their frame.
pub struct OrchestratorBackdrop {
    page: WeakEntity<Orchestrator>,
    _changes: Subscription,
}

impl std::fmt::Debug for OrchestratorBackdrop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrchestratorBackdrop")
            .finish_non_exhaustive()
    }
}

impl OrchestratorBackdrop {
    /// The backdrop of `page`, drawn again whenever the page is.
    pub fn new(page: &Entity<Orchestrator>, cx: &mut Context<Self>) -> Self {
        Self {
            page: page.downgrade(),
            _changes: cx.observe(page, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for OrchestratorBackdrop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let backdrop = self.page.update(cx, |page, cx| page.backdrop(cx)).ok();
        div().size_full().children(backdrop)
    }
}
