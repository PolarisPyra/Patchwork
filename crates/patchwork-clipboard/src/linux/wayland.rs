//! The clipboard on Wayland, through the data-control protocol that clipboard managers use: it
//! needs no focused window and no input serial, so a copy always lands and a paste never waits
//! for the window. `ext-data-control-v1` is used where the compositor has it, else
//! `wlr-data-control-unstable-v1`.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::ClipboardItem;
use rustix::pipe::{PipeFlags, pipe_with};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as ext_device, ext_data_control_manager_v1 as ext_manager,
    ext_data_control_offer_v1 as ext_offer, ext_data_control_source_v1 as ext_source,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1 as wlr_device, zwlr_data_control_manager_v1 as wlr_manager,
    zwlr_data_control_offer_v1 as wlr_offer, zwlr_data_control_source_v1 as wlr_source,
};

use super::formats::{self, Selection, Target};
use super::{Inbox, Ready, Request};

/// The start of the format Patchwork adds to each of its copies, so a paste of its own copy
/// takes the item it copied, metadata and all, without a trip through the compositor.
const MARK: &str = "application/x-patchwork-clipboard;copy=";

/// Tells Patchwork's copies apart.
static COPIES: AtomicU64 = AtomicU64::new(0);

/// Serves the clipboard on the compositor the environment names until the connection ends.
pub(super) fn run(inbox: &Inbox, ready: &Ready) -> io::Result<()> {
    let connection = Connection::connect_to_env().map_err(io::Error::other)?;
    let (globals, mut queue) =
        registry_queue_init::<State>(&connection).map_err(io::Error::other)?;
    let handle = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ()).map_err(io::Error::other)?;
    let manager =
        match globals.bind::<ext_manager::ExtDataControlManagerV1, _, _>(&handle, 1..=1, ()) {
            Ok(manager) => Manager::Ext(manager),
            Err(_) => Manager::Wlr(
                globals
                    .bind::<wlr_manager::ZwlrDataControlManagerV1, _, _>(&handle, 1..=2, ())
                    .map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))?,
            ),
        };
    let primary = match &manager {
        Manager::Ext(_) => true,
        Manager::Wlr(manager) => manager.version() >= 2,
    };
    let device = manager.device(&seat, &handle);
    let mut state = State::default();
    // The selections as they are now, before the first paste asks for them.
    queue.roundtrip(&mut state).map_err(io::Error::other)?;
    ready.set(true, primary);
    let clipboard = Clipboard {
        connection,
        handle,
        manager,
        device,
        primary,
    };
    loop {
        for request in inbox.take() {
            match request {
                Request::Write(selection, item) => clipboard.write(&mut state, selection, item),
                Request::Read(selection, reply) => {
                    let _ = queue.roundtrip(&mut state);
                    clipboard.read(&state, selection, reply);
                }
                Request::Quit(done) => {
                    // Wayland keeps nothing for a client that has gone; a clipboard manager, as
                    // most desktops run, has already taken a copy.
                    let _ = done.send(());
                }
            }
        }
        queue
            .dispatch_pending(&mut state)
            .map_err(io::Error::other)?;
        if state.finished {
            return Err(io::Error::other(
                "the compositor took the clipboard device away",
            ));
        }
        if let Err(e) = clipboard.connection.flush()
            && !matches!(&e, wayland_client::backend::WaylandError::Io(e) if e.kind() == io::ErrorKind::WouldBlock)
        {
            return Err(io::Error::other(e));
        }
        wait(&queue, inbox)?;
    }
}

/// Waits for the compositor or the app, reading what the compositor sent.
fn wait(queue: &EventQueue<State>, inbox: &Inbox) -> io::Result<()> {
    let Some(guard) = queue.prepare_read() else {
        return Ok(());
    };
    let ready = super::wait_readable(&[inbox.wake_fd(), guard.connection_fd()], None)?;
    if ready[1] {
        match guard.read() {
            Ok(_) => {}
            Err(wayland_client::backend::WaylandError::Io(e))
                if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(io::Error::other(e)),
        }
    }
    Ok(())
}

struct Clipboard {
    connection: Connection,
    handle: QueueHandle<State>,
    manager: Manager,
    device: Device,
    primary: bool,
}

impl Clipboard {
    fn write(&self, state: &mut State, selection: Selection, item: ClipboardItem) {
        if selection == Selection::Primary && !self.primary {
            return;
        }
        let targets = formats::encode(&item);
        if targets.is_empty() {
            self.device.select(selection, None);
            *state.owned(selection) = None;
            return;
        }
        let mark = format!(
            "{MARK}{}.{}",
            std::process::id(),
            COPIES.fetch_add(1, Ordering::Relaxed)
        );
        let payload = Arc::new(Payload {
            mark: mark.clone(),
            selection,
            targets,
        });
        let source = self.manager.source(&self.handle, Arc::clone(&payload));
        for (name, _) in &payload.targets {
            source.offer(name.clone());
        }
        source.offer(mark.clone());
        self.device.select(selection, Some(&source));
        *state.owned(selection) = Some(Owned { mark, item });
    }

