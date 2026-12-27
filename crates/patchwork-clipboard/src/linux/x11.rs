//! The clipboard on X11, as ICCCM describes it: Patchwork owns a selection from a window of its
//! own and answers other clients' requests for it, large ones in increments, and reads another
//! owner's selection through the same window, so neither waits on the app's windows or blocks them.

use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::os::fd::AsFd as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::ClipboardItem;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, PropertyNotifyEvent, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent,
    SelectionRequestEvent, Timestamp, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

use super::formats::{self, Selection};
use super::{IDLE, Inbox, MOST, Ready, Request, SEND_IDLE};

type Fallible<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// How long a clipboard manager may take to copy what Patchwork owns when the app quits.
const HANDOVER: Duration = Duration::from_secs(1);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        SAVE_TARGETS,
        TARGETS,
        MULTIPLE,
        TIMESTAMP,
        INCR,
        ATOM_PAIR,
        UTF8_STRING,
        TEXT,
        TRANSFER: b"_PATCHWORK_CLIPBOARD",
        NOW: b"_PATCHWORK_CLIPBOARD_TIME",
    }
}

/// Serves the clipboard on the display the environment names until the connection ends.
pub(super) fn run(inbox: &Inbox, ready: &Ready) -> io::Result<()> {
    serve(inbox, ready).map_err(io::Error::other)
}

fn serve(inbox: &Inbox, ready: &Ready) -> Fallible<()> {
    let (connection, screen) = RustConnection::connect(None)?;
    let root = connection
        .setup()
        .roots
        .get(screen)
        .ok_or("the display has no such screen")?
        .root;
    let window = connection.generate_id()?;
    connection.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    let atoms = Atoms::new(&connection)?.reply()?;
    // Small enough for any server to take in one request, large enough that a picture goes in a
    // few dozen.
    let chunk = connection
        .maximum_request_bytes()
        .saturating_sub(1024)
        .clamp(4096, 1 << 20);
    let mut clipboard = X11 {
        connection,
        window,
        atoms,
        chunk,
        interned: HashMap::new(),
        names: HashMap::new(),
        clipboard: None,
        primary: None,
        sends: Vec::new(),
    };
    clipboard.connection.flush()?;
    ready.set(true, true);
    loop {
        for request in inbox.take() {
            match request {
                Request::Write(selection, item) => clipboard.write(selection, &item)?,
                Request::Read(selection, reply) => {
                    let item = clipboard.read(selection)?;
                    let _ = reply.send(item);
                }
                Request::Quit(done) => {
                    clipboard.hand_over()?;
                    let _ = done.send(());
                }
            }
        }
        while let Some(event) = clipboard.connection.poll_for_event()? {
            clipboard.event(&event)?;
        }
        clipboard.connection.flush()?;
        // A send whose reader stopped is dropped after a while, so the wait wakes to check.
        let due = (!clipboard.sends.is_empty()).then_some(SEND_IDLE);
        super::wait_readable(
            &[inbox.wake_fd(), clipboard.connection.stream().as_fd()],
            due,
        )?;
        clipboard
            .sends
            .retain(|send| send.heard.elapsed() < SEND_IDLE);
    }
}

struct X11 {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
    /// The most bytes sent in one property; more go in increments.
    chunk: usize,
    /// Atoms for format names, so each is interned once.
    interned: HashMap<String, Atom>,
    /// Format names for atoms, so each is looked up once.
    names: HashMap<Atom, String>,
    clipboard: Option<Owned>,
    primary: Option<Owned>,
    /// Sends in increments under way.
    sends: Vec<Outgoing>,
}

/// What Patchwork put on a selection.
struct Owned {
    /// When it took the selection, which requests from before then don't get.
    time: Timestamp,
    item: ClipboardItem,
    targets: Arc<[Target]>,
}

/// A format Patchwork offers, the type its bytes are sent as, and the bytes.
struct Target {
    atom: Atom,
    kind: Atom,
    bytes: Arc<[u8]>,
}

