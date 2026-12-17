//! Shows a browser's frames on Patchwork's own Wayland connection.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use raw_window_handle::RawWindowHandle;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::utils::{Logical, Rectangle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_output, wl_region, wl_registry, wl_shm, wl_shm_pool,
    wl_subcompositor, wl_subsurface, wl_surface,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, WEnum, delegate_noop,
    event_created_child,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1, zwp_linux_dmabuf_feedback_v1, zwp_linux_dmabuf_v1,
};
use wayland_protocols::wp::presentation_time::client::{wp_presentation, wp_presentation_feedback};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};

use super::host::{Content, Event, Formats, Screen};
use super::shm::{PIXEL, Pixels, Shared};

/// Copies of a page drawn in memory that may be on their way to the screen at once: one shown,
/// one queued and one being filled.
const COPIES: usize = 3;
/// Bytes of one entry in the table of formats: a format, padding and a modifier.
const TABLE_ENTRY: usize = 16;

/// Patchwork's Wayland connection, used from the browser's own thread.
#[derive(Debug)]
pub(super) struct Wayland {
    connection: Connection,
    queue: EventQueue<State>,
    handle: QueueHandle<State>,
    state: State,
    compositor: wl_compositor::WlCompositor,
    subcompositor: wl_subcompositor::WlSubcompositor,
    viewporter: wp_viewporter::WpViewporter,
    shm: wl_shm::WlShm,
    presentation: Option<wp_presentation::WpPresentation>,
    dmabuf: Option<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1>,
    layers: HashMap<u64, Layer>,
    next: u64,
}

/// What the connection's events add up to.
#[derive(Debug, Default)]
struct State {
    events: Vec<Event>,
    images: HashMap<u64, wl_buffer::WlBuffer>,
    table: Vec<Format>,
    formats: Formats,
    screen: Option<Screen>,
}

/// A surface that shows something.
#[derive(Debug)]
struct Layer {
    surface: wl_surface::WlSurface,
    /// How it sits on its root; a surface of Patchwork's own window has none.
    child: Option<(wl_subsurface::WlSubsurface, wp_viewport::WpViewport)>,
    root: Option<u64>,
    copies: Vec<Copy>,
}

/// A picture copied from the browser's memory.
#[derive(Debug)]
struct Copy {
    memory: Shared,
    buffer: wl_buffer::WlBuffer,
    busy: Arc<AtomicBool>,
    size: (usize, usize, bool),
}

/// What a buffer on the connection is for.
#[derive(Debug)]
enum Use {
    Import,
    Copy(Arc<AtomicBool>),
}

impl Wayland {
    /// Joins the connection behind `backend`.
    pub(super) fn new(backend: Backend) -> io::Result<Self> {
        let connection = Connection::from_backend(backend);
        let (globals, mut queue) =
            registry_queue_init::<State>(&connection).map_err(io::Error::other)?;
        let handle = queue.handle();
        let mut state = State::default();
        let dmabuf: Option<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1> =
            globals.bind(&handle, 4..=4, ()).ok();
        let feedback = dmabuf
            .as_ref()
            .map(|dmabuf| dmabuf.get_default_feedback(&handle, ()));
        bind_outputs(&globals, &handle);
        queue.roundtrip(&mut state).map_err(io::Error::other)?;
        if let Some(feedback) = feedback {
            feedback.destroy();
        }
        Ok(Self {
            compositor: globals.bind(&handle, 4..=6, ()).map_err(io::Error::other)?,
            subcompositor: globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?,
            viewporter: globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?,
            shm: globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?,
            presentation: globals.bind(&handle, 1..=1, ()).ok(),
            dmabuf,
            connection,
            queue,
            handle,
            state,
            layers: HashMap::new(),
            next: 0,
        })
    }

    pub(super) fn formats(&self) -> &Formats {
        &self.state.formats
    }

    pub(super) fn screen(&self) -> Screen {
        self.state.screen.unwrap_or_default()
    }

