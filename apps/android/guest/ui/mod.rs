//! The building blocks the screens are made of: Loom elements styled with the design tokens,
//! and handlers that run an action on the [`Shell`] when the person acts on a view.

use std::rc::Rc;

use gpui::{App, Hsla, Rgba};
use loom_core::{Element, ElementKind, Event, EventKind, Keyframes, PropValue, Propagation};
use patchwork_client::{Features, Session};
use patchwork_ui::{Theme, fs_sm, radius_lg, theme};
use crate::shared::{DEV_BUILD, Haptic, RowStatus, TOUCH, compat, haptic, install};

use crate::shell::Shell;

pub(crate) mod markdown;

/// The context actions run in.
pub(crate) type Cx<'a> = gpui::Context<'a, Shell>;

/// Something a handler asked the shell to do.
pub(crate) type Act = Box<dyn FnOnce(&mut Shell, &mut Cx<'_>)>;

/// An action a view can run any number of times.
pub(crate) type Action = Rc<dyn Fn(&mut Shell, &mut Cx<'_>)>;

const ACTS: &str = "acts";

/// Queues `act` for the shell to run once the event is handled.
pub(crate) fn queue(cx: &mut loom_core::Context, act: Act) {
    cx.update(ACTS, Vec::<Act>::new, |acts| acts.push(act));
}

/// Takes the actions handlers queued.
pub(crate) fn take(cx: &mut loom_core::Context) -> Vec<Act> {
    let mut taken = Vec::new();
    cx.update(ACTS, Vec::<Act>::new, |acts| taken = std::mem::take(acts));
    taken
}

/// `color` as Loom's RGBA value.
#[must_use]
pub(crate) fn color(color: Hsla) -> PropValue {
    let rgba = Rgba::from(color);
    let byte = |channel: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to a byte first"
        )]
        let byte = (channel.clamp(0.0, 1.0) * 255.0).round() as u32;
        byte
    };
    PropValue::Color(
        (byte(rgba.r) << 24) | (byte(rgba.g) << 16) | (byte(rgba.b) << 8) | byte(rgba.a),
    )
}

/// `color` as Android's ARGB number.
#[must_use]
pub(crate) fn argb(color: Hsla) -> u32 {
    match self::color(color) {
        PropValue::Color(rgba) => rgba.rotate_right(8),
        _ => 0,
    }
}

/// A box that lays its children out top to bottom.
#[must_use]
pub(crate) fn col() -> Element {
    Element::new(ElementKind::View)
}

/// A box that lays its children out left to right.
#[must_use]
pub(crate) fn row() -> Element {
    Element::new(ElementKind::View)
        .with_prop("axis", "horizontal")
        .with_prop("align", "center")
}

/// A box that lays its children over each other.
#[must_use]
pub(crate) fn depth() -> Element {
    Element::new(ElementKind::View).with_prop("axis", "depth")
}

/// A box that takes the space left over, pushing what follows to the end.
#[must_use]
pub(crate) fn spacer() -> Element {
    col().grow(1.0)
}

/// A run of text.
#[must_use]
pub(crate) fn text(content: impl Into<String>) -> Element {
    Element::new(ElementKind::Text).with_prop("text", content.into())
}

/// An icon from `assets/icons`, such as `plus`, drawn `size` square in `tint`.
#[must_use]
pub(crate) fn icon(name: &str, size: f32, tint: Hsla) -> Element {
    Element::new(ElementKind::Image)
        .with_prop("src", format!("icon:{name}"))
        .with_prop("tint", color(tint))
        .w(size)
        .h(size)
}

/// Where a portal slot sits: its number, its rectangle in dp, its corner radius in dp and
/// whether it shows.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Slot {
    pub(crate) number: i64,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) radius: f32,
    pub(crate) visible: bool,
}

impl Slot {
    /// A slot filling the whole window.
    #[must_use]
    pub(crate) fn full(number: i64) -> Self {
        Self {
            number,
            x: 0.0,
            y: 0.0,
            width: -1.0,
            height: -1.0,
            radius: 0.0,
            visible: true,
        }
    }
}

