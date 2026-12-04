//! The caret's blink: it follows gpui-kit's app-wide caret policy (`Theme::cursor_blink`), lit
//! again whenever the caret moves or the text changes, and steady when the policy says so.

// Rust guideline compliant 2026-11-28

use std::time::{Duration, Instant};

use gpui::base::input::CursorBlink;
use gpui::{App, Context, Task, Window};

use crate::editor::field::TextArea;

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
    policy: CursorBlink,
}

/// The app's caret policy, as gpui-kit's own inputs read it.
fn policy(cx: &App) -> CursorBlink {
    cx.try_global::<gpui::base::Theme>()
        .map(|theme| theme.cursor_blink)
        .unwrap_or_default()
}

/// The caret after one more tick of `policy`, `elapsed` since it was last lit: whether it shows,
/// and whether the timer goes on. Past the policy's idle timeout it stays lit and the timer ends.
pub(crate) fn tick(policy: CursorBlink, visible: bool, elapsed: Duration) -> (bool, bool) {
    if policy.is_steady() || policy.idle_timeout().is_some_and(|idle| elapsed >= idle) {
        (true, false)
    } else {
        (!visible, true)
    }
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
        let policy = policy(cx);
        if !self.focus.is_focused(window) {
            self.blink = Blink::default();
            return;
        }
        let seen = Seen {
            start: self.selected.start,
            end: self.selected.end,
            len: self.content.len(),
            policy,
        };
        if self.blink.seen == Some(seen) {
            return;
        }
        self.blink.seen = Some(seen);
        self.blink.visible = true;
        self.blink.timer = policy.interval().map(|interval| {
            let lit_at = Instant::now();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(interval).await;
                    let Ok(go_on) = this.update(cx, |this, cx| {
                        let (visible, go_on) = tick(policy, this.blink.visible, lit_at.elapsed());
                        this.blink.visible = visible;
                        cx.notify();
                        go_on
                    }) else {
                        return;
                    };
                    if !go_on {
                        return;
                    }
                }
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Duration = Duration::from_millis(500);

    #[test]
    fn steady_policy_stays_lit_and_stops() {
        assert_eq!(tick(CursorBlink::steady(), false, HALF), (true, false));
    }

    #[test]
    fn blinking_policy_alternates() {
        let blink = CursorBlink::blinking(HALF);
        assert_eq!(tick(blink, true, HALF), (false, true));
        assert_eq!(tick(blink, false, HALF * 2), (true, true));
    }

    #[test]
    fn idle_timeout_leaves_caret_lit() {
        let blink = CursorBlink::blinking(HALF).with_idle_timeout(Duration::from_secs(2));
        assert_eq!(
            tick(blink, true, Duration::from_millis(1_500)),
            (false, true)
        );
        assert_eq!(
            tick(blink, false, Duration::from_millis(2_500)),
            (true, false)
        );
    }
}