    pub(super) fn import(&mut self, image: u64, buffer: &Dmabuf) {
        let Some(dmabuf) = &self.dmabuf else {
            self.state.events.push(Event::Refused(image));
            return;
        };
        let params = dmabuf.create_params(&self.handle, image);
        let format = buffer.format();
        let modifier = u64::from(format.modifier);
        for (plane, ((file, offset), stride)) in
            (0_u32..).zip(buffer.handles().zip(buffer.offsets()).zip(buffer.strides()))
        {
            #[expect(clippy::cast_possible_truncation, reason = "the protocol sends halves")]
            params.add(
                file,
                plane,
                offset,
                stride,
                (modifier >> 32) as u32,
                modifier as u32,
            );
        }
        let size = buffer.size();
        // The kind of import that answers: the other one ends the whole connection, and with it
        // Patchwork, when the window system cannot read the picture.
        params.create(
            size.w,
            size.h,
            format.code as u32,
            zwp_linux_buffer_params_v1::Flags::empty(),
        );
    }

    pub(super) fn forget(&mut self, image: u64) {
        if let Some(buffer) = self.state.images.remove(&image) {
            buffer.destroy();
        }
    }

    pub(super) fn adopt(&mut self, target: RawWindowHandle) -> Option<u64> {
        let RawWindowHandle::Wayland(target) = target else {
            return None;
        };
        #[expect(unsafe_code, reason = "the surface comes from another library")]
        // SAFETY: the target is a live surface of this very connection: `Display::attach` asks
        // for that, and for it to live until `Display::detach` came back.
        let id = unsafe {
            ObjectId::from_ptr(
                wl_surface::WlSurface::interface(),
                target.surface.as_ptr().cast(),
            )
        }
        .ok()?;
        let surface = wl_surface::WlSurface::from_id(&self.connection, id).ok()?;
        Some(self.add(Layer {
            surface,
            child: None,
            root: None,
            copies: Vec::new(),
        }))
    }

    pub(super) fn stack(&mut self, root: u64) -> Option<u64> {
        let parent = &self.layers.get(&root)?.surface;
        let surface = self.compositor.create_surface(&self.handle, ());
        let child = self
            .subcompositor
            .get_subsurface(&surface, parent, &self.handle, ());
        child.set_desync();
        let viewport = self.viewporter.get_viewport(&surface, &self.handle, ());
        // The mouse belongs to Patchwork's window, which passes it on.
        let nowhere = self.compositor.create_region(&self.handle, ());
        surface.set_input_region(Some(&nowhere));
        nowhere.destroy();
        Some(self.add(Layer {
            surface,
            child: Some((child, viewport)),
            root: Some(root),
            copies: Vec::new(),
        }))
    }

    fn add(&mut self, layer: Layer) -> u64 {
        self.next += 1;
        self.layers.insert(self.next, layer);
        self.next
    }

    pub(super) fn place(&mut self, layer: u64, at: Rectangle<i32, Logical>) {
        let Some(layer) = self.layers.get(&layer) else {
            return;
        };
        if let Some((child, viewport)) = &layer.child {
            child.set_position(at.loc.x, at.loc.y);
            viewport.set_destination(at.size.w.max(1), at.size.h.max(1));
            // A child's place takes effect with its parent's next commit.
            if let Some(root) = layer.root.and_then(|root| self.layers.get(&root)) {
                root.surface.commit();
            }
        }
    }

    pub(super) fn show(&mut self, layer: u64, content: Content<'_>, tag: u32) -> bool {
        let Some(layer) = self.layers.get_mut(&layer) else {
            return false;
        };
        let surface = layer.surface.clone();
        match content {
            Content::Image(image) => {
                let Some(buffer) = self.state.images.get(&image) else {
                    return false;
                };
                surface.attach(Some(buffer), 0, 0);
            }
            Content::Pixels(pixels) => {
                let Some(copy) = layer.copy(&pixels, &self.shm, &self.handle) else {
                    return false;
                };
                surface.attach(Some(&copy.buffer), 0, 0);
            }
            Content::Empty => surface.attach(None, 0, 0),
            Content::Same => {}
        }
        if !matches!(content, Content::Same) {
            surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        }
        surface.frame(&self.handle, tag);
        if let Some(presentation) = &self.presentation {
            presentation.feedback(&surface, &self.handle, tag);
        }
        surface.commit();
        true
    }