/// `child` in the host's portal layer, outside its parent's clipping and stacking, at `place`.
#[must_use]
pub(crate) fn portal(place: Slot, child: Element) -> Element {
    Element::new(ElementKind::Portal)
        .with_prop(loom_core::names::PORTAL_SLOT, place.number)
        .with_prop(loom_core::names::PORTAL_X, place.x)
        .with_prop(loom_core::names::PORTAL_Y, place.y)
        .with_prop(loom_core::names::PORTAL_W, place.width)
        .with_prop(loom_core::names::PORTAL_H, place.height)
        .with_prop(loom_core::names::PORTAL_RADIUS, place.radius)
        .with_prop(loom_core::names::PORTAL_VISIBLE, place.visible)
        .with_child(child)
}

/// What the round download control shows: the resting button, or a circular spinner while a
/// download runs (`None` when its length is unknown, or `0..=1` when it is).
#[derive(Clone, Copy)]
pub(crate) enum DownloadFace {
    Ready,
    Spin(Option<f32>),
}

/// The round download control. The host eases the button into a circular spinner in the same box.
#[must_use]
pub(crate) fn download_spinner(face: DownloadFace, label: &str, t: &Theme) -> Element {
    let progress: f32 = match face {
        DownloadFace::Ready => 2.0,
        DownloadFace::Spin(None) => -1.0,
        DownloadFace::Spin(Some(done)) => done.clamp(0.0, 1.0),
    };
    Element::new(ElementKind::Canvas)
        .with_prop("src", "download_spinner")
        .with_prop("progress", progress)
        .with_prop("tint", color(t.accent))
        .with_prop("track", color(t.bg_accent_soft))
        .with_prop("glyph", color(t.text_on_accent))
        .label(label)
}

/// A box that scrolls its children top to bottom.
#[must_use]
pub(crate) fn scroll() -> Element {
    Element::new(ElementKind::Scroll).grow(1.0)
}

/// A text field holding `value`. Java shows the person's typing as it goes and takes `value`
/// again only when `seq` changes, so a screen clears or fills the field by bumping `seq`.
#[must_use]
pub(crate) fn input(value: &str, seq: u64) -> Element {
    Element::new(ElementKind::Input)
        .with_prop("value", value)
        .with_prop("value_seq", i64::try_from(seq).unwrap_or(i64::MAX))
}

/// A round button showing icon `name`, `TOUCH` square, which runs `act` when tapped.
#[must_use]
pub(crate) fn icon_button(
    name: &str,
    label: &str,
    tint: Hsla,
    cx: &App,
    act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
) -> Element {
    let t = theme(cx);
    row()
        .w(crate::shared::TOUCH)
        .h(crate::shared::TOUCH)
        .justify("center")
        .radius(crate::shared::TOUCH / 2.0)
        .press(t.bg_hover)
        .label(label)
        .with_child(icon(name, 22.0, tint))
        .tap(act)
}

pub(crate) fn compat_banner(cx: &App) -> Option<Element> {
    if DEV_BUILD || Session::get(cx).server.is_none() {
        return None;
    }
    let gap = compat::check("keep using Patchwork", Features::EMPTY, cx)?;
    let t = theme(cx);
    let mut body = col()
        .grow(1.0)
        .gap(2.0)
        .with_child(text(gap.title).size(fs_sm()).bold().fg(t.text))
        .with_child(text(gap.note).size(fs_sm()).fg(t.text_muted));
    if let Some(release) = gap.update {
        let label = format!("Update to {}", release.version);
        body = body.with_child(
            row().pad_top(6.0).with_child(
                row()
                    .h(TOUCH)
                    .pad_h(14.0)
                    .justify("center")
                    .align("center")
                    .radius(radius_lg())
                    .bg(t.accent)
                    .press(t.accent_hover)
                    .label(&label)
                    .with_child(text(label).size(fs_sm()).bold().fg(t.text_on_accent))
                    .tap(move |_, cx| {
                        haptic(Haptic::Confirm, cx);
                        install::start(&release, cx);
                    }),
            ),
        );
    }
    Some(
        row()
            .with_key("compat-banner")
            .fill_w()
            .pad(12.0)
            .gap(10.0)
            .align("start")
            .bg(t.bg_panel)
            .radius(radius_lg())
            .with_child(icon("shield-warning", 18.0, t.warning))
            .with_child(body),
    )
}

