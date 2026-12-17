//! The private Wayland display a browser draws to.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cursor_icon::CursorIcon;
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::backend::input::{Axis, AxisSource, ButtonState};
use smithay::input::keyboard::{KeyboardTarget as _, ModifiersState, XkbConfig};
use smithay::input::pointer::{AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent, PointerHandle};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_callback::WlCallback;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource as _};
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER, Serial, Size};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
    SubsurfaceCachedState, SurfaceAttributes, TraversalAction, get_parent, get_role,
    is_sync_subsurface, with_states, with_surface_tree_upward,
};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier, get_dmabuf,
};
use smithay::wayland::fractional_scale::{
    FractionalScaleHandler, FractionalScaleManagerState, with_fractional_scale,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::presentation::{
    PresentationFeedbackCachedState, PresentationFeedbackCallback, PresentationState, Refresh,
};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
    request_data_device_client_selection, set_data_device_focus, set_data_device_selection,
};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
    XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState, with_buffer_contents};
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::wayland::viewporter::{ViewportCachedState, ViewporterState};
use smithay::{
    delegate_compositor, delegate_cursor_shape, delegate_data_device, delegate_dmabuf,
    delegate_fractional_scale, delegate_output, delegate_presentation, delegate_seat, delegate_shm,
    delegate_viewporter, delegate_xdg_activation, delegate_xdg_decoration, delegate_xdg_shell,
};

use super::host::{Content, Event, Host};
use super::shm::{PIXEL, Pixels};
use super::x11::period;
use super::{Command, Notify, Outside};
use crate::{Button, Modifiers, Pointer, View};

/// How long a page nobody looks at waits for its next frame: enough to stay alive and to be
/// photographed, at a fraction of the work.
const UNSEEN: Duration = Duration::from_millis(33);
/// How long a shown page waits for the window system before it may go on regardless, as it must
/// for an agent to use it while Patchwork is minimized.
const OVERDUE: Duration = Duration::from_millis(200);
/// The kernel's clock the window systems give frame times on, `CLOCK_MONOTONIC`.
const CLOCK: u32 = 1;
/// Kinds of text a page can paste, best first.
const TEXT: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
];
/// Scroll units a wheel reports for one step.
const WHEEL_STEP: f64 = 120.;
/// Pixels Chromium scrolls for one step of a wheel, at 15 units an axis step and 8 pixels each.
const WHEEL_PIXELS: f64 = 120.;
/// Axis units of one step of a wheel.
const WHEEL_AXIS: f64 = 15.;
/// Pixels Chromium scrolls for one unit of a touchpad's axis: a wheel's 120 over 10.
const TOUCHPAD_PIXELS: f64 = 12.;

/// Everything the private display knows.
pub(super) struct Nested {
    handle: DisplayHandle,
    started: Instant,
    compositor: CompositorState,
    shell: XdgShellState,
    shm: ShmState,
    dmabuf: DmabufState,
    seats: SeatState<Self>,
    seat: Seat<Self>,
    pointer: PointerHandle<Self>,
    data: DataDeviceState,
    output: Output,
    frame: Duration,
    host: Host,
    outside: Arc<Outside>,
    activation: XdgActivationState,
    /// The browser's windows, of which only the last one shows.
    windows: Vec<ToplevelSurface>,
    popups: Vec<Popup>,
    surfaces: HashMap<ObjectId, Shown>,
    images: HashMap<u64, Image>,
    owed: HashMap<u32, Owed>,
    /// The room every window has.
    view: View,
    /// Where the top window is shown, while somebody looks.
    stage: Option<Stage>,
    /// Where the mouse is while it is over the stage.
    mouse: Option<Point<f64, Logical>>,
    copied: Option<String>,
    next: u64,
    tag: u32,
}

/// The surface of Patchwork's window that the browser is shown on.
struct Stage {
    /// Its layer, if the window system knows the surface.
    root: Option<u64>,
    notify: Notify,
}

/// A menu or a list the browser put over one of its windows.
struct Popup {
    surface: PopupSurface,
    /// Its place, from the top left of what it belongs to.
    at: Rectangle<i32, Logical>,
}

/// What a surface of the browser's shows.
#[derive(Default)]
struct Shown {
    content: Option<Drawn>,
    /// The content's size in pixels, and the pixels to each logical one.
    size: (i32, i32),
    scale: i32,
    /// Whether the window system has not been given the content yet.
    fresh: bool,
    layer: Option<u64>,
    callbacks: Vec<WlCallback>,
    feedback: Vec<PresentationFeedbackCallback>,
}

/// A picture the browser drew.
enum Drawn {
    Image(u64),
    Memory(WlBuffer),
}

