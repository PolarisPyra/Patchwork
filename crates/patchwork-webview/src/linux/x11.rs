//! Shows a browser's frames on an X11 display.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Duration;

use raw_window_handle::RawWindowHandle;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::utils::{Logical, Rectangle};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::present::{self, CompleteKind, ConnectionExt as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _, ImageFormat};
use x11rb::protocol::{Event as XEvent, dri3, randr, shm};
use x11rb::rust_connection::RustConnection;
use x11rb::utils::RawFdContainer;

use super::host::{Content, Event, Formats, Screen};
use super::shm::{PIXEL, Pixels, Shared};

/// Copies of a page drawn in memory that may be on their way to the screen at once: one shown,
/// one queued and one being filled.
const COPIES: usize = 3;
/// Bits of a pixel of every format the browser is offered.
const BITS: u8 = 32;
/// Depth of a window whose alpha means something.
const ALPHA: u8 = 32;
/// Depth of a window without alpha.
const OPAQUE: u8 = 24;

/// A connection of the browser's own to Patchwork's X11 display.
#[derive(Debug)]
pub(super) struct X11 {
    connection: RustConnection,
    root: xproto::Window,
    formats: Formats,
    screen: Screen,
    clock: PresentationClock,
    shm: bool,
    shared_pixmaps: bool,
    images: HashMap<u64, Image>,
    layers: HashMap<u64, Layer>,
    next: u64,
    events: Vec<Event>,
}

/// A browser's GPU picture, as a pixmap for each depth of window it was shown in.
#[derive(Debug)]
struct Image {
    buffer: Dmabuf,
    pixmaps: HashMap<u8, xproto::Pixmap>,
}

/// A window that shows something.
#[derive(Debug)]
struct Layer {
    window: xproto::Window,
    depth: u8,
    visual: xproto::Visualid,
    /// Whether the window is this one's own, and not one of Patchwork's.
    own: bool,
    at: Option<Rectangle<i32, Logical>>,
    gc: Option<xproto::Gcontext>,
    copies: Vec<Copy>,
    /// The GPU pictures the display may still be reading for this window.
    reading: Vec<u64>,
}

/// A picture copied from the browser's memory.
#[derive(Debug)]
struct Copy {
    memory: Shared,
    segment: shm::Seg,
    pixmap: xproto::Pixmap,
    busy: bool,
    size: (usize, usize),
}