    pub(super) fn remove(&mut self, layer: u64) {
        if let Some(Layer { surface, child, .. }) = self.layers.remove(&layer) {
            if let Some((child, viewport)) = child {
                viewport.destroy();
                child.destroy();
                surface.destroy();
            } else {
                // An adopted surface stays, but it must let go of the browser's picture.
                surface.attach(None, 0, 0);
                surface.commit();
            }
        }
        // What was asked for has to leave before the surface's owner goes on to destroy it.
        let _ = self.connection.flush();
    }

    pub(super) fn events(&mut self) -> Vec<Event> {
        let _ = self.queue.dispatch_pending(&mut self.state);
        std::mem::take(&mut self.state.events)
    }

    pub(super) fn wait(&mut self, wait: impl FnOnce(Option<BorrowedFd<'_>>) -> bool) -> bool {
        // A send that would block is tried again on the next turn.
        let _ = self.connection.flush();
        let Some(guard) = self.queue.prepare_read() else {
            // Events are already here: look at the other files without waiting.
            wait(None);
            return true;
        };
        // While the guard is held no other thread can finish reading the connection, so it goes
        // as soon as the wait is over.
        if wait(Some(guard.connection_fd())) {
            match guard.read() {
                Ok(_) => true,
                Err(wayland_client::backend::WaylandError::Io(error)) => {
                    error.kind() == io::ErrorKind::WouldBlock
                }
                Err(_) => false,
            }
        } else {
            true
        }
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
        for layer in self.layers.keys().copied().collect::<Vec<_>>() {
            self.remove(layer);
        }
        for (_, buffer) in self.state.images.drain() {
            buffer.destroy();
        }
        let _ = self.connection.flush();
    }
}

impl Layer {
    /// A copy of `pixels` in memory the window system can read, or `None` while every copy is
    /// still being read.
    fn copy(
        &mut self,
        pixels: &Pixels<'_>,
        shm: &wl_shm::WlShm,
        handle: &QueueHandle<State>,
    ) -> Option<&Copy> {
        let size = (pixels.width, pixels.height, pixels.alpha);
        self.copies
            .retain(|copy| copy.size == size || copy.busy.load(Ordering::Acquire));
        let free = self
            .copies
            .iter()
            .position(|copy| copy.size == size && !copy.busy.load(Ordering::Acquire));
        let at = match free {
            Some(at) => at,
            None if self.copies.len() < COPIES => {
                self.copies.push(Copy::new(size, shm, handle)?);
                self.copies.len() - 1
            }
            None => return None,
        };
        let copy = self.copies.get_mut(at)?;
        copy.memory.fill(pixels);
        copy.busy.store(true, Ordering::Release);
        Some(copy)
    }
}

impl Copy {
    fn new(
        size: (usize, usize, bool),
        shm: &wl_shm::WlShm,
        handle: &QueueHandle<State>,
    ) -> Option<Self> {
        let (width, height, alpha) = size;
        let stride = width * PIXEL;
        let length = stride * height;
        let memory = Shared::new(length).ok()?;
        let pool = shm.create_pool(memory.file(), i32::try_from(length).ok()?, handle, ());
        let busy = Arc::new(AtomicBool::new(false));
        let buffer = pool.create_buffer(
            0,
            i32::try_from(width).ok()?,
            i32::try_from(height).ok()?,
            i32::try_from(stride).ok()?,
            if alpha {
                wl_shm::Format::Argb8888
            } else {
                wl_shm::Format::Xrgb8888
            },
            handle,
            Use::Copy(Arc::clone(&busy)),
        );
        pool.destroy();
        Some(Self {
            memory,
            buffer,
            busy,
            size,
        })
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// Asks every output for its mode.
fn bind_outputs(globals: &GlobalList, handle: &QueueHandle<State>) {
    globals.contents().with_list(|list| {
        for global in list {
            if global.interface == wl_output::WlOutput::interface().name {
                globals
                    .registry()
                    .bind::<wl_output::WlOutput, _, _>(global.name, 1, handle, ());
            }
        }
    });
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Mode {
            flags: WEnum::Value(flags),
            width,
            height,
            refresh,
        } = event
            && flags.contains(wl_output::Mode::Current)
            && state.screen.is_none_or(|screen| screen.refresh < refresh)
        {
            state.screen = Some(Screen {
                width,
                height,
                refresh,
            });
        }
    }
}

impl Dispatch<zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_linux_dmabuf_feedback_v1::Event::FormatTable { fd, size } => {
                state.table = read_table(fd.as_fd(), size as usize);
            }
            zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } => {
                if let Ok(device) = device.try_into() {
                    state.formats.device = u64::from_ne_bytes(device);
                }
            }
            zwp_linux_dmabuf_feedback_v1::Event::TrancheFormats { indices } => {
                for index in indices.as_chunks::<2>().0 {
                    let format = state.table.get(usize::from(u16::from_ne_bytes(*index)));
                    if let Some(format) = format
                        && !state.formats.formats.contains(format)
                    {
                        state.formats.formats.push(*format);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The pictures the browser may draw, out of everything in the window system's table. Places
/// stay as they are: what is not offered keeps its slot with a format nobody asks for.
fn read_table(file: BorrowedFd<'_>, size: usize) -> Vec<Format> {
    let mut bytes = vec![0; size];
    let mut read = 0;
    while let Some(rest) = bytes.get_mut(read..)
        && !rest.is_empty()
    {
        match rustix::io::pread(file, rest, read as u64) {
            Ok(0) | Err(_) => break,
            Ok(count) => read += count,
        }
    }
    bytes
        .as_chunks::<TABLE_ENTRY>()
        .0
        .iter()
        .map(|entry| {
            let [a, b, c, d, _, _, _, _, modifier @ ..] = *entry;
            Format {
                code: Fourcc::try_from(u32::from_ne_bytes([a, b, c, d])).unwrap_or(Fourcc::R8),
                modifier: Modifier::from(u64::from_ne_bytes(modifier)),
            }
        })
        .collect()
}

impl Dispatch<zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, u64> for State {
    fn event(
        state: &mut Self,
        proxy: &zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        data: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_linux_buffer_params_v1::Event::Created { buffer } => {
                state.images.insert(*data, buffer);
                state.events.push(Event::Imported(*data));
            }
            zwp_linux_buffer_params_v1::Event::Failed => {
                state.events.push(Event::Refused(*data));
            }
            _ => {}
        }
        proxy.destroy();
    }

    event_created_child!(State, zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (wl_buffer::WlBuffer, Use::Import),
    ]);
}

impl Dispatch<wl_buffer::WlBuffer, Use> for State {
    fn event(
        state: &mut Self,
        proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &Use,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !matches!(event, wl_buffer::Event::Release) {
            return;
        }
        match data {
            Use::Import => {
                let image = state
                    .images
                    .iter()
                    .find_map(|(image, held)| (held == proxy).then_some(*image));
                state.events.extend(image.map(Event::Released));
            }
            Use::Copy(busy) => busy.store(false, Ordering::Release),
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u32> for State {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        data: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.events.push(Event::Frame(*data));
        }
    }
}

impl Dispatch<wp_presentation_feedback::WpPresentationFeedback, u32> for State {
    fn event(
        state: &mut Self,
        _: &wp_presentation_feedback::WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        data: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => state.events.push(Event::Shown {
                tag: *data,
                time: Duration::new(join(tv_sec_hi, tv_sec_lo), tv_nsec),
                refresh: (refresh > 0).then(|| Duration::from_nanos(refresh.into())),
                sequence: join(seq_hi, seq_lo),
                flags: match flags {
                    WEnum::Value(flags) => flags.bits(),
                    WEnum::Unknown(bits) => bits,
                },
            }),
            wp_presentation_feedback::Event::Discarded => {
                state.events.push(Event::Skipped(*data));
            }
            _ => {}
        }
    }
}

/// A number sent as two halves.
fn join(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

delegate_noop!(State: wl_compositor::WlCompositor);
delegate_noop!(State: wl_subcompositor::WlSubcompositor);
delegate_noop!(State: wl_subsurface::WlSubsurface);
delegate_noop!(State: wl_region::WlRegion);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: wp_viewporter::WpViewporter);
delegate_noop!(State: wp_viewport::WpViewport);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wp_presentation::WpPresentation);
delegate_noop!(State: ignore zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1);