/// A picture on the GPU. It goes back to the browser once neither side shows it.
struct Image {
    dmabuf: WeakDmabuf,
    buffer: Option<WlBuffer>,
    importing: Option<ImportNotifier>,
    current: bool,
    read: bool,
}

/// What the browser waits to hear about a frame.
struct Owed {
    callbacks: Vec<WlCallback>,
    feedback: Vec<PresentationFeedbackCallback>,
    due: Instant,
}

/// Where a surface is in its window.
struct Placed {
    surface: WlSurface,
    at: Rectangle<i32, Logical>,
}

/// What is kept for the browser's connection.
#[derive(Debug, Default)]
pub(super) struct Connected(CompositorClientState);

impl ClientData for Connected {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, reason: DisconnectReason) {
        log::debug!("the browser left its display: {reason:?}");
    }
}

impl Nested {
    /// Opens the display's globals, which `host` decides the formats and pace of.
    pub(super) fn new(
        handle: DisplayHandle,
        host: Host,
        outside: Arc<Outside>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(&handle, "patchwork");
        let pointer = seat.add_pointer();
        // No key is ever pressed on it: the browser only lets a window with the keyboard copy.
        seat.add_keyboard(XkbConfig::default(), 600, 25)?;

        let mut dmabuf = DmabufState::new();
        let formats = host.formats().clone();
        if !formats.formats.is_empty() {
            let feedback = DmabufFeedbackBuilder::new(formats.device, formats.formats).build()?;
            dmabuf.create_global_with_default_feedback::<Self>(&handle, &feedback);
        }

        let screen = host.screen();
        let output = Output::new(
            "patchwork".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Patchwork".into(),
                model: "Browser".into(),
            },
        );
        let mode = Mode {
            size: (screen.width, screen.height).into(),
            refresh: screen.refresh,
        };
        output.change_current_state(Some(mode), None, None, Some((0, 0).into()));
        output.set_preferred(mode);
        output.create_global::<Self>(&handle);

        // These live as long as the display does; only their globals are needed.
        OutputManagerState::new_with_xdg_output::<Self>(&handle);
        ViewporterState::new::<Self>(&handle);
        XdgDecorationState::new::<Self>(&handle);
        FractionalScaleManagerState::new::<Self>(&handle);
        CursorShapeManagerState::new::<Self>(&handle);
        PresentationState::new::<Self>(&handle, CLOCK);