impl X11 {
    /// Connects to the display named in the environment, the one Patchwork is on.
    pub(super) fn new() -> io::Result<Self> {
        let (connection, screen) = x11rb::connect(None).map_err(io::Error::other)?;
        let root = connection
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| io::Error::other("the X11 display has no screen"))?
            .root;
        connection
            .present_query_version(1, 2)
            .map_err(io::Error::other)?
            .reply()
            .map_err(io::Error::other)?;
        let shm = shm::query_version(&connection)
            .ok()
            .and_then(|version| version.reply().ok())
            .filter(|version| (version.major_version, version.minor_version) >= (1, 2));
        Ok(Self {
            formats: gpu_formats(&connection, root).unwrap_or_default(),
            screen: current_screen(&connection, root).unwrap_or_default(),
            clock: PresentationClock::default(),
            shm: shm.is_some(),
            shared_pixmaps: shm.is_some_and(|version| {
                version.shared_pixmaps && version.pixmap_format == u8::from(ImageFormat::Z_PIXMAP)
            }),
            connection,
            root,
            images: HashMap::new(),
            layers: HashMap::new(),
            next: 0,
            events: Vec::new(),
        })
    }

    pub(super) fn formats(&self) -> &Formats {
        &self.formats
    }

    pub(super) fn screen(&self) -> Screen {
        self.screen
    }

    pub(super) fn import(&mut self, image: u64, buffer: &Dmabuf) {
        let depth = match buffer.format().code {
            Fourcc::Argb8888 => ALPHA,
            _ => OPAQUE,
        };
        let pixmap = self.pixmap(buffer, depth);
        self.events.push(if let Some(pixmap) = pixmap {
            self.images.insert(
                image,
                Image {
                    buffer: buffer.clone(),
                    pixmaps: HashMap::from([(depth, pixmap)]),
                },
            );
            Event::Imported(image)
        } else {
            Event::Refused(image)
        });
    }

    /// Names `buffer` on the display, for windows of `depth`.
    fn pixmap(&self, buffer: &Dmabuf, depth: u8) -> Option<xproto::Pixmap> {
        let pixmap = self.connection.generate_id().ok()?;
        let planes: Vec<RawFdContainer> = buffer
            .handles()
            .map(|file| file.try_clone_to_owned())
            .collect::<io::Result<_>>()
            .ok()?;
        let mut layout = [(0, 0); 4];
        for (slot, plane) in layout
            .iter_mut()
            .zip(buffer.strides().zip(buffer.offsets()))
        {
            *slot = plane;
        }
        let [first, second, third, fourth] = layout;
        let size = buffer.size();
        dri3::pixmap_from_buffers(
            &self.connection,
            pixmap,
            self.root,
            u16::try_from(size.w).ok()?,
            u16::try_from(size.h).ok()?,
            first.0,
            first.1,
            second.0,
            second.1,
            third.0,
            third.1,
            fourth.0,
            fourth.1,
            depth,
            BITS,
            u64::from(buffer.format().modifier),
            planes,
        )
        .ok()?
        .check()
        .ok()?;
        Some(pixmap)
    }

    pub(super) fn forget(&mut self, image: u64) {
        for pixmap in self
            .images
            .remove(&image)
            .into_iter()
            .flat_map(|image| image.pixmaps.into_values())
        {
            let _ = self.connection.free_pixmap(pixmap);
        }
    }

    pub(super) fn adopt(&mut self, target: RawWindowHandle) -> Option<u64> {
        let RawWindowHandle::Xcb(target) = target else {
            return None;
        };
        let window = target.window.get();
        let visual = target.visual_id?.get();
        let depth = self
            .connection
            .get_geometry(window)
            .ok()?
            .reply()
            .ok()?
            .depth;
        self.add(window, depth, visual, false)
    }

    pub(super) fn stack(&mut self, root: u64) -> Option<u64> {
        let Layer {
            window: parent,
            depth,
            visual,
            ..
        } = *self.layers.get(&root)?;
        let window = self.connection.generate_id().ok()?;
        // Without a mask of its own the window lets the mouse through to its parent.
        self.connection
            .create_window(
                depth,
                window,
                parent,
                0,
                0,
                1,
                1,
                0,
                xproto::WindowClass::INPUT_OUTPUT,
                visual,
                &xproto::CreateWindowAux::new(),
            )
            .ok()?;
        self.add(window, depth, visual, true)
    }

    fn add(
        &mut self,
        window: xproto::Window,
        depth: u8,
        visual: xproto::Visualid,
        own: bool,
    ) -> Option<u64> {
        let id = self.connection.generate_id().ok()?;
        self.connection
            .present_select_input(
                id,
                window,
                present::EventMask::COMPLETE_NOTIFY | present::EventMask::IDLE_NOTIFY,
            )
            .ok()?;
        self.next += 1;
        self.layers.insert(
            self.next,
            Layer {
                window,
                depth,
                visual,
                own,
                at: None,
                gc: None,
                copies: Vec::new(),
                reading: Vec::new(),
            },
        );
        Some(self.next)
    }

    pub(super) fn place(&mut self, layer: u64, at: Rectangle<i32, Logical>, scale: f64) {
        let Some(layer) = self.layers.get_mut(&layer) else {
            return;
        };
        if !layer.own || layer.at == Some(at) {
            return;
        }
        let pixels = at.to_f64().to_physical(scale).to_i32_round::<i32>();
        let new = layer.at.replace(at).is_none();
        let _ = self.connection.configure_window(
            layer.window,
            &xproto::ConfigureWindowAux::new()
                .x(pixels.loc.x)
                .y(pixels.loc.y)
                .width(pixels.size.w.max(1).unsigned_abs())
                .height(pixels.size.h.max(1).unsigned_abs()),
        );
        if new {
            let _ = self.connection.map_window(layer.window);
        }
    }

    pub(super) fn show(&mut self, layer: u64, content: Content<'_>, tag: u32) -> bool {
        let Some((window, depth)) = self
            .layers
            .get(&layer)
            .map(|layer| (layer.window, layer.depth))
        else {
            return false;
        };
        let pixmap = match content {
            Content::Image(image) => {
                let Some(pixmap) = self.image_for(image, depth) else {
                    return false;
                };
                if let Some(layer) = self.layers.get_mut(&layer)
                    && !layer.reading.contains(&image)
                {
                    layer.reading.push(image);
                }
                pixmap
            }
            Content::Pixels(pixels) => {
                let Some(pixmap) = self.copy(layer, &pixels) else {
                    return false;
                };
                pixmap
            }
            Content::Empty | Content::Same => {
                return self
                    .connection
                    .present_notify_msc(window, tag, 0, 1, 0)
                    .is_ok();
            }
        };
        self.connection
            .present_pixmap(window, pixmap, tag, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, &[])
            .is_ok()
    }

    /// The pixmap of `image` a window of `depth` can show.
    fn image_for(&mut self, image: u64, depth: u8) -> Option<xproto::Pixmap> {
        let held = self.images.get(&image)?;
        if let Some(pixmap) = held.pixmaps.get(&depth) {
            return Some(*pixmap);
        }
        let pixmap = self.pixmap(&held.buffer, depth)?;
        self.images.get_mut(&image)?.pixmaps.insert(depth, pixmap);
        Some(pixmap)
    }

    /// Copies `pixels` to a pixmap nothing shows, or gives `None` while there is none.
    fn copy(&mut self, layer: u64, pixels: &Pixels<'_>) -> Option<xproto::Pixmap> {
        if !self.shm {
            return None;
        }
        let connection = &self.connection;
        let layer = self.layers.get_mut(&layer)?;
        let size = (pixels.width, pixels.height);
        let (width, height) = (
            u16::try_from(pixels.width).ok()?,
            u16::try_from(pixels.height).ok()?,
        );
        layer.copies.retain(|copy| {
            let keep = copy.size == size || copy.busy;
            if !keep {
                copy.free(connection);
            }
            keep
        });
        let free = layer
            .copies
            .iter()
            .position(|copy| copy.size == size && !copy.busy);
        let at = match free {
            Some(at) => at,
            None if layer.copies.len() < COPIES => {
                let memory = Shared::new(pixels.width * pixels.height * PIXEL).ok()?;
                let segment = connection.generate_id().ok()?;
                let file = memory.file().try_clone_to_owned().ok()?;
                // X requires a writable attachment for shared pixmaps. We only
                // present them as sources and wait for IdleNotify before reuse.
                shm::attach_fd(connection, segment, file, !self.shared_pixmaps).ok()?;
                let pixmap = connection.generate_id().ok()?;
                if self.shared_pixmaps {
                    shm::create_pixmap(
                        connection,
                        pixmap,
                        layer.window,
                        width,
                        height,
                        layer.depth,
                        segment,
                        0,
                    )
                    .ok()?;
                } else {
                    connection
                        .create_pixmap(layer.depth, pixmap, layer.window, width, height)
                        .ok()?;
                }
                layer.copies.push(Copy {
                    memory,
                    segment,
                    pixmap,
                    busy: false,
                    size,
                });
                layer.copies.len() - 1
            }
            None => return None,
        };
        let copy = layer.copies.get_mut(at)?;
        copy.memory.fill(pixels);
        if !self.shared_pixmaps {
            let gc = if let Some(gc) = layer.gc {
                gc
            } else {
                let gc = connection.generate_id().ok()?;
                connection
                    .create_gc(gc, layer.window, &xproto::CreateGCAux::new())
                    .ok()?;
                *layer.gc.insert(gc)
            };
            shm::put_image(
                connection,
                copy.pixmap,
                gc,
                width,
                height,
                0,
                0,
                width,
                height,
                0,
                0,
                layer.depth,
                ImageFormat::Z_PIXMAP.into(),
                false,
                copy.segment,
                0,
            )
            .ok()?;
        }
        copy.busy = true;
        Some(copy.pixmap)
    }

    pub(super) fn remove(&mut self, layer: u64) {
        let Some(layer) = self.layers.remove(&layer) else {
            return;
        };
        // The window shows nothing of the browser's any more, so it need not be waited for.
        self.events
            .extend(layer.reading.into_iter().map(Event::Released));
        for copy in &layer.copies {
            copy.free(&self.connection);
        }
        if let Some(gc) = layer.gc {
            let _ = self.connection.free_gc(gc);
        }
        if layer.own {
            let _ = self.connection.destroy_window(layer.window);
        }
        // The window's owner may destroy it next, on another connection: everything asked for
        // here has to be done by then.
        let _ = self
            .connection
            .get_input_focus()
            .map(|done| done.reply().ok());
    }

    pub(super) fn events(&mut self) -> Vec<Event> {
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            match event {
                XEvent::PresentCompleteNotify(done) => {
                    self.events.push(Event::Frame(done.serial));
                    if done.kind == CompleteKind::PIXMAP {
                        if let Some(rate) =
                            self.clock.observe(done.msc, done.ust, self.screen.refresh)
                        {
                            self.screen.refresh = rate;
                        }
                        self.events.push(Event::Shown {
                            tag: done.serial,
                            time: Duration::from_micros(done.ust),
                            refresh: Some(period(self.screen.refresh)),
                            sequence: done.msc,
                            flags: 0,
                        });
                    }
                }
                XEvent::PresentIdleNotify(idle) => self.idle(idle.pixmap),
                XEvent::Error(error) => log::debug!("X11 refused a page's request: {error:?}"),
                _ => {}
            }
        }
        std::mem::take(&mut self.events)
    }

    /// Notes that the display no longer reads `pixmap`.
    fn idle(&mut self, pixmap: xproto::Pixmap) {
        let image = self.images.iter().find_map(|(id, image)| {
            image
                .pixmaps
                .values()
                .any(|held| *held == pixmap)
                .then_some(*id)
        });
        if let Some(image) = image {
            self.events.push(Event::Released(image));
            for layer in self.layers.values_mut() {
                layer.reading.retain(|held| *held != image);
            }
        }
        for copy in self
            .layers
            .values_mut()
            .flat_map(|layer| &mut layer.copies)
            .filter(|copy| copy.pixmap == pixmap)
        {
            copy.busy = false;
        }
    }

    pub(super) fn wait(&mut self, wait: impl FnOnce(Option<BorrowedFd<'_>>) -> bool) -> bool {
        let sent = self.connection.flush().is_ok();
        // Replies read along the way may have left events behind that no longer wake the file.
        let left = self.events();
        if left.is_empty() {
            wait(Some(self.connection.stream().as_fd()));
        } else {
            self.events = left;
            wait(None);
        }
        sent
    }
}