    fn read(
        &self,
        state: &State,
        selection: Selection,
        reply: futures::channel::oneshot::Sender<Option<ClipboardItem>>,
    ) {
        if selection == Selection::Primary && !self.primary {
            let _ = reply.send(None);
            return;
        }
        let current = match selection {
            Selection::Clipboard => state.clipboard.as_ref(),
            Selection::Primary => state.primary.as_ref(),
        };
        let Some((offer, offered)) = current.and_then(|id| state.offers.get(id)) else {
            let _ = reply.send(None);
            return;
        };
        let owned = match selection {
            Selection::Clipboard => &state.owned_clipboard,
            Selection::Primary => &state.owned_primary,
        };
        if let Some(owned) = owned
            && offered.contains(&owned.mark)
        {
            let _ = reply.send(Some(owned.item.clone()));
            return;
        }
        let mut names = Vec::new();
        let mut pipes = Vec::new();
        for name in formats::plan(offered, selection) {
            let Ok((read, write)) = pipe_with(PipeFlags::CLOEXEC) else {
                continue;
            };
            offer.receive(name.to_owned(), &write);
            // The sending app holds the other end now; ours closes so the pipe ends when it's done.
            drop(write);
            names.push(name.to_owned());
            pipes.push(read);
        }
        if pipes.is_empty() {
            let _ = reply.send(None);
            return;
        }
        let _ = self.connection.flush();
        // Off this thread: a paste of a copy this thread serves would otherwise wait on itself.
        let spawned = std::thread::Builder::new()
            .name("clipboard paste".into())
            .spawn(move || {
                let parts = names
                    .into_iter()
                    .zip(super::read_pipes(pipes))
                    .filter_map(|(name, body)| Some((name, body?)))
                    .collect();
                let _ = reply.send(formats::decode(parts));
            });
        if let Err(e) = spawned {
            log::warn!(error:% = e; "could not read the clipboard: {{error}}");
        }
    }
}

/// What a source answers with, kept on the source for as long as it lives.
#[derive(Debug)]
struct Payload {
    mark: String,
    selection: Selection,
    targets: Vec<Target>,
}

/// The item Patchwork put on a selection, under the mark its source offers.
struct Owned {
    mark: String,
    item: ClipboardItem,
}

#[derive(Default)]
struct State {
    /// Every offer the compositor has made that is still current, with the formats it offered.
    offers: HashMap<ObjectId, (Offer, Vec<String>)>,
    clipboard: Option<ObjectId>,
    primary: Option<ObjectId>,
    owned_clipboard: Option<Owned>,
    owned_primary: Option<Owned>,
    finished: bool,
}

impl State {
    fn owned(&mut self, selection: Selection) -> &mut Option<Owned> {
        match selection {
            Selection::Clipboard => &mut self.owned_clipboard,
            Selection::Primary => &mut self.owned_primary,
        }
    }

    fn introduce(&mut self, offer: Offer) {
        self.offers.insert(offer.id(), (offer, Vec::new()));
    }

    fn offered(&mut self, offer: &ObjectId, name: String) {
        if let Some((_, names)) = self.offers.get_mut(offer) {
            names.push(name);
        }
    }

    /// A selection now holds `offer`, or nothing; the offer it held before is let go.
    fn select(&mut self, selection: Selection, offer: Option<ObjectId>) {
        let previous = match selection {
            Selection::Clipboard => std::mem::replace(&mut self.clipboard, offer),
            Selection::Primary => std::mem::replace(&mut self.primary, offer),
        };
        if let Some(previous) = previous
            && self.clipboard.as_ref() != Some(&previous)
            && self.primary.as_ref() != Some(&previous)
            && let Some((offer, _)) = self.offers.remove(&previous)
        {
            offer.destroy();
        }
    }

    /// Another client asked for one format of a copy of Patchwork's.
    fn send(payload: &Payload, name: &str, file: OwnedFd) {
        if let Some((_, bytes)) = payload.targets.iter().find(|(offered, _)| offered == name) {
            super::send_bytes(file, Arc::clone(bytes));
        }
    }

    /// A source was replaced by a newer copy, Patchwork's or another app's.
    fn cancelled(&mut self, payload: &Payload) {
        let owned = self.owned(payload.selection);
        if owned
            .as_ref()
            .is_some_and(|owned| owned.mark == payload.mark)
        {
            *owned = None;
        }
    }
}

enum Manager {
    Ext(ext_manager::ExtDataControlManagerV1),
    Wlr(wlr_manager::ZwlrDataControlManagerV1),
}

enum Device {
    Ext(ext_device::ExtDataControlDeviceV1),
    Wlr(wlr_device::ZwlrDataControlDeviceV1),
}

enum Source {
    Ext(ext_source::ExtDataControlSourceV1),
    Wlr(wlr_source::ZwlrDataControlSourceV1),
}

enum Offer {
    Ext(ext_offer::ExtDataControlOfferV1),
    Wlr(wlr_offer::ZwlrDataControlOfferV1),
}