        Ok(Self {
            compositor: CompositorState::new::<Self>(&handle),
            shell: XdgShellState::new::<Self>(&handle),
            activation: XdgActivationState::new::<Self>(&handle),
            shm: ShmState::new::<Self>(&handle, Vec::new()),
            data: DataDeviceState::new::<Self>(&handle),
            dmabuf,
            seats,
            seat,
            pointer,
            output,
            frame: period(screen.refresh),
            host,
            outside,
            handle,
            started: Instant::now(),
            windows: Vec::new(),
            popups: Vec::new(),
            surfaces: HashMap::new(),
            images: HashMap::new(),
            owed: HashMap::new(),
            view: View {
                scale: 1.,
                ..View::default()
            },
            stage: None,
            mouse: None,
            copied: None,
            next: 0,
            tag: 0,
        })
    }

    pub(super) fn host(&mut self) -> &mut Host {
        &mut self.host
    }

    /// Does what Patchwork asked.
    pub(super) fn run(&mut self, command: Command) {
        match command {
            Command::Attach(target, notify) => self.attach(target.0, notify),
            Command::Detach(done) => {
                self.detach();
                let _ = done.send(());
            }
            Command::Resize(view) => self.resize(view),
            Command::Pointer(pointer) => self.point(pointer),
            Command::Hold(held) => self.hold(held),
            Command::Offer(text) => {
                let kinds = TEXT.map(String::from).to_vec();
                set_data_device_selection(&self.handle, &self.seat, kinds, text.into());
            }
            // The thread ends on this one before it gets here.
            Command::Stop => {}
        }
    }

    /// The window that shows: the newest one, or the last the browser brought to the front.
    fn top(&self) -> Option<WlSurface> {
        self.windows.last().map(|top| top.wl_surface().clone())
    }

    /// The window `surface` is part of, through any menus.
    fn window_of(&self, surface: &WlSurface) -> Option<WlSurface> {
        let mut root = surface.clone();
        loop {
            if let Some(parent) = get_parent(&root) {
                root = parent;
            } else if self
                .windows
                .iter()
                .any(|window| *window.wl_surface() == root)
            {
                return Some(root);
            } else {
                root = self
                    .popups
                    .iter()
                    .find(|popup| *popup.surface.wl_surface() == root)?
                    .surface
                    .get_parent_surface()?;
            }
        }
    }

    fn attach(&mut self, target: raw_window_handle::RawWindowHandle, notify: Notify) {
        self.detach();
        let root = self.host.adopt(target);
        if root.is_none() {
            log::warn!("the window has no surface a page can be shown on");
        }
        self.stage = Some(Stage { root, notify });
        self.enter_stage();
    }

    fn detach(&mut self) {
        self.leave_stage();
        self.mouse = None;
        if let Some(root) = self.stage.take().and_then(|stage| stage.root) {
            self.host.remove(root);
        }
    }

    /// Takes the top window off the stage, whose last picture stays until something replaces it.
    fn leave_stage(&mut self) {
        for popup in self.popups.iter().rev() {
            popup.surface.send_popup_done();
        }
        let root = self.stage.as_ref().and_then(|stage| stage.root);
        let Some(top) = self.top() else { return };
        for placed in self.layout(&top) {
            let layer = self
                .surfaces
                .get_mut(&placed.surface.id())
                .and_then(|shown| shown.layer.take());
            if let Some(layer) = layer
                && Some(layer) != root
            {
                self.host.remove(layer);
            }
        }
    }

    /// Puts the top window on the stage, whole.
    fn enter_stage(&mut self) {
        let Some(top) = self.top() else { return };
        self.focus(&top);
        for placed in self.layout(&top) {
            if let Some(shown) = self.surfaces.get_mut(&placed.surface.id()) {
                shown.fresh = true;
            }
        }
        self.present(&top);
    }

    fn resize(&mut self, view: View) {
        if self.view == view {
            return;
        }
        let scaled = self.view.scale.to_bits() != view.scale.to_bits();
        self.view = view;
        if scaled {
            self.output
                .change_current_state(None, None, Some(Scale::Fractional(view.scale)), None);
        }
        for window in &self.windows {
            if scaled {
                for placed in self.layout(window.wl_surface()) {
                    with_states(&placed.surface, |states| {
                        with_fractional_scale(states, |scale| {
                            scale.set_preferred_scale(view.scale);
                        });
                    });
                }
            }
            configure(window, view);
        }
    }

    /// Gives the window the keyboard nobody types on, and with it the right to copy.
    fn focus(&mut self, window: &WlSurface) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, Some(window.clone()), SERIAL_COUNTER.next_serial());
        }
    }

    /// Holds down the keys that change what a click does.
    fn hold(&mut self, held: Modifiers) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let state = ModifiersState {
            ctrl: held.control,
            shift: held.shift,
            alt: held.alt,
            logo: held.logo,
            ..ModifiersState::default()
        };
        if keyboard.set_modifier_state(state) != 0 {
            let (state, serial) = (keyboard.modifier_state(), SERIAL_COUNTER.next_serial());
            if let Some(window) = keyboard.current_focus() {
                window.modifiers(&self.seat.clone(), self, state, serial);
            }
        }
    }

    fn point(&mut self, pointer: Pointer) {
        let time = self.time();
        let handle = self.pointer.clone();
        match pointer {
            Pointer::Move { x, y } => self.move_to(Some(Point::from((x, y)))),
            Pointer::Leave => self.move_to(None),
            Pointer::Press(button) => {
                // What is under a still mouse may have changed, as when a menu closed.
                self.move_to(self.mouse);
                if let Some(top) = self.top() {
                    self.focus(&top);
                }
                let serial = SERIAL_COUNTER.next_serial();
                handle.button(
                    self,
                    &button_event(button, ButtonState::Pressed, serial, time),
                );
            }
            Pointer::Release(button) => {
                let serial = SERIAL_COUNTER.next_serial();
                handle.button(
                    self,
                    &button_event(button, ButtonState::Released, serial, time),
                );
            }
            Pointer::Scroll { x, y, wheel } => {
                handle.axis(self, scroll_frame(x, y, wheel, time));
            }
        }
        handle.frame(self);
    }

    fn move_to(&mut self, place: Option<Point<f64, Logical>>) {
        let Some(location) = place.or(self.mouse) else {
            return;
        };
        self.mouse = place;
        let focus = place.and_then(|place| self.under(place));
        let event = MotionEvent {
            location,
            serial: SERIAL_COUNTER.next_serial(),
            time: self.time(),
        };
        self.pointer.clone().motion(self, focus, &event);
    }

    /// The topmost surface at `place` that takes the mouse, and its own place.
    fn under(&self, place: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let top = self.top()?;
        self.layout(&top).into_iter().rev().find_map(|placed| {
            let origin = placed.at.loc.to_f64();
            let inside = place - origin;
            let takes = placed.at.to_f64().contains(place)
                && with_states(&placed.surface, |states| {
                    states
                        .cached_state
                        .get::<SurfaceAttributes>()
                        .current()
                        .input_region
                        .as_ref()
                        .is_none_or(|region| region.contains(inside.to_i32_floor()))
                });
            takes.then_some((placed.surface, origin))
        })
    }

    /// Every surface of a window with something to show, from the bottom up.
    fn layout(&self, root: &WlSurface) -> Vec<Placed> {
        let mut placed = Vec::new();
        // Where each window and menu has its corner, leaving out the shadow drawn around it.
        let mut corners = HashMap::from([(root.id(), Point::default())]);
        self.place_tree(root, Point::default(), &mut placed);
        for popup in &self.popups {
            let surface = popup.surface.wl_surface();
            let Some(parent) = popup.surface.get_parent_surface() else {
                continue;
            };
            if let Some(corner) = corners.get(&parent.id()).copied() {
                let corner = corner + popup.at.loc;
                corners.insert(surface.id(), corner);
                self.place_tree(surface, corner, &mut placed);
            }
        }
        placed
    }

    fn place_tree(&self, root: &WlSurface, corner: Point<i32, Logical>, placed: &mut Vec<Placed>) {
        let shadow = with_states(root, |states| {
            let mut state = states.cached_state.get::<SurfaceCachedState>();
            state.current().geometry.map(|shape| shape.loc)
        });
        let place = |surface: &WlSurface,
                     states: &smithay::wayland::compositor::SurfaceData,
                     parent: &Point<i32, Logical>| {
            if surface == root {
                *parent
            } else {
                let mut state = states.cached_state.get::<SubsurfaceCachedState>();
                *parent + state.current().location
            }
        };
        with_surface_tree_upward(
            root,
            corner - shadow.unwrap_or_default(),
            |surface, states, parent| TraversalAction::DoChildren(place(surface, states, parent)),
            |surface, states, parent| {
                let Some(shown) = self.surfaces.get(&surface.id()) else {
                    return;
                };
                if shown.content.is_none() {
                    return;
                }
                let mut view = states.cached_state.get::<ViewportCachedState>();
                let scale = shown.scale.max(1);
                let size = view
                    .current()
                    .size()
                    .unwrap_or_else(|| Size::from((shown.size.0 / scale, shown.size.1 / scale)));
                placed.push(Placed {
                    surface: surface.clone(),
                    at: Rectangle::new(place(surface, states, parent), size),
                });
            },
            |_, _, _| true,
        );
    }

    /// Takes in what the browser just committed to `surface`.
    fn absorb(&mut self, surface: &WlSurface) {
        let (buffer, scale, callbacks, feedback) = with_states(surface, |states| {
            let mut state = states.cached_state.get::<SurfaceAttributes>();
            let state = state.current();
            let mut feedback = states.cached_state.get::<PresentationFeedbackCachedState>();
            (
                state.buffer.take(),
                state.buffer_scale,
                std::mem::take(&mut state.frame_callbacks),
                std::mem::take(&mut feedback.current().callbacks),
            )
        });
        let shown = self.surfaces.entry(surface.id()).or_default();
        shown.scale = scale;
        shown.callbacks.extend(callbacks);
        shown.feedback.extend(feedback);
        let Some(buffer) = buffer else { return };
        let old = shown.content.take();
        shown.fresh = true;
        if let BufferAssignment::NewBuffer(buffer) = buffer {
            if let Ok(dmabuf) = get_dmabuf(&buffer) {
                let weak = dmabuf.weak();
                if let Some((id, image)) = self
                    .images
                    .iter_mut()
                    .find(|(_, image)| image.dmabuf == weak)
                {
                    let size = dmabuf.size();
                    shown.size = (size.w, size.h);
                    shown.content = Some(Drawn::Image(*id));
                    image.buffer = Some(buffer);
                    image.current = true;
                }
            } else {
                let size = with_buffer_contents(&buffer, |_, _, data| (data.width, data.height));
                shown.size = size.unwrap_or_default();
                shown.content = Some(Drawn::Memory(buffer));
            }
        }
        match old {
            Some(Drawn::Image(old)) => {
                let same = matches!(shown.content, Some(Drawn::Image(new)) if new == old);
                if !same && let Some(image) = self.images.get_mut(&old) {
                    image.current = false;
                    image.give_back();
                }
            }
            Some(Drawn::Memory(buffer)) => buffer.release(),
            None => {}
        }
    }

    /// Hands everything new in a window to the window system.
    fn present(&mut self, window: &WlSurface) {
        let on_top = self.top().is_some_and(|top| top == *window);
        let root = self
            .stage
            .as_ref()
            .filter(|_| on_top)
            .and_then(|stage| stage.root);
        let scale = self.view.scale;
        let layout = self.layout(window);
        for (index, placed) in layout.iter().enumerate() {
            let Some(shown) = self.surfaces.get_mut(&placed.surface.id()) else {
                continue;
            };
            if let Some(root) = root {
                if shown.layer.is_none() {
                    shown.layer = if index == 0 {
                        Some(root)
                    } else {
                        self.host.stack(root)
                    };
                }
                if let Some(layer) = shown.layer
                    && index > 0
                {
                    self.host.place(layer, placed.at, scale);
                }
            }
            if !shown.fresh && shown.callbacks.is_empty() && shown.feedback.is_empty() {
                continue;
            }
            self.tag = self.tag.wrapping_add(1);
            let sent = shown
                .layer
                .is_some_and(|layer| send(&mut self.host, layer, shown, self.tag));
            if sent
                && shown.fresh
                && let Some(Drawn::Image(image)) = shown.content
                && let Some(image) = self.images.get_mut(&image)
            {
                image.read = true;
            }
            // A picture still being imported is sent again once it is in.
            shown.fresh &= !sent && shown.layer.is_some();
            let wait = if sent { OVERDUE } else { UNSEEN };
            self.owed.insert(
                self.tag,
                Owed {
                    callbacks: std::mem::take(&mut shown.callbacks),
                    feedback: std::mem::take(&mut shown.feedback),
                    due: Instant::now() + wait,
                },
            );
        }
        self.clear_hidden();
    }

    /// Takes the layers of surfaces that show nothing any more off the screen, and lets the
    /// browser go on with them.
    fn clear_hidden(&mut self) {
        let root = self.stage.as_ref().and_then(|stage| stage.root);
        for shown in self.surfaces.values_mut() {
            if shown.content.is_some() {
                continue;
            }
            if let Some(layer) = shown.layer.take() {
                if Some(layer) == root {
                    self.tag = self.tag.wrapping_add(1);
                    self.host.show(layer, Content::Empty, self.tag);
                } else {
                    self.host.remove(layer);
                }
            }
            for callback in shown.callbacks.drain(..) {
                callback.done(millis(self.started));
            }
        }
    }

    /// Passes on what the window system said since the last time.
    pub(super) fn hear(&mut self) {
        let mut imported = false;
        for event in self.host.events() {
            match event {
                Event::Frame(tag) => {
                    let time = self.time();
                    if let Some(owed) = self.owed.get_mut(&tag) {
                        for callback in owed.callbacks.drain(..) {
                            callback.done(time);
                        }
                        if owed.feedback.is_empty() {
                            self.owed.remove(&tag);
                        }
                    }
                }
                Event::Shown {
                    tag,
                    time,
                    refresh,
                    sequence,
                    flags,
                } => {
                    // The presenting monitor may change without a resize. Keep Chromium's
                    // output mode and the timing of synthetic feedback in step with it.
                    if let Some(interval) = refresh.filter(|value| !value.is_zero())
                        && interval != self.frame
                        && let Some(previous) = self.output.current_mode()
                    {
                        let rate = (1000. / interval.as_secs_f64()).round() as i32;
                        if rate > 0 && rate != previous.refresh {
                            let mode = Mode {
                                refresh: rate,
                                ..previous
                            };
                            self.output.set_preferred(mode);
                            self.output
                                .change_current_state(Some(mode), None, None, None);
                            self.output.delete_mode(previous);
                            self.frame = interval;
                        }
                    }
                    let Some(owed) = self.owed.get_mut(&tag) else {
                        continue;
                    };
                    let refresh = refresh.map_or(Refresh::Unknown, Refresh::Fixed);
                    let flags = Kind::from_bits_truncate(flags);
                    for feedback in owed.feedback.drain(..) {
                        feedback.presented(&self.output, time, refresh, sequence, flags);
                    }
                    if owed.callbacks.is_empty() {
                        self.owed.remove(&tag);
                    }
                }
                Event::Skipped(tag) => {
                    if let Some(owed) = self.owed.get_mut(&tag) {
                        for feedback in owed.feedback.drain(..) {
                            feedback.discarded();
                        }
                        if owed.callbacks.is_empty() {
                            self.owed.remove(&tag);
                        }
                    }
                }
                Event::Released(id) => {
                    if let Some(image) = self.images.get_mut(&id) {
                        image.read = false;
                        image.give_back();
                    }
                }
                Event::Imported(id) => {
                    imported = true;
                    match self.images.get_mut(&id) {
                        Some(image) => {
                            if let Some(importing) = image.importing.take() {
                                let _ = importing.successful::<Self>();
                            }
                        }
                        // The browser dropped it in the meantime.
                        None => self.host.forget(id),
                    }
                }
                Event::Refused(id) => {
                    log::warn!("the window system cannot read a picture the browser drew");
                    if let Some(importing) = self
                        .images
                        .remove(&id)
                        .and_then(|mut image| image.importing.take())
                    {
                        importing.failed();
                    }
                }
            }
        }
        if imported {
            for window in self.windows.clone() {
                self.present(window.wl_surface());
            }
        }
    }

    /// Lets the browser go on where the window system has kept it waiting for too long, and
    /// gives how long until that is next needed.
    pub(super) fn settle(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let time = self.time();
        let (output, frame) = (&self.output, self.frame);
        // Both clocks run on from the same start, so the difference is what has passed here.
        self.owed.retain(|_, owed| {
            if owed.due > now {
                return true;
            }
            for callback in owed.callbacks.drain(..) {
                callback.done(time);
            }
            for feedback in owed.feedback.drain(..) {
                feedback.presented(output, monotonic(), Refresh::Fixed(frame), 0, Kind::empty());
            }
            false
        });
        self.owed
            .values()
            .map(|owed| owed.due.saturating_duration_since(now))
            .min()
    }

    /// Fetches what the browser copied, now that the display knows it did.
    pub(super) fn collect_copied(&mut self) {
        let Some(kind) = self.copied.take() else {
            return;
        };
        let Ok((read, write)) = std::io::pipe() else {
            return;
        };
        if request_data_device_client_selection(&self.seat, kind, OwnedFd::from(write)).is_err() {
            return;
        }
        let outside = Arc::clone(&self.outside);
        let notify = self.stage.as_ref().map(|stage| Arc::clone(&stage.notify));
        // The browser writes at its own pace, which nothing here may wait for.
        let _ = std::thread::Builder::new()
            .name("page-copy".into())
            .spawn(move || {
                let mut read = read;
                let mut text = Vec::new();
                if read.read_to_end(&mut text).is_ok()
                    && let Ok(text) = String::from_utf8(text)
                    && !text.is_empty()
                {
                    outside.copied(text);
                    if let Some(notify) = notify {
                        notify();
                    }
                }
            });
    }

    fn time(&self) -> u32 {
        millis(self.started)
    }
}

