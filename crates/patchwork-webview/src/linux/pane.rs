//! A place in Patchwork's window for a page, on Linux.
//!
//! On Wayland the pane is a subsurface of the window's surface, and on X11 a child window of
//! Patchwork's window. The page's display draws on it, and the window system puts it on the
//! screen at the display's pace, so the window is not drawn again for it. The pane lets the mouse
//! through to Patchwork's window, which passes it on to the page.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::io;
use std::num::NonZeroU32;
use std::ptr::NonNull;

use raw_window_handle::{HasWindowHandle, RawWindowHandle, WaylandWindowHandle, XcbWindowHandle};
use wayland_backend::client::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_compositor, wl_region, wl_registry, wl_subcompositor, wl_subsurface, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, delegate_noop};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use super::{SYSTEM, System, Target};

/// A surface in Patchwork's window that shows a page.
#[derive(Debug)]
pub struct Pane(Kind);

#[derive(Debug)]
enum Kind {
    Wayland(WaylandPane),
    X11(X11Pane),
}

impl Pane {
    /// Makes a hidden pane in `parent`, which must be a window of this thread.
    ///
    /// # Errors
    ///
    /// Returns an error when [`connect`](super::connect) has not run, `parent` is not a window on
    /// the system it connected to, or the system cannot make the pane.
    pub fn new(parent: &impl HasWindowHandle) -> io::Result<Self> {
        let handle = parent.window_handle().map_err(io::Error::other)?.as_raw();
        let system = SYSTEM
            .get()
            .ok_or_else(|| io::Error::other("pages cannot be shown on this system"))?;
        match (system, handle) {
            (System::Wayland(backend), RawWindowHandle::Wayland(parent)) => {
                Ok(Self(Kind::Wayland(WaylandPane::new(
                    Connection::from_backend(backend.clone()),
                    parent.surface,
                )?)))
            }
            (System::X11, RawWindowHandle::Xcb(parent)) => {
                Ok(Self(Kind::X11(X11Pane::new(parent.window.get())?)))
            }
            (System::X11, RawWindowHandle::Xlib(parent)) => {
                // X11 names a window with 32 bits, whatever Xlib keeps it in.
                let window = u32::try_from(parent.window).map_err(io::Error::other)?;
                Ok(Self(Kind::X11(X11Pane::new(window)?)))
            }
            _ => Err(io::Error::other(
                "the window is not on the system pages are shown on",
            )),
        }
    }

    /// The surface a page is drawn on.
    ///
    /// # Errors
    ///
    /// Returns an error when the surface has no handle the page's display takes.
    pub fn target(&self) -> io::Result<Target> {
        let handle = match &self.0 {
            Kind::Wayland(pane) => NonNull::new(pane.surface.id().as_ptr().cast())
                .map(|surface| RawWindowHandle::Wayland(WaylandWindowHandle::new(surface))),
            Kind::X11(pane) => NonZeroU32::new(pane.window).map(|window| {
                let mut handle = XcbWindowHandle::new(window);
                handle.visual_id = NonZeroU32::new(pane.visual);
                RawWindowHandle::Xcb(handle)
            }),
        };
        handle
            .map(Target)
            .ok_or_else(|| io::Error::other("the pane has no surface"))
    }

    /// Puts the pane at `x`, `y` in device pixels of the window, `width` by `height`, on a
    /// display of `scale` device pixels to a logical one.
    pub fn place(&self, x: i32, y: i32, width: i32, height: i32, scale: f32) {
        match &self.0 {
            Kind::Wayland(pane) => pane.place(Place::logical(x, y, width, height, scale)),
            Kind::X11(pane) => pane.place(x, y, width, height),
        }
    }

    /// Shows or hides the pane.
    pub fn set_visible(&self, visible: bool) {
        match &self.0 {
            Kind::Wayland(pane) => pane.set_visible(visible),
            Kind::X11(pane) => pane.set_visible(visible),
        }
    }
}

/// Where a pane is, in logical pixels of the window's surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Place {
    #[expect(clippy::cast_possible_truncation, reason = "places inside a window")]
    fn logical(x: i32, y: i32, width: i32, height: i32, scale: f32) -> Self {
        let scale = f64::from(scale).max(f64::EPSILON);
        let logical = |device: i32| (f64::from(device) / scale).round() as i32;
        Self {
            x: logical(x),
            y: logical(y),
            width: logical(width).max(1),
            height: logical(height).max(1),
        }
    }
}

/// A subsurface of the window's surface, made on the window's own Wayland connection.
#[derive(Debug)]
struct WaylandPane {
    connection: Connection,
    /// Holds the events of the pane's objects, which nothing here needs.
    queue: RefCell<EventQueue<Ignore>>,
    handle: QueueHandle<Ignore>,
    subcompositor: wl_subcompositor::WlSubcompositor,
    parent: wl_surface::WlSurface,
    surface: wl_surface::WlSurface,
    viewport: wp_viewport::WpViewport,
    /// What puts the surface in the window, while the pane is shown.
    child: RefCell<Option<wl_subsurface::WlSubsurface>>,
    at: Cell<Option<Place>>,
}

/// Events of the pane's objects, which are all let go.
#[derive(Debug)]
struct Ignore;