impl Copy {
    fn free(&self, connection: &RustConnection) {
        let _ = shm::detach(connection, self.segment);
        let _ = connection.free_pixmap(self.pixmap);
    }
}

/// How long a frame stays at `refresh` frames in a thousand seconds.
pub(super) fn period(refresh: i32) -> Duration {
    Duration::from_secs_f64(1000. / f64::from(refresh.max(1)))
}

/// The GPU pictures windows of the display can show, and the GPU behind it.
fn gpu_formats(connection: &RustConnection, root: xproto::Window) -> Option<Formats> {
    connection
        .extension_information(dri3::X11_EXTENSION_NAME)
        .ok()??;
    let version = dri3::query_version(connection, 1, 2).ok()?.reply().ok()?;
    if (version.major_version, version.minor_version) < (1, 2) {
        return None;
    }
    let gpu = dri3::open(connection, root, 0).ok()?.reply().ok()?;
    let device = rustix::fs::fstat(gpu.device_fd.as_fd()).ok()?.st_rdev;
    let mut formats = Vec::new();
    for (code, depth) in [(Fourcc::Argb8888, ALPHA), (Fourcc::Xrgb8888, OPAQUE)] {
        let modifiers = dri3::get_supported_modifiers(connection, root, depth, BITS)
            .ok()?
            .reply()
            .ok()?;
        for modifier in modifiers
            .window_modifiers
            .into_iter()
            .chain(modifiers.screen_modifiers)
        {
            let format = Format {
                code,
                modifier: Modifier::from(modifier),
            };
            if !formats.contains(&format) {
                formats.push(format);
            }
        }
    }
    (!formats.is_empty()).then_some(Formats { device, formats })
}