/// The time on the clock named by [`CLOCK`].
fn monotonic() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Duration::new(
        now.tv_sec.try_into().unwrap_or_default(),
        now.tv_nsec.try_into().unwrap_or_default(),
    )
}

/// Milliseconds since `start`, which wrap as the protocol says they do.
#[expect(clippy::cast_possible_truncation, reason = "the protocol's times wrap")]
fn millis(start: Instant) -> u32 {
    start.elapsed().as_millis() as u32
}

/// Gives `layer` what `shown` holds, or asks only for its next frame when that is not new.
fn send(host: &mut Host, layer: u64, shown: &Shown, tag: u32) -> bool {
    match &shown.content {
        _ if !shown.fresh => host.show(layer, Content::Same, tag),
        Some(Drawn::Image(image)) => host.show(layer, Content::Image(*image), tag),
        Some(Drawn::Memory(buffer)) => with_buffer_contents(buffer, |start, length, data| {
            let stride = usize::try_from(data.stride).ok()?;
            let width = usize::try_from(data.width).ok()?;
            let height = usize::try_from(data.height).ok()?;
            let offset = usize::try_from(data.offset).ok()?;
            let size = stride.checked_mul(height)?;
            if offset.checked_add(size)? > length || stride < width * PIXEL || size == 0 {
                return None;
            }
            #[expect(
                unsafe_code,
                reason = "the browser's memory is only given as a pointer"
            )]
            // SAFETY: the pool is mapped for `length` bytes from `start` for as long as this
            // closure runs, and the range was just checked against that. The browser leaves a
            // buffer alone from its commit until its release.
            let bytes = unsafe { std::slice::from_raw_parts(start.add(offset), size) };
            let pixels = Pixels {
                bytes,
                width,
                height,
                stride,
                alpha: data.format == wl_shm::Format::Argb8888,
            };
            Some(host.show(layer, Content::Pixels(pixels), tag))
        })
        .ok()
        .flatten()
        .unwrap_or(false),
        None => false,
    }
}