/// A send too large for one property, written a chunk at a time as the reader takes each.
struct Outgoing {
    requestor: Window,
    property: Atom,
    kind: Atom,
    bytes: Arc<[u8]>,
    sent: usize,
    heard: Instant,
}

impl X11 {
    fn selection_atom(&self, selection: Selection) -> Atom {
        match selection {
            Selection::Clipboard => self.atoms.CLIPBOARD,
            Selection::Primary => AtomEnum::PRIMARY.into(),
        }
    }

    fn selection_of(&self, atom: Atom) -> Option<Selection> {
        if atom == self.atoms.CLIPBOARD {
            Some(Selection::Clipboard)
        } else if atom == u32::from(AtomEnum::PRIMARY) {
            Some(Selection::Primary)
        } else {
            None
        }
    }

    fn owned(&mut self, selection: Selection) -> &mut Option<Owned> {
        match selection {
            Selection::Clipboard => &mut self.clipboard,
            Selection::Primary => &mut self.primary,
        }
    }

    fn event(&mut self, event: &Event) -> Fallible<()> {
        match event {
            Event::SelectionRequest(request) => self.answer(request)?,
            Event::SelectionClear(clear) if clear.owner == self.window => {
                if let Some(selection) = self.selection_of(clear.selection) {
                    *self.owned(selection) = None;
                }
            }
            Event::PropertyNotify(notify) if notify.state == Property::DELETE => {
                self.send_next(notify)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Waits up to `due` for an event `wanted` picks, handling every other event meanwhile, so
    /// clients asking for what Patchwork owns are answered while it waits on one.
    fn wait_for(
        &mut self,
        due: Duration,
        wanted: impl Fn(&Event) -> bool,
    ) -> Fallible<Option<Event>> {
        let start = Instant::now();
        loop {
            while let Some(event) = self.connection.poll_for_event()? {
                if wanted(&event) {
                    return Ok(Some(event));
                }
                self.event(&event)?;
            }
            self.connection.flush()?;
            let Some(left) = due.checked_sub(start.elapsed()) else {
                return Ok(None);
            };
            super::wait_readable(&[self.connection.stream().as_fd()], Some(left))?;
        }
    }

    /// The server's time now, read from the change of a property, as ICCCM asks owners to use
    /// instead of `CurrentTime`.
    fn now(&mut self) -> Fallible<Timestamp> {
        let (window, property) = (self.window, self.atoms.NOW);
        self.connection.change_property8(
            PropMode::APPEND,
            window,
            property,
            AtomEnum::INTEGER,
            &[],
        )?;
        self.connection.flush()?;
        let changed = self.wait_for(IDLE, |event| {
            matches!(event, Event::PropertyNotify(notify) if notify.window == window && notify.atom == property)
        })?;
        Ok(match changed {
            Some(Event::PropertyNotify(notify)) => notify.time,
            _ => CURRENT_TIME,
        })
    }

    /// Atoms for `names`, interning in one round the ones not seen before.
    fn intern(&mut self, names: &[&str]) -> Fallible<Vec<Atom>> {
        let mut cookies = Vec::new();
        for name in names {
            if !self.interned.contains_key(*name) {
                cookies.push((*name, self.connection.intern_atom(false, name.as_bytes())?));
            }
        }
        for (name, cookie) in cookies {
            let atom = cookie.reply()?.atom;
            self.interned.insert(name.to_owned(), atom);
            self.names.insert(atom, name.to_owned());
        }
        Ok(names
            .iter()
            .map(|name| self.interned.get(*name).copied().unwrap_or(NONE))
            .collect())
    }

    /// Names for `atoms`, looking up in one round the ones not seen before.
    fn name(&mut self, atoms: &[Atom]) -> Fallible<Vec<String>> {
        let mut cookies = Vec::new();
        for &atom in atoms {
            if atom != NONE && !self.names.contains_key(&atom) {
                cookies.push((atom, self.connection.get_atom_name(atom)?));
            }
        }
        for (atom, cookie) in cookies {
            // An atom the server no longer knows names nothing worth reading.
            if let Ok(reply) = cookie.reply() {
                let name = String::from_utf8_lossy(&reply.name).into_owned();
                self.interned.insert(name.clone(), atom);
                self.names.insert(atom, name);
            }
        }
        Ok(atoms
            .iter()
            .map(|atom| self.names.get(atom).cloned().unwrap_or_default())
            .collect())
    }

    fn write(&mut self, selection: Selection, item: &ClipboardItem) -> Fallible<()> {
        let selection_atom = self.selection_atom(selection);
        let encoded = formats::encode(item);
        if encoded.is_empty() {
            if self.owned(selection).take().is_some() {
                self.connection
                    .set_selection_owner(NONE, selection_atom, CURRENT_TIME)?;
            }
            return Ok(());
        }
        let names: Vec<&str> = encoded.iter().map(|(name, _)| name.as_str()).collect();
        let atoms = self.intern(&names)?;
        let targets: Arc<[Target]> = encoded
            .iter()
            .zip(atoms)
            .map(|((name, bytes), atom)| Target {
                atom,
                // `TEXT` lets the owner pick the encoding; Patchwork's is UTF-8.
                kind: if name == formats::TEXT {
                    self.atoms.UTF8_STRING
                } else {
                    atom
                },
                bytes: Arc::clone(bytes),
            })
            .collect();
        let time = self.now()?;
        self.connection
            .set_selection_owner(self.window, selection_atom, time)?;
        let owner = self
            .connection
            .get_selection_owner(selection_atom)?
            .reply()?
            .owner;
        *self.owned(selection) = if owner == self.window {
            Some(Owned {
                time,
                item: item.clone(),
                targets,
            })
        } else {
            log::warn!("another app kept the clipboard when Patchwork copied");
            None
        };
        Ok(())
    }

    /// Answers another client's request for a selection Patchwork owns.
    fn answer(&mut self, request: &SelectionRequestEvent) -> Fallible<()> {
        // Clients from before ICCCM name no property; the target's name stands in for it.
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let owned = self
            .selection_of(request.selection)
            .and_then(|selection| self.owned(selection).as_ref())
            .filter(|owned| request.time == CURRENT_TIME || request.time >= owned.time)
            .map(|owned| (owned.time, Arc::clone(&owned.targets)));
        let answered = match owned {
            Some((time, targets)) if request.target == self.atoms.MULTIPLE => {
                self.answer_each(request.requestor, property, time, &targets)?
            }
            Some((time, targets)) => {
                self.answer_one(request.requestor, request.target, property, time, &targets)?
            }
            None => false,
        };
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if answered { property } else { NONE },
        };
        self.connection
            .send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
        Ok(())
    }

    /// Answers a `MULTIPLE` request: each pair of target and property in `property`, with the
    /// property of each one that can't be given set to `None`.
    fn answer_each(
        &mut self,
        requestor: Window,
        property: Atom,
        time: Timestamp,
        targets: &[Target],
    ) -> Fallible<bool> {
        let reply = self
            .connection
            .get_property(false, requestor, property, AtomEnum::ANY, 0, u32::MAX / 4)?
            .reply()?;
        let Some(values) = reply.value32() else {
            return Ok(false);
        };
        let mut pairs: Vec<u32> = values.collect();
        for pair in pairs.as_chunks_mut::<2>().0 {
            if !self.answer_one(requestor, pair[0], pair[1], time, targets)? {
                pair[1] = NONE;
            }
        }
        self.connection.change_property32(
            PropMode::REPLACE,
            requestor,
            property,
            self.atoms.ATOM_PAIR,
            &pairs,
        )?;
        Ok(true)
    }

    /// Puts one target of what Patchwork owns in the requestor's property. False when Patchwork
    /// doesn't have it.
    fn answer_one(
        &mut self,
        requestor: Window,
        target: Atom,
        property: Atom,
        time: Timestamp,
        targets: &[Target],
    ) -> Fallible<bool> {
        if target == self.atoms.TARGETS {
            let mut list = vec![
                self.atoms.TARGETS,
                self.atoms.TIMESTAMP,
                self.atoms.MULTIPLE,
            ];
            list.extend(targets.iter().map(|target| target.atom));
            self.connection.change_property32(
                PropMode::REPLACE,
                requestor,
                property,
                AtomEnum::ATOM,
                &list,
            )?;
            return Ok(true);
        }
        if target == self.atoms.TIMESTAMP {
            self.connection.change_property32(
                PropMode::REPLACE,
                requestor,
                property,
                AtomEnum::INTEGER,
                &[time],
            )?;
            return Ok(true);
        }
        let Some(found) = targets.iter().find(|offered| offered.atom == target) else {
            return Ok(false);
        };
        if found.bytes.len() <= self.chunk {
            self.connection.change_property8(
                PropMode::REPLACE,
                requestor,
                property,
                found.kind,
                &found.bytes,
            )?;
            return Ok(true);
        }
        // Too large for one property: the requestor deletes the property each time it has read
        // it, and each deletion brings the next chunk.
        let Ok(size) = u32::try_from(found.bytes.len()) else {
            return Ok(false);
        };
        self.connection.change_window_attributes(
            requestor,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        self.connection.change_property32(
            PropMode::REPLACE,
            requestor,
            property,
            self.atoms.INCR,
            &[size],
        )?;
        self.sends
            .retain(|send| !(send.requestor == requestor && send.property == property));
        self.sends.push(Outgoing {
            requestor,
            property,
            kind: found.kind,
            bytes: Arc::clone(&found.bytes),
            sent: 0,
            heard: Instant::now(),
        });
        Ok(true)
    }

    /// A requestor took the last chunk of a send in increments: the next one, or the empty one
    /// that ends it.
    fn send_next(&mut self, notify: &PropertyNotifyEvent) -> Fallible<()> {
        let Some(index) = self
            .sends
            .iter()
            .position(|send| send.requestor == notify.window && send.property == notify.atom)
        else {
            return Ok(());
        };
        let send = &mut self.sends[index];
        let end = (send.sent + self.chunk).min(send.bytes.len());
        self.connection.change_property8(
            PropMode::APPEND,
            send.requestor,
            send.property,
            send.kind,
            &send.bytes[send.sent..end],
        )?;
        if send.sent == end {
            let send = self.sends.swap_remove(index);
            if !self
                .sends
                .iter()
                .any(|other| other.requestor == send.requestor)
            {
                self.connection.change_window_attributes(
                    send.requestor,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
                )?;
            }
        } else {
            send.sent = end;
            send.heard = Instant::now();
        }
        Ok(())
    }

    fn read(&mut self, selection: Selection) -> Fallible<Option<ClipboardItem>> {
        let selection_atom = self.selection_atom(selection);
        let owner = self
            .connection
            .get_selection_owner(selection_atom)?
            .reply()?
            .owner;
        if owner == NONE {
            return Ok(None);
        }
        if owner == self.window {
            return Ok(self
                .owned(selection)
                .as_ref()
                .map(|owned| owned.item.clone()));
        }
        let targets = self.convert(selection_atom, self.atoms.TARGETS)?;
        let offered: Vec<Atom> = targets
            .filter(|(kind, _)| *kind == u32::from(AtomEnum::ATOM) || *kind == self.atoms.TARGETS)
            .map(|(_, bytes)| {
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|atom| u32::from_ne_bytes(*atom))
                    .collect()
            })
            .unwrap_or_default();
        if offered.is_empty() {
            // An owner that can't list its formats is asked for text, the one most have.
            for target in [self.atoms.UTF8_STRING, u32::from(AtomEnum::STRING)] {
                if let Some(part) = self.fetch(selection_atom, target, formats::UTF8_STRING)? {
                    return Ok(formats::decode(vec![part]));
                }
            }
            return Ok(None);
        }
        let names = self.name(&offered)?;
        let plan: Vec<(Atom, String)> = formats::plan(&names, selection)
            .into_iter()
            .filter_map(|name| {
                let at = names.iter().position(|offered| offered == name)?;
                Some((offered[at], name.to_owned()))
            })
            .collect();
        let mut parts = Vec::new();
        for (target, name) in plan {
            if let Some(part) = self.fetch(selection_atom, target, &name)? {
                parts.push(part);
            }
        }
        Ok(formats::decode(parts))
    }

    /// One format of another owner's selection, named for decoding by the type it came as when
    /// that says Latin-1.
    fn fetch(
        &mut self,
        selection: Atom,
        target: Atom,
        name: &str,
    ) -> Fallible<Option<(String, Vec<u8>)>> {
        Ok(self.convert(selection, target)?.map(|(kind, bytes)| {
            let name = if kind == u32::from(AtomEnum::STRING) {
                formats::STRING
            } else {
                name
            };
            (name.to_owned(), bytes)
        }))
    }

    /// Asks the owner of `selection` for `target` and reads the answer, in increments when it
    /// sends it so. `None` when the owner refuses, goes quiet for [`IDLE`], or sends more than
    /// [`MOST`].
    fn convert(&mut self, selection: Atom, target: Atom) -> Fallible<Option<(Atom, Vec<u8>)>> {
        let (window, property) = (self.window, self.atoms.TRANSFER);
        let most = u32::try_from(MOST / 4).unwrap_or(u32::MAX);
        self.connection.delete_property(window, property)?;
        self.connection
            .convert_selection(window, selection, target, property, CURRENT_TIME)?;
        self.connection.flush()?;
        let notified = self.wait_for(IDLE, |event| {
            matches!(
                event,
                Event::SelectionNotify(notify)
                    if notify.requestor == window
                        && notify.selection == selection
                        && notify.target == target
            )
        })?;
        let Some(Event::SelectionNotify(notify)) = notified else {
            return Ok(None);
        };
        if notify.property == NONE {
            return Ok(None);
        }
        // Read and deleted in one request; for an answer in increments the deletion asks for the
        // first chunk.
        let reply = self
            .connection
            .get_property(true, window, property, AtomEnum::ANY, 0, most)?
            .reply()?;
        if reply.bytes_after > 0 {
            return Ok(None);
        }
        if reply.type_ != self.atoms.INCR {
            return Ok(Some((reply.type_, reply.value)));
        }
        self.connection.flush()?;
        let mut body = Vec::new();
        loop {
            let changed = self.wait_for(IDLE, |event| {
                matches!(event, Event::PropertyNotify(notify) if notify.window == window && notify.atom == property && notify.state == Property::NEW_VALUE)
            })?;
            if changed.is_none() {
                return Ok(None);
            }
            let chunk = self
                .connection
                .get_property(true, window, property, AtomEnum::ANY, 0, most)?
                .reply()?;
            if chunk.value.is_empty() {
                return Ok(Some((chunk.type_, body)));
            }
            if body.len() + chunk.value.len() > MOST {
                return Ok(None);
            }
            body.extend_from_slice(&chunk.value);
            self.connection.flush()?;
        }
    }

    /// Asks the clipboard manager, if one runs, to keep a copy of what Patchwork owns on the
    /// clipboard, and answers its requests until it has.
    fn hand_over(&mut self) -> Fallible<()> {
        if self.clipboard.is_none() {
            return Ok(());
        }
        let manager = self.atoms.CLIPBOARD_MANAGER;
        let keeper = self.connection.get_selection_owner(manager)?;
        let owner = self.connection.get_selection_owner(self.atoms.CLIPBOARD)?;
        if keeper.reply()?.owner == NONE || owner.reply()?.owner != self.window {
            return Ok(());
        }
        let window = self.window;
        self.connection.convert_selection(
            window,
            manager,
            self.atoms.SAVE_TARGETS,
            NONE,
            CURRENT_TIME,
        )?;
        self.connection.flush()?;
        self.wait_for(HANDOVER, |event| {
            matches!(event, Event::SelectionNotify(notify) if notify.requestor == window && notify.selection == manager)
        })?;
        Ok(())
    }
}