impl Manager {
    fn device(&self, seat: &wl_seat::WlSeat, handle: &QueueHandle<State>) -> Device {
        match self {
            Self::Ext(manager) => Device::Ext(manager.get_data_device(seat, handle, ())),
            Self::Wlr(manager) => Device::Wlr(manager.get_data_device(seat, handle, ())),
        }
    }

    fn source(&self, handle: &QueueHandle<State>, payload: Arc<Payload>) -> Source {
        match self {
            Self::Ext(manager) => Source::Ext(manager.create_data_source(handle, payload)),
            Self::Wlr(manager) => Source::Wlr(manager.create_data_source(handle, payload)),
        }
    }
}

impl Device {
    fn select(&self, selection: Selection, source: Option<&Source>) {
        match (self, selection) {
            (Self::Ext(device), Selection::Clipboard) => {
                device.set_selection(source.and_then(Source::ext));
            }
            (Self::Ext(device), Selection::Primary) => {
                device.set_primary_selection(source.and_then(Source::ext));
            }
            (Self::Wlr(device), Selection::Clipboard) => {
                device.set_selection(source.and_then(Source::wlr));
            }
            (Self::Wlr(device), Selection::Primary) => {
                device.set_primary_selection(source.and_then(Source::wlr));
            }
        }
    }
}

impl Source {
    fn offer(&self, name: String) {
        match self {
            Self::Ext(source) => source.offer(name),
            Self::Wlr(source) => source.offer(name),
        }
    }

    fn ext(&self) -> Option<&ext_source::ExtDataControlSourceV1> {
        match self {
            Self::Ext(source) => Some(source),
            Self::Wlr(_) => None,
        }
    }

    fn wlr(&self) -> Option<&wlr_source::ZwlrDataControlSourceV1> {
        match self {
            Self::Wlr(source) => Some(source),
            Self::Ext(_) => None,
        }
    }
}

impl Offer {
    fn id(&self) -> ObjectId {
        match self {
            Self::Ext(offer) => offer.id(),
            Self::Wlr(offer) => offer.id(),
        }
    }

    fn receive(&self, name: String, file: &OwnedFd) {
        match self {
            Self::Ext(offer) => offer.receive(name, file.as_fd()),
            Self::Wlr(offer) => offer.receive(name, file.as_fd()),
        }
    }

    fn destroy(&self) {
        match self {
            Self::Ext(offer) => offer.destroy(),
            Self::Wlr(offer) => offer.destroy(),
        }
    }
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

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// The same handling for both protocols, which differ only in their names.
macro_rules! data_control {
    (
        $variant:ident,
        $manager:ty,
        $device_events:ident, $device:ty,
        $source_events:ident, $source:ty,
        $offer_events:ident, $offer:ty $(,)?
    ) => {
        impl Dispatch<$manager, ()> for State {
            fn event(
                _: &mut Self,
                _: &$manager,
                _: <$manager as Proxy>::Event,
                (): &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<$device, ()> for State {
            fn event(
                state: &mut Self,
                _: &$device,
                event: $device_events::Event,
                (): &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $device_events::Event::DataOffer { id } => state.introduce(Offer::$variant(id)),
                    $device_events::Event::Selection { id } => {
                        state.select(Selection::Clipboard, id.map(|offer| offer.id()));
                    }
                    $device_events::Event::PrimarySelection { id } => {
                        state.select(Selection::Primary, id.map(|offer| offer.id()));
                    }
                    $device_events::Event::Finished => state.finished = true,
                    _ => {}
                }
            }

            event_created_child!(State, $device, [
                $device_events::EVT_DATA_OFFER_OPCODE => ($offer, ()),
            ]);
        }

        impl Dispatch<$offer, ()> for State {
            fn event(
                state: &mut Self,
                offer: &$offer,
                event: $offer_events::Event,
                (): &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offer_events::Event::Offer { mime_type } = event {
                    state.offered(&offer.id(), mime_type);
                }
            }
        }

        impl Dispatch<$source, Arc<Payload>> for State {
            fn event(
                state: &mut Self,
                source: &$source,
                event: $source_events::Event,
                payload: &Arc<Payload>,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $source_events::Event::Send { mime_type, fd } => {
                        State::send(payload, &mime_type, fd);
                    }
                    $source_events::Event::Cancelled => {
                        source.destroy();
                        state.cancelled(payload);
                    }
                    _ => {}
                }
            }
        }
    };
}

data_control!(
    Ext,
    ext_manager::ExtDataControlManagerV1,
    ext_device,
    ext_device::ExtDataControlDeviceV1,
    ext_source,
    ext_source::ExtDataControlSourceV1,
    ext_offer,
    ext_offer::ExtDataControlOfferV1,
);

data_control!(
    Wlr,
    wlr_manager::ZwlrDataControlManagerV1,
    wlr_device,
    wlr_device::ZwlrDataControlDeviceV1,
    wlr_source,
    wlr_source::ZwlrDataControlSourceV1,
    wlr_offer,
    wlr_offer::ZwlrDataControlOfferV1,
);