impl Image {
    /// Lets the browser draw to the picture again, once nothing shows it.
    fn give_back(&mut self) {
        if !self.current
            && !self.read
            && let Some(buffer) = self.buffer.take()
        {
            buffer.release();
        }
    }
}

/// Tells a window its size. It fills its display, so that it draws no frame of its own.
fn configure(surface: &ToplevelSurface, view: View) {
    surface.with_pending_state(|state| {
        state.size = Some(Size::from((
            i32::try_from(view.width).unwrap_or(i32::MAX),
            i32::try_from(view.height).unwrap_or(i32::MAX),
        )));
        state.states.set(xdg_toplevel::State::Activated);
        state.states.set(xdg_toplevel::State::Fullscreen);
    });
    surface.send_configure();
}

fn button_event(button: Button, state: ButtonState, serial: Serial, time: u32) -> ButtonEvent {
    // The kernel's names for the buttons, from `linux/input-event-codes.h`.
    let button = match button {
        Button::Left => 0x110,
        Button::Right => 0x111,
        Button::Middle => 0x112,
        Button::Back => 0x113,
        Button::Forward => 0x114,
    };
    ButtonEvent {
        serial,
        time,
        button,
        state,
    }
}

/// Scrolling that moves the page's content by `x` and `y` pixels.
fn scroll_frame(x: f64, y: f64, wheel: bool, time: u32) -> AxisFrame {
    let mut frame = AxisFrame::new(time).source(if wheel {
        AxisSource::Wheel
    } else {
        AxisSource::Finger
    });
    for (axis, moved) in [(Axis::Horizontal, -x), (Axis::Vertical, -y)] {
        if moved == 0. {
            continue;
        }
        frame = if wheel {
            let steps = moved / WHEEL_PIXELS;
            #[expect(clippy::cast_possible_truncation, reason = "a few steps of a wheel")]
            let units = (steps * WHEEL_STEP).round() as i32;
            frame.value(axis, steps * WHEEL_AXIS).v120(axis, units)
        } else {
            frame.value(axis, moved / TOUCHPAD_PIXELS)
        };
    }
    frame
}

