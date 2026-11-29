//! The notice that asks before resuming the replies the last session cut off.
//!
//! Shown when Settings says a launch asks first, as a gpui-kit notification in the window's
//! corner: Resume carries the replies on; its close button, or Escape in the window, leaves them.

// Rust guideline compliant 2026-11-28

use std::rc::Rc;

use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::notification::Notification;
use gpui::{App, Window};

/// The id the notice goes by, so the window can take it down and a second one replaces the first.
#[derive(Debug)]
pub struct InterruptedNotice;

/// The notice for `waiting` interrupted replies. `resume` carries them on; `closed` runs once it
/// is gone, whether resumed or dismissed.
pub fn notice(
    waiting: usize,
    resume: impl Fn(&mut Window, &mut App) + 'static,
    closed: impl Fn(&mut Window, &mut App) + 'static,
) -> Notification {
    let resume = Rc::new(resume);
    Notification::new()
        .id::<InterruptedNotice>()
        .message(label(waiting))
        .action(move |_, _, cx| {
            let resume = Rc::clone(&resume);
            patchwork_design_theme::button("resume-interrupted")
                .primary()
                .small()
                .label("Resume")
                .accessibility_label("Resume the interrupted replies")
                .on_click(cx.listener(move |note, _, window, cx| {
                    resume(window, cx);
                    note.dismiss(window, cx);
                }))
        })
        .on_close(closed)
}

/// What the notice says.
fn label(waiting: usize) -> String {
    match waiting {
        1 => "1 reply was interrupted".to_string(),
        n => format!("{n} replies were interrupted"),
    }
}

#[cfg(test)]
mod tests {
    use super::label;

    #[test]
    fn one_reply_is_counted_in_the_singular() {
        assert_eq!(label(1), "1 reply was interrupted");
        assert_eq!(label(3), "3 replies were interrupted");
    }
}
