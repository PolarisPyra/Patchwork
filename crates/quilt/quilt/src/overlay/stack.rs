//! The stack of dialogs open in a window, drawn by one [`DialogLayer`] view over the app.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::{collections::HashMap, rc::Rc, time::Instant};

use gpui::{
    App, Context, Entity, FocusHandle, Global, IntoElement, ParentElement as _, Render, WeakEntity,
    Window, WindowId, div,
};

use super::dialog::{Dialog, StackSlot};
use super::modal::advance_within;

/// Builds a dialog's content each time the stack draws it.
type BuildDialog = Rc<dyn Fn(Dialog, &mut Window, &mut App) -> Dialog>;

/// Where a dialog is in its motion.
#[derive(Debug, Clone, Copy)]
enum Phase {
    /// Coming in since then.
    Entering(Instant),
    /// In place.
    Open,
    /// Going out since then, from how far in it was.
    Leaving(Instant, f32),
}

/// One dialog in the stack.
struct Entry {
    build: BuildDialog,
    alert: bool,
    focus: FocusHandle,
    /// What had focus before it opened, given focus back when it closes.
    previous: Option<FocusHandle>,
    phase: Phase,
    /// How far in it was when last drawn.
    visibility: f32,
    /// Whether its first control has been given focus.
    focused_once: bool,
}

impl Entry {
    fn closing(&self) -> bool {
        matches!(self.phase, Phase::Leaving(..))
    }
}

/// The dialog layer of each window, so a window can find its own.
#[derive(Default)]
struct Layers(HashMap<WindowId, WeakEntity<DialogLayer>>);

impl Global for Layers {}

/// The dialogs open in one window, drawn over everything else in it.
///
/// Make one per window with [`DialogLayer::new`] and draw it outside the app's own views,
/// so the app's key bindings do not reach into its dialogs. [`DialogExt`] opens and closes
/// dialogs on it.
pub struct DialogLayer {
    entries: Vec<Entry>,
}

impl std::fmt::Debug for DialogLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DialogLayer")
            .field("dialogs", &self.entries.len())
            .finish()
    }
}