impl BufferHandler for Nested {
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        let Ok(dmabuf) = get_dmabuf(buffer) else {
            return;
        };
        let weak = dmabuf.weak();
        let gone = self
            .images
            .iter()
            .find_map(|(id, image)| (image.dmabuf == weak).then_some(*id));
        if let Some(id) = gone {
            self.images.remove(&id);
            self.host.forget(id);
        }
    }
}

impl ShmHandler for Nested {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl DmabufHandler for Nested {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        self.next += 1;
        self.images.insert(
            self.next,
            Image {
                dmabuf: dmabuf.weak(),
                buffer: None,
                importing: Some(notifier),
                current: false,
                read: false,
            },
        );
        self.host.import(self.next, &dmabuf);
    }
}

impl SeatHandler for Nested {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seats
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(smithay::reexports::wayland_server::Resource::client);
        set_data_device_focus(&self.handle, seat, client);
    }

    fn cursor_image(&mut self, _: &Seat<Self>, image: CursorImageStatus) {
        self.outside.point_with(match image {
            CursorImageStatus::Hidden => None,
            CursorImageStatus::Named(cursor) => Some(cursor),
            // A page's own picture for the pointer stands for what it usually is.
            CursorImageStatus::Surface(_) => Some(CursorIcon::Default),
        });
        if let Some(stage) = &self.stage {
            (stage.notify)();
        }
    }
}