impl WaylandPane {
    fn new(connection: Connection, parent: NonNull<std::ffi::c_void>) -> io::Result<Self> {
        let (globals, mut queue) =
            registry_queue_init::<Ignore>(&connection).map_err(io::Error::other)?;
        let handle = queue.handle();
        let compositor: wl_compositor::WlCompositor =
            globals.bind(&handle, 4..=6, ()).map_err(io::Error::other)?;
        let subcompositor: wl_subcompositor::WlSubcompositor =
            globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?;
        let viewporter: wp_viewporter::WpViewporter =
            globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?;
        #[expect(unsafe_code, reason = "the surface comes from another library")]
        // SAFETY: the window gave its own live surface, of this very connection, and keeps it
        // for as long as the window lives, which the pane does not outlive.
        let id = unsafe {
            ObjectId::from_ptr(wl_surface::WlSurface::interface(), parent.as_ptr().cast())
        }
        .map_err(io::Error::other)?;
        let parent = wl_surface::WlSurface::from_id(&connection, id).map_err(io::Error::other)?;
        let surface = compositor.create_surface(&handle, ());
        let viewport = viewporter.get_viewport(&surface, &handle, ());
        // The mouse belongs to Patchwork's window, which passes it on.
        let nowhere = compositor.create_region(&handle, ());
        surface.set_input_region(Some(&nowhere));
        nowhere.destroy();
        surface.commit();
        queue
            .dispatch_pending(&mut Ignore)
            .map_err(io::Error::other)?;
        viewporter.destroy();
        Ok(Self {
            connection,
            queue: RefCell::new(queue),
            handle,
            subcompositor,
            parent,
            surface,
            viewport,
            child: RefCell::new(None),
            at: Cell::new(None),
        })
    }

    fn place(&self, at: Place) {
        if self.at.replace(Some(at)) == Some(at) {
            return;
        }
        // The size takes effect with the page's next frame, which its new room brings.
        self.viewport.set_destination(at.width, at.height);
        // The place takes effect with the window's next frame, the one this is placed for.
        if let Some(child) = &*self.child.borrow() {
            child.set_position(at.x, at.y);
        }
        self.settle();
    }

    fn set_visible(&self, visible: bool) {
        let mut child = self.child.borrow_mut();
        match (visible, child.is_some()) {
            (true, false) => {
                let new = self.subcompositor.get_subsurface(
                    &self.surface,
                    &self.parent,
                    &self.handle,
                    (),
                );
                // The page's frames go to the screen as they come, not with the window's.
                new.set_desync();
                if let Some(at) = self.at.get() {
                    new.set_position(at.x, at.y);
                }
                *child = Some(new);
            }
            (false, true) => {
                // Without its role the surface leaves the screen, and keeps the page's picture
                // for when it is shown again.
                if let Some(old) = child.take() {
                    old.destroy();
                }
            }
            _ => return,
        }
        drop(child);
        self.settle();
    }

    /// Sends what was asked for and lets go of the events that came for the pane.
    fn settle(&self) {
        let _ = self.connection.flush();
        if let Ok(mut queue) = self.queue.try_borrow_mut() {
            let _ = queue.dispatch_pending(&mut Ignore);
        }
    }
}

impl Drop for WaylandPane {
    fn drop(&mut self) {
        if let Some(child) = self.child.get_mut().take() {
            child.destroy();
        }
        self.viewport.destroy();
        self.surface.destroy();
        self.subcompositor.destroy();
        let _ = self.connection.flush();
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Ignore {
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

delegate_noop!(Ignore: wl_compositor::WlCompositor);
delegate_noop!(Ignore: wl_subcompositor::WlSubcompositor);
delegate_noop!(Ignore: wl_subsurface::WlSubsurface);
delegate_noop!(Ignore: wl_region::WlRegion);
delegate_noop!(Ignore: wp_viewporter::WpViewporter);
delegate_noop!(Ignore: wp_viewport::WpViewport);
delegate_noop!(Ignore: ignore wl_surface::WlSurface);

/// A child window of Patchwork's, made on a connection of the pane's own.
#[derive(Debug)]
struct X11Pane {
    connection: RustConnection,
    window: xproto::Window,
    visual: xproto::Visualid,
    at: Cell<Option<(i32, i32, i32, i32)>>,
}

impl X11Pane {
    fn new(parent: xproto::Window) -> io::Result<Self> {
        let (connection, _) = x11rb::connect(None).map_err(io::Error::other)?;
        let depth = connection
            .get_geometry(parent)
            .map_err(io::Error::other)?
            .reply()
            .map_err(io::Error::other)?
            .depth;
        let visual = connection
            .get_window_attributes(parent)
            .map_err(io::Error::other)?
            .reply()
            .map_err(io::Error::other)?
            .visual;
        let window = connection.generate_id().map_err(io::Error::other)?;
        // Without a mask of its own the window lets the mouse through to its parent, and without
        // a background the window system leaves what is there until the page draws.
        connection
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
            .map_err(io::Error::other)?;
        // The page's display uses the window on a connection of its own, so it has to be made by
        // the time this returns.
        connection
            .get_input_focus()
            .map_err(io::Error::other)?
            .reply()
            .map_err(io::Error::other)?;
        Ok(Self {
            connection,
            window,
            visual,
            at: Cell::new(None),
        })
    }

    fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        let at = (x, y, width.max(1), height.max(1));
        if self.at.replace(Some(at)) == Some(at) {
            return;
        }
        let _ = self.connection.configure_window(
            self.window,
            &xproto::ConfigureWindowAux::new()
                .x(at.0)
                .y(at.1)
                .width(at.2.unsigned_abs())
                .height(at.3.unsigned_abs()),
        );
        let _ = self.connection.flush();
    }

    fn set_visible(&self, visible: bool) {
        let _ = if visible {
            self.connection.map_window(self.window)
        } else {
            self.connection.unmap_window(self.window)
        };
        let _ = self.connection.flush();
    }
}

impl Drop for X11Pane {
    fn drop(&mut self) {
        let _ = self.connection.destroy_window(self.window);
        let _ = self.connection.flush();
    }
}