impl DialogLayer {
    /// The dialog layer of `window`, which dialogs opened in it are drawn by.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = window.window_handle().window_id();
        let weak = cx.weak_entity();
        cx.default_global::<Layers>().0.insert(id, weak);
        Self {
            entries: Vec::new(),
        }
    }

    /// Whether a dialog is showing, open or on its way out.
    #[must_use]
    pub fn is_showing(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Whether a dialog is open and not on its way out.
    #[must_use]
    pub fn has_open_dialog(&self) -> bool {
        self.entries.iter().any(|entry| !entry.closing())
    }

    fn open(
        &mut self,
        build: BuildDialog,
        alert: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A dialog opened while another closes gives focus back to where that one would have.
        let previous = window.focused(cx).or_else(|| {
            self.entries
                .iter()
                .rev()
                .find(|entry| entry.closing())
                .and_then(|entry| entry.previous.clone())
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.entries.push(Entry {
            build,
            alert,
            focus,
            previous,
            phase: Phase::Entering(Instant::now()),
            visibility: 0.,
            focused_once: false,
        });
        cx.notify();
    }

    /// Starts the newest open dialog on its way out, or the one with `focus`, and gives focus
    /// back: at once, or, after a key or a press closed it, once its handlers have run.
    fn close(
        &mut self,
        focus: Option<&FocusHandle>,
        restore_later: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .entries
            .iter_mut()
            .rev()
            .find(|entry| !entry.closing() && focus.is_none_or(|focus| entry.focus == *focus))
        else {
            return;
        };
        entry.phase = Phase::Leaving(Instant::now(), entry.visibility);
        let (container, previous) = (entry.focus.clone(), entry.previous.clone());
        if let Some(previous) = previous {
            if restore_later {
                // A close handler may have put focus somewhere on purpose; only focus left in
                // the closed dialog, or nowhere, goes back.
                window.defer(cx, move |window, cx| {
                    if window.focused(cx).is_none() || container.contains_focused(window, cx) {
                        window.focus(&previous, cx);
                    }
                });
            } else {
                window.focus(&previous, cx);
            }
        }
        cx.notify();
    }
}

/// Opens and closes dialogs in a window.
pub trait DialogExt {
    /// Opens a dialog that `build` fills in; `build` runs again each time it is drawn.
    ///
    /// The dialog takes focus and gives it back when it closes. Its first control is given
    /// focus unless something inside it takes focus first.
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static;

    /// Opens an alert: its title heads it, OK (and Cancel when asked) end it.
    fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static;

    /// Closes the newest open dialog without running its `on_close`.
    fn close_dialog(&mut self, cx: &mut App);

    /// Whether a dialog is open in this window, not counting one on its way out.
    fn has_active_dialog(&mut self, cx: &mut App) -> bool;
}

/// The dialog layer drawn in `window`, if one was made for it.
fn layer_of(window: &Window, cx: &App) -> Option<Entity<DialogLayer>> {
    let id = window.window_handle().window_id();
    cx.try_global::<Layers>()?.0.get(&id)?.upgrade()
}

fn open_in(window: &mut Window, cx: &mut App, build: BuildDialog, alert: bool) {
    let Some(layer) = layer_of(window, cx) else {
        log::warn!("a dialog was opened in a window with no dialog layer");
        return;
    };
    layer.update(cx, |layer, cx| layer.open(build, alert, window, cx));
}

impl DialogExt for Window {
    fn open_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    {
        open_in(self, cx, Rc::new(build), false);
    }

    fn open_alert_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    {
        open_in(self, cx, Rc::new(build), true);
    }

    fn close_dialog(&mut self, cx: &mut App) {
        if let Some(layer) = layer_of(self, cx) {
            layer.update(cx, |layer, cx| layer.close(None, false, self, cx));
        }
    }

    fn has_active_dialog(&mut self, cx: &mut App) -> bool {
        layer_of(self, cx).is_some_and(|layer| layer.read(cx).has_open_dialog())
    }
}

impl Render for DialogLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduce_motion = cx.reduce_motion();
        let now = Instant::now();
        let this = cx.weak_entity();

        // Build every dialog first: which one paints the scrim depends on all of them.
        let mut built = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let dialog = if entry.alert {
                Dialog::alert(entry.focus.clone())
            } else {
                Dialog::new(entry.focus.clone())
            };
            built.push((entry.build)(dialog, window, cx));
        }

        let mut animating = false;
        let mut gone = Vec::new();
        for (ix, (entry, dialog)) in self.entries.iter_mut().zip(&built).enumerate() {
            let entrance = dialog.entrance;
            entry.visibility = match entry.phase {
                Phase::Entering(start) => {
                    let (visibility, done) = entrance.entering(now - start, reduce_motion);
                    if done {
                        entry.phase = Phase::Open;
                    }
                    animating |= !done;
                    visibility
                }
                Phase::Open => 1.,
                Phase::Leaving(start, from) => {
                    let (visibility, done) = entrance.leaving(from, now - start, reduce_motion);
                    if done {
                        gone.push(ix);
                    }
                    animating |= !done;
                    visibility
                }
            };
        }
        for ix in gone.into_iter().rev() {
            self.entries.remove(ix);
            built.remove(ix);
        }
        if animating {
            window.request_animation_frame();
        }

        // The newest open dialog with an overlay dims the window; while all are leaving, the
        // newest of those does, so the dim fades out with it.
        let scrim = self
            .entries
            .iter()
            .zip(&built)
            .rposition(|(entry, dialog)| !entry.closing() && dialog.overlay)
            .or_else(|| {
                self.entries
                    .iter()
                    .zip(&built)
                    .rposition(|(_, dialog)| dialog.overlay)
            });
        let topmost = self.entries.iter().rposition(|entry| !entry.closing());

        if let Some(top) = topmost.map(|ix| &mut self.entries[ix]) {
            let container = top.focus.clone();
            let first = !std::mem::replace(&mut top.focused_once, true);
            window.defer(cx, move |window, cx| {
                if first && container.is_focused(window) {
                    // Into its first control, unless the opener focused one already.
                    advance_within(&container, Window::focus_next, window, cx);
                } else if window.focused(cx).is_none() {
                    container.focus(window, cx);
                }
            });
        }

        let mut depth = 0;
        let mut layer = div();
        for (ix, (entry, dialog)) in self.entries.iter().zip(built).enumerate() {
            let closing = entry.closing();
            let target = entry.focus.clone();
            let this = this.clone();
            let mut dialog = dialog;
            dialog.slot = Some(StackSlot {
                layer: ix,
                depth,
                visibility: entry.visibility,
                closing,
                paints_scrim: scrim == Some(ix),
                request_close: Rc::new(move |_, window, cx| {
                    let _ =
                        this.update(cx, |layer, cx| layer.close(Some(&target), true, window, cx));
                }),
            });
            if !closing {
                depth += 1;
            }
            layer = layer.child(dialog);
        }
        layer
    }
}