impl TabletSeatHandler for Nested {}

impl SelectionHandler for Nested {
    type SelectionUserData = Arc<str>;

    fn new_selection(
        &mut self,
        ty: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<Self>,
    ) {
        if ty != SelectionTarget::Clipboard {
            return;
        }
        // It can be read only after this returns: see `collect_copied`.
        self.copied = source.and_then(|source| {
            let kinds = source.mime_types();
            TEXT.iter()
                .find(|text| kinds.iter().any(|kind| kind == *text))
                .map(ToString::to_string)
        });
    }

    fn send_selection(
        &mut self,
        _: SelectionTarget,
        _: String,
        fd: OwnedFd,
        _: Seat<Self>,
        user_data: &Arc<str>,
    ) {
        let text = Arc::clone(user_data);
        // The browser reads at its own pace, which nothing here may wait for.
        let _ = std::thread::Builder::new()
            .name("page-paste".into())
            .spawn(move || std::fs::File::from(fd).write_all(text.as_bytes()));
    }
}

impl ClientDndGrabHandler for Nested {}
impl ServerDndGrabHandler for Nested {}

impl DataDeviceHandler for Nested {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data
    }
}

impl OutputHandler for Nested {}

impl FractionalScaleHandler for Nested {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let scale = self.view.scale;
        with_states(&surface, |states| {
            with_fractional_scale(states, |state| state.set_preferred_scale(scale));
        });
    }
}

impl XdgActivationHandler for Nested {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        _: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.activation.remove_token(&token);
        let place = self
            .windows
            .iter()
            .position(|window| *window.wl_surface() == surface);
        if let Some(place) = place
            && place + 1 < self.windows.len()
        {
            self.leave_stage();
            let window = self.windows.remove(place);
            self.windows.push(window);
            self.enter_stage();
        }
    }
}