/// A banner saying the connection to the Patchwork failed with `message`.
#[must_use]
pub(crate) fn connection_banner(message: String, cx: &App) -> Element {
    let t = theme(cx);
    row()
        .with_key("connection-banner")
        .fill_w()
        .pad(12.0)
        .gap(10.0)
        .align("start")
        .bg(t.bg_panel)
        .radius(radius_lg())
        .with_child(icon("shield-warning", 18.0, t.danger))
        .with_child(text(message).size(fs_sm()).fg(t.text).grow(1.0))
}

/// The connection banner padded for a list, when the connection to the Patchwork failed.
#[must_use]
pub(crate) fn connection_notice(session: &Session, cx: &App) -> Option<Element> {
    let notice = session
        .connection
        .error
        .as_ref()
        .filter(|notice| !notice.trim().is_empty())?;
    Some(
        col()
            .pad_h(16.0)
            .pad_top(8.0)
            .with_child(connection_banner(notice.clone(), cx)),
    )
}

/// Plays the tap of picking an item: a firm one when it starts picking, a light one after.
pub(crate) fn picked_haptic(picking: bool, cx: &App) {
    haptic(
        if picking {
            Haptic::Selection
        } else {
            Haptic::LongPress
        },
        cx,
    );
}

/// The bar while picking, `height` tall: stop, select all or clear when `all` are picked, then
/// `actions`. `select` picks every item listed, or none when given false.
#[must_use]
pub(crate) fn selection_bar(
    height: f32,
    all: bool,
    stop: impl Fn(&mut Shell) + 'static,
    select: impl Fn(&mut Shell, bool, &App) + 'static,
    actions: Vec<Element>,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let (glyph, label, tint) = if all {
        ("check-circle-fill", "Clear selection", t.accent)
    } else {
        ("circle", "Select all", t.text)
    };
    row()
        .with_key("selection-bar")
        .prop("enter", 12.0_f32)
        .h(height)
        .pad_h(4.0)
        .gap(4.0)
        .with_child(icon_button(
            "x",
            "Stop selecting",
            t.text,
            cx,
            move |shell, cx| {
                haptic(Haptic::VirtualKey, cx);
                stop(shell);
            },
        ))
        .with_child(spacer())
        .with_child(icon_button(glyph, label, tint, cx, move |shell, cx| {
            haptic(Haptic::SegmentTick, cx);
            select(shell, !all, cx);
            shell.refresh();
        }))
        .with_children(actions)
}

fn menu_status(cx: &App) -> RowStatus {
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let pending = crate::screens::chats::rows::approval_counts(&session.approvals.list);
    RowStatus::highest(
        session
            .chats
            .list
            .iter()
            .filter(|chat| chat.archived_at.is_none() && open != Some(chat.id.as_str()))
            .filter_map(|chat| {
                let waiting = pending.get(&chat.id).copied().unwrap_or(0);
                match RowStatus::of(chat, waiting, false) {
                    RowStatus::Working | RowStatus::Idle => None,
                    status => Some(status),
                }
            }),
    )
}

#[must_use]
pub(crate) fn menu_tint(cx: &App) -> Hsla {
    let t = theme(cx);
    match menu_status(cx) {
        RowStatus::Waiting => t.warning,
        RowStatus::Failed => t.danger,
        RowStatus::Unread => t.success,
        RowStatus::Working | RowStatus::Idle => t.text,
    }
}

#[must_use]
pub(crate) fn menu_label(cx: &App) -> &'static str {
    match menu_status(cx) {
        RowStatus::Waiting => "Menu, a chat needs approval",
        RowStatus::Failed => "Menu, a chat failed",
        RowStatus::Unread => "Menu, unread chats",
        RowStatus::Working | RowStatus::Idle => "Menu",
    }
}

