//! The caret's blink: it follows the appearance settings' steady-caret choice, lit again whenever
//! the caret moves or the text changes, and steady when the settings ask for it.

use std::time::Duration;

use gpui::{App, Context, Task, Window};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    start: usize,
    end: usize,
    len: usize,
    interval: Option<Duration>,
}

/// How often the caret blinks, or `None` when the settings keep it steady.
pub(crate) fn interval(steady: bool) -> Option<Duration> {
    (!steady).then_some(BLINK_INTERVAL)
}

/// The app's caret policy, read from the appearance settings last applied.
fn policy(cx: &App) -> Option<Duration> {
    interval(quilt_swatch::applied(cx).steady_cursor)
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
}

impl TextArea {
    /// Keeps the blink in step with focus, the caret and the policy. Called as the field renders:
    /// a moved caret or an edit lights it and restarts the timer; losing focus stops it.
    pub(crate) fn follow_blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        let interval = policy(cx);
        if !self.focus.is_focused(window) {
            self.blink = Blink::default();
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