impl XdgDecorationHandler for Nested {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(Decoration::ServerSide);
        });
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _: Decoration) {
        toplevel.with_pending_state(|state| {
            state.decoration_mode = Some(Decoration::ServerSide);
        });
        toplevel.send_pending_configure();
    }

    fn unset_mode(&mut self, _: ToplevelSurface) {}
}

impl XdgShellHandler for Nested {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.shell
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.output.enter(surface.wl_surface());
        configure(&surface, self.view);
        self.leave_stage();
        self.windows.push(surface);
        self.enter_stage();
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let shows = self.windows.last() == Some(&surface);
        if shows {
            self.leave_stage();
        }
        self.windows.retain(|window| *window != surface);
        if shows {
            self.enter_stage();
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _: Option<WlOutput>) {
        configure(&surface, self.view);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        let at = self.fit(&surface, positioner);
        surface.with_pending_state(|state| state.geometry = at);
        let _ = surface.send_configure();
        self.output.enter(surface.wl_surface());
        self.popups.push(Popup { surface, at });
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let at = self.fit(&surface, positioner);
        surface.with_pending_state(|state| {
            state.geometry = at;
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
        if let Some(popup) = self
            .popups
            .iter_mut()
            .find(|popup| popup.surface == surface)
        {
            popup.at = at;
        }
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        self.popups.retain(|popup| popup.surface != surface);
    }

    // Everything the mouse does here is already the browser's, which closes its own menus.
    fn grab(&mut self, _: PopupSurface, _: WlSeat, _: Serial) {}
}

impl Nested {
    /// Where a menu goes so that it stays inside its window.
    fn fit(&self, surface: &PopupSurface, positioner: PositionerState) -> Rectangle<i32, Logical> {
        let room = surface.get_parent_surface().and_then(|parent| {
            self.window_of(&parent)?;
            let mut corner = Point::default();
            let mut above = Some(parent);
            while let Some(popup) = above.take().and_then(|surface| {
                self.popups
                    .iter()
                    .find(|popup| *popup.surface.wl_surface() == surface)
            }) {
                corner += popup.at.loc;
                above = popup.surface.get_parent_surface();
            }
            let size = Size::from((
                i32::try_from(self.view.width).ok()?,
                i32::try_from(self.view.height).ok()?,
            ));
            Some(Rectangle::new(Point::default() - corner, size))
        });
        room.map_or_else(
            || positioner.get_geometry(),
            |room| positioner.get_unconstrained_geometry(room),
        )
    }
}

impl CompositorHandler for Nested {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    #[expect(
        clippy::expect_used,
        reason = "every client is accepted in this crate, with this data"
    )]
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<Connected>()
            .expect("the browser's connection carries its own data")
            .0
    }

    fn commit(&mut self, surface: &WlSurface) {
        // What a synchronized child commits counts only with its parent's commit.
        if is_sync_subsurface(surface) {
            return;
        }
        let mut changed = Vec::new();
        with_surface_tree_upward(
            surface,
            (),
            |_, _, ()| TraversalAction::DoChildren(()),
            |surface, _, ()| changed.push(surface.clone()),
            |_, _, ()| true,
        );
        for surface in changed {
            self.absorb(&surface);
        }
        if let Some(window) = self.window_of(surface) {
            self.present(&window);
        } else if get_role(surface).is_none_or(|role| role == "cursor_image") {
            // Nothing shows it, so nothing holds it up either.
            let time = self.time();
            if let Some(shown) = self.surfaces.get_mut(&surface.id()) {
                for callback in shown.callbacks.drain(..) {
                    callback.done(time);
                }
            }
        }
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        let Some(shown) = self.surfaces.remove(&surface.id()) else {
            return;
        };
        if let Some(layer) = shown.layer
            && self.stage.as_ref().and_then(|stage| stage.root) != Some(layer)
        {
            self.host.remove(layer);
        }
        match shown.content {
            Some(Drawn::Image(image)) => {
                if let Some(image) = self.images.get_mut(&image) {
                    image.current = false;
                    image.give_back();
                }
            }
            Some(Drawn::Memory(buffer)) => buffer.release(),
            None => {}
        }
    }
}

delegate_compositor!(Nested);
delegate_cursor_shape!(Nested);
delegate_data_device!(Nested);
delegate_dmabuf!(Nested);
delegate_fractional_scale!(Nested);
delegate_output!(Nested);
delegate_presentation!(Nested);
delegate_seat!(Nested);
delegate_shm!(Nested);
delegate_viewporter!(Nested);
delegate_xdg_activation!(Nested);
delegate_xdg_decoration!(Nested);
delegate_xdg_shell!(Nested);