/// The bar at the top of a screen: the menu button on a first screen and back on any other,
/// the title, then `trailing`.
#[must_use]
pub(crate) fn top_bar(shell: &Shell, title: &str, trailing: Vec<Element>, cx: &App) -> Element {
    let t = theme(cx);
    let lead = if shell.nav.rooted() {
        icon_button(
            "list-bullets",
            menu_label(cx),
            menu_tint(cx),
            cx,
            |shell, cx| {
                shell.open_drawer(cx);
            },
        )
    } else {
        icon_button("arrow-left", "Back", t.text, cx, |shell, cx| {
            shell.leave(cx);
        })
    };
    row()
        .h(56.0)
        .pad_h(4.0)
        .gap(4.0)
        .with_child(lead)
        .with_child(
            text(title)
                .size(patchwork_ui::fs_lg())
                .bold()
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        )
        .with_children(trailing)
}

/// Styling and handlers on any element.
pub(crate) trait Ui: Sized {
    /// Sets property `name`.
    #[must_use]
    fn prop(self, name: &str, value: impl Into<PropValue>) -> Self;

    /// Runs `handler` for events of `kind`.
    #[must_use]
    fn handle(
        self,
        kind: EventKind,
        handler: impl Fn(&Event, &mut loom_core::Context) -> Propagation + 'static,
    ) -> Self;

    /// Fills the box with `c`.
    #[must_use]
    fn bg(self, c: Hsla) -> Self {
        self.prop("background", color(c))
    }

    /// Colors the text `c`.
    #[must_use]
    fn fg(self, c: Hsla) -> Self {
        self.prop("foreground", color(c))
    }

    /// Fills the box with `c` while a finger is down on it.
    #[must_use]
    fn press(self, c: Hsla) -> Self {
        self.prop("press", color(c))
    }

    /// Draws a `width` line of `c` round the box.
    #[must_use]
    fn border(self, width: f32, c: Hsla) -> Self {
        self.prop("border_width", width)
            .prop("border_color", color(c))
    }

    /// Pads every side by `dp`.
    #[must_use]
    fn pad(self, dp: f32) -> Self {
        self.prop("padding", dp)
    }

    /// Pads the left and right by `dp`.
    #[must_use]
    fn pad_h(self, dp: f32) -> Self {
        self.prop("padding_h", dp)
    }

    /// Pads the top and bottom by `dp`.
    #[must_use]
    fn pad_v(self, dp: f32) -> Self {
        self.prop("padding_v", dp)
    }

    /// Pads the top by `dp`.
    #[must_use]
    fn pad_top(self, dp: f32) -> Self {
        self.prop("padding_top", dp)
    }

    /// Pads the bottom by `dp`.
    #[must_use]
    fn pad_bottom(self, dp: f32) -> Self {
        self.prop("padding_bottom", dp)
    }

    /// Pads the left by `dp`.
    #[must_use]
    fn pad_left(self, dp: f32) -> Self {
        self.prop("padding_left", dp)
    }

    /// Pads the right by `dp`.
    #[must_use]
    fn pad_right(self, dp: f32) -> Self {
        self.prop("padding_right", dp)
    }

    /// Leaves `dp` between children.
    #[must_use]
    fn gap(self, dp: f32) -> Self {
        self.prop("gap", dp)
    }

    /// Takes this share of the space left over.
    #[must_use]
    fn grow(self, share: f32) -> Self {
        self.prop("grow", share)
    }

    #[must_use]
    fn shrink(self, share: f32) -> Self {
        self.prop("shrink", share)
    }

    /// Makes the box `dp` wide.
    #[must_use]
    fn w(self, dp: f32) -> Self {
        self.prop("width", dp)
    }

    /// Makes the box `dp` tall.
    #[must_use]
    fn h(self, dp: f32) -> Self {
        self.prop("height", dp)
    }

    /// Makes the box as wide as its parent.
    #[must_use]
    fn fill_w(self) -> Self {
        self.prop("width", -1.0_f32)
    }

    /// Makes the box as tall as its parent.
    #[must_use]
    fn fill_h(self) -> Self {
        self.prop("height", -1.0_f32)
    }

    /// Keeps the box at least `dp` tall.
    #[must_use]
    fn min_h(self, dp: f32) -> Self {
        self.prop("min_height", dp)
    }