/// The fastest screen that is on.
fn current_screen(connection: &RustConnection, root: xproto::Window) -> Option<Screen> {
    let resources = randr::get_screen_resources_current(connection, root)
        .ok()?
        .reply()
        .ok()?;
    resources
        .crtcs
        .iter()
        .filter_map(|crtc| {
            let crtc = randr::get_crtc_info(connection, *crtc, resources.config_timestamp)
                .ok()?
                .reply()
                .ok()?;
            let mode = resources.modes.iter().find(|mode| mode.id == crtc.mode)?;
            let dots = u64::from(mode.htotal) * u64::from(mode.vtotal);
            let refresh = (u64::from(mode.dot_clock) * 1000).checked_div(dots)?;
            Some(Screen {
                width: mode.width.into(),
                height: mode.height.into(),
                refresh: i32::try_from(refresh).ok().filter(|refresh| *refresh > 0)?,
            })
        })
        .max_by_key(|screen| screen.refresh)
}

/// Tracks the window's actual vblank clock across monitor changes.
#[derive(Debug, Default)]
struct PresentationClock {
    anchor: Option<(u64, u64)>,
    candidate: Option<i32>,
}

impl PresentationClock {
    /// Count vblanks, including ones skipped by slow or idle pages. Require two
    /// consistent samples so a clock discontinuity cannot change the mode.
    fn observe(&mut self, sequence: u64, micros: u64, current: i32) -> Option<i32> {
        let (start, time) = *self.anchor.get_or_insert((sequence, micros));
        if sequence == start {
            return None;
        }
        let ticks = sequence.saturating_sub(start);
        let elapsed = micros.saturating_sub(time);
        if ticks == 0 || elapsed == 0 || elapsed > 1_000_000 {
            self.anchor = Some((sequence, micros));
            self.candidate = None;
            return None;
        }
        // Average over at least twelve refreshes to suppress timestamp jitter.
        if ticks < 12 {
            return None;
        }
        self.anchor = Some((sequence, micros));
        let rate = i32::try_from(ticks.checked_mul(1_000_000_000)? / elapsed).ok()?;
        // Ignore sub-percent variation, including fractional broadcast rates.
        let tolerance = rate / 100;
        if !(10_000..=1_000_000).contains(&rate) || (rate - current).abs() <= tolerance {
            self.candidate = None;
            return None;
        }
        let prior = self.candidate.replace(rate)?;
        if (prior - rate).abs() > tolerance {
            return None;
        }
        self.candidate = None;
        Some(i32::midpoint(prior, rate))
    }
}

#[cfg(test)]
mod tests {
    use super::PresentationClock;

    #[test]
    fn follows_monitor_changes_even_when_the_page_skips_frames() {
        let mut clock = PresentationClock::default();
        let mut rate = 60_000;
        let mut changes = Vec::new();
        for (ticks, time) in [
            (0, 0),
            (4, 33_333),
            (12, 100_000),
            (24, 200_000),
            (36, 400_000),
            (48, 600_000),
        ] {
            if let Some(next) = clock.observe(ticks, time, rate) {
                changes.push(next);
                rate = next;
            }
        }
        assert_eq!(changes, [120_000, 60_000]);
    }

    #[test]
    fn ignores_clock_resets_idle_gaps_and_jitter() {
        let mut clock = PresentationClock::default();
        for (ticks, time) in [
            (50, 100),
            (62, 100_100),
            (1, 200_100),
            (13, 300_100),
            (400, 4_000_100),
            (412, 4_200_200),
            (424, 4_400_000),
        ] {
            assert_eq!(clock.observe(ticks, time, 60_000), None);
        }
    }
}
