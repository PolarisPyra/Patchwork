//! The caret's blink: it follows the appearance settings' steady-caret choice, lit again whenever
//! the caret moves or the text changes, and steady when the settings ask for it.

use std::time::Duration;

use gpui::{App, Context, Subscription, Task, Window};

use crate::editor::field::TextArea;

/// How long the caret stays on, then off, while it blinks.
const BLINK_INTERVAL: Duration = Duration::from_millis(500);

/// Whether the caret shows right now, and the timer that turns it on and off.
#[derive(Default)]
pub(crate) struct Blink {
    visible: bool,
    /// What the caret last blinked for: the selection, the text length and the policy.
    seen: Option<Seen>,
    timer: Option<Task<()>>,
    activation: Option<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    start: usize,
    end: usize,
    len: usize,
    interval: Option<Duration>,
}

/// The app's caret policy, read from the appearance settings last applied: how often the caret
/// blinks, or `None` when the settings keep it steady.
fn policy(cx: &App) -> Option<Duration> {
    (!quilt_swatch::applied(cx).steady_cursor).then_some(BLINK_INTERVAL)
}

impl std::fmt::Debug for Blink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Blink")
            .field("visible", &self.visible)
            .field("blinking", &self.timer.is_some())
            .finish_non_exhaustive()
    }
}

impl Blink {
    /// Whether the caret is drawn this frame.
    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    fn stop(&mut self) {
        self.visible = false;
        self.seen = None;
        self.timer = None;
    }
}

impl TextArea {
    /// Keeps the blink in step with focus, window activity, the caret and the policy. Called as
    /// the field renders: a moved caret or an edit lights it and restarts the timer; losing focus
    /// or deactivating the window stops it.
    pub(crate) fn follow_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blink.activation.is_none() {
            self.blink.activation =
                Some(cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active() {
                        this.blink.stop();
                    }
                    this.notify(cx);
                }));
        }
        let interval = policy(cx);
        if !self.focus.is_focused(window) || !window.is_window_active() {
            self.blink.stop();
            return;
        }
        let seen = Seen {
            start: self.selected.start,
            end: self.selected.end,
            len: self.content.len(),
            interval,
        };
        if self.blink.seen == Some(seen) {
            return;
        }
        self.blink.seen = Some(seen);
        self.blink.visible = true;
        self.blink.timer = interval.map(|interval| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(interval).await;
                    if this
                        .update(cx, |this, cx| {
                            this.blink.visible = !this.blink.visible;
                            // Intentionally omit `this.notify(cx)`: pure caret-blink ticks must
                            // not advance `state_rev` or wake parent observers like `Composer`.
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            })
        });
    }
}