    /// Keeps the box at most `dp` wide.
    #[must_use]
    fn max_w(self, dp: f32) -> Self {
        self.prop("max_width", dp)
    }

    /// Keeps the box at most `dp` tall.
    #[must_use]
    fn max_h(self, dp: f32) -> Self {
        self.prop("max_height", dp)
    }

    /// Rounds the corners by `dp`.
    #[must_use]
    fn radius(self, dp: f32) -> Self {
        self.prop("radius", dp)
    }

    /// Rounds only the top corners, as a panel resting on the bottom edge.
    #[must_use]
    fn flat_bottom(self) -> Self {
        self.prop("flat_bottom", true)
    }

    /// Cuts children off at the rounded corners.
    #[must_use]
    fn clip(self) -> Self {
        self.prop("clip", true)
    }

    /// Places children across the axis: `start`, `center`, `end` or `stretch`.
    #[must_use]
    fn align(self, how: &str) -> Self {
        self.prop("align", how)
    }

    /// Places children along the axis: `start`, `center`, `end` or `space-between`.
    #[must_use]
    fn justify(self, how: &str) -> Self {
        self.prop("justify", how)
    }

    /// Takes the box out of its parent's flow, placed by `top`, `left`, `right` and `bottom`.
    #[must_use]
    fn absolute(self) -> Self {
        self.prop("absolute", true)
    }

    /// Sets the text size, in dp.
    #[must_use]
    fn size(self, dp: f32) -> Self {
        self.prop("font_size", dp)
    }

    /// Makes the text bold.
    #[must_use]
    fn bold(self) -> Self {
        self.prop("font_weight", 700_i32)
    }

    /// Cuts the text off after `n` lines.
    #[must_use]
    fn lines(self, n: i64) -> Self {
        self.prop("max_lines", n)
    }

    /// What a screen reader says for the box.
    #[must_use]
    fn label(self, words: &str) -> Self {
        self.prop("label", words)
    }

    /// Draws the box at `alpha`, from 0 to 1.
    #[must_use]
    fn opacity(self, alpha: f32) -> Self {
        self.prop("opacity", alpha)
    }

    /// Runs `act` when the box is tapped.
    #[must_use]
    fn tap(self, act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static) -> Self {
        let act: Action = Rc::new(act);
        self.handle(EventKind::Activate, move |_, cx| {
            let act = Rc::clone(&act);
            queue(cx, Box::new(move |shell, cx| act(shell, cx)));
            Propagation::Stop
        })
    }

    /// Runs `act` when Java reports key `name`, such as `enter` or `long_press`.
    #[must_use]
    fn on_key(self, name: &'static str, act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static) -> Self {
        let act: Action = Rc::new(act);
        self.handle(EventKind::Key, move |event, cx| match event {
            Event::Key { key, .. } if key == name => {
                let act = Rc::clone(&act);
                queue(cx, Box::new(move |shell, cx| act(shell, cx)));
                Propagation::Stop
            }
            _ => Propagation::Continue,
        })
    }

    /// Runs `act` when the box is held down.
    #[must_use]
    fn long_press(self, act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static) -> Self {
        self.on_key("long_press", act)
    }

    /// Runs `press` when a finger goes down on the box and `release` when it lifts or slides off.
    #[must_use]
    fn hold(
        self,
        press: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
        release: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
    ) -> Self {
        let press: Action = Rc::new(press);
        let release: Action = Rc::new(release);
        self.handle(EventKind::PointerDown, move |_, cx| {
            let act = Rc::clone(&press);
            queue(cx, Box::new(move |shell, cx| act(shell, cx)));
            Propagation::Stop
        })
        .handle(EventKind::PointerUp, move |_, cx| {
            let act = Rc::clone(&release);
            queue(cx, Box::new(move |shell, cx| act(shell, cx)));
            Propagation::Stop
        })
    }

    /// Runs `act` when the keyboard's action key is pressed in a field.
    #[must_use]
    fn on_submit(self, act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static) -> Self {
        self.on_key("enter", act)
    }

    /// Runs `act` with the field's text each time it changes, or with a link's address when one
    /// in the text is tapped.
    #[must_use]
    fn on_text(self, act: impl Fn(&mut Shell, String, &mut Cx<'_>) + 'static) -> Self {
        let act = Rc::new(act);
        self.handle(EventKind::Text, move |event, cx| {
            if let Event::Text(value) = event {
                let act = Rc::clone(&act);
                let value = value.clone();
                queue(cx, Box::new(move |shell, cx| act(shell, value, cx)));
            }
            Propagation::Stop
        })
    }

    /// Runs `act` with true when the field takes the keyboard and false when it lets go.
    #[must_use]
    fn on_focus(self, act: impl Fn(&mut Shell, bool, &mut Cx<'_>) + 'static) -> Self {
        let act = Rc::new(act);
        let blur = Rc::clone(&act);
        self.handle(EventKind::Focus, move |_, cx| {
            let act = Rc::clone(&act);
            queue(cx, Box::new(move |shell, cx| act(shell, true, cx)));
            Propagation::Stop
        })
        .handle(EventKind::Blur, move |_, cx| {
            let act = Rc::clone(&blur);
            queue(cx, Box::new(move |shell, cx| act(shell, false, cx)));
            Propagation::Stop
        })
    }

    /// Runs `act` as a scroll box moves, with how far its top and its bottom are from the
    /// content's, in dp.
    #[must_use]
    fn on_scroll(self, act: impl Fn(&mut Shell, f32, f32, &mut Cx<'_>) + 'static) -> Self {
        let act = Rc::new(act);
        self.handle(EventKind::Scroll, move |event, cx| {
            if let Event::Scroll { dx, dy } = *event {
                let act = Rc::clone(&act);
                queue(cx, Box::new(move |shell, cx| act(shell, dx, dy, cx)));
            }
            Propagation::Stop
        })
    }

    /// Runs `act` for each pan sample the view's drag detector reports, with its state and its
    /// eleven-float sample.
    #[must_use]
    fn on_pan(self, act: impl Fn(&mut Shell, u8, [f32; 11], &mut Cx<'_>) + 'static) -> Self {
        let act = Rc::new(act);
        self.handle(EventKind::Pan, move |event, cx| {
            if let Event::Pan { state, sample } = *event {
                let act = Rc::clone(&act);
                queue(cx, Box::new(move |shell, cx| act(shell, state, sample, cx)));
            }
            Propagation::Stop
        })
    }

    /// Runs `act` for each pinch sample the view's pinch detector reports, with its state and its
    /// eight-float sample.
    #[must_use]
    fn on_pinch(self, act: impl Fn(&mut Shell, u8, [f32; 8], &mut Cx<'_>) + 'static) -> Self {
        let act = Rc::new(act);
        self.handle(EventKind::Pinch, move |event, cx| {
            if let Event::Pinch { state, sample } = *event {
                let act = Rc::clone(&act);
                queue(cx, Box::new(move |shell, cx| act(shell, state, sample, cx)));
            }
            Propagation::Stop
        })
    }

    /// Schedules `animations` on the box through the host's keyframe stream, which runs them on
    /// its own clock; the box keeps whatever the last keyframe leaves.
    #[must_use]
    fn keyframes(self, animations: &[Keyframes]) -> Self {
        self.prop(
            loom_core::names::KEYFRAMES,
            Keyframes::encode_all(animations),
        )
    }

    /// Declares to the motion host that `properties` of this view may be driven by worklets
    /// under `name`, and asks the host to report the view's layout and size under it.
    #[must_use]
    fn motion_declare(self, name: &str, properties: &str) -> Self {
        self.prop(loom_core::names::MOTION_DECLARE, properties)
            .prop(loom_core::names::MOTION_NAME, name)
    }
}

impl Ui for Element {
    fn prop(self, name: &str, value: impl Into<PropValue>) -> Self {
        self.with_prop(name, value)
    }

    fn handle(
        self,
        kind: EventKind,
        handler: impl Fn(&Event, &mut loom_core::Context) -> Propagation + 'static,
    ) -> Self {
        self.on(kind, handler)
    }
}
