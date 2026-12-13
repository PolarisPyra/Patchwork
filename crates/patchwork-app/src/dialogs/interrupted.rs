//! The notice that asks before resuming the replies the last session cut off.
//!
//! Shown when Settings says a launch asks first, as a gpui-kit notification in the window's
//! corner: Resume carries the replies on; its close button, or Escape in the window, leaves them.

use std::rc::Rc;

use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::{App, Window};
use patchwork_ui::Toast;

/// The id the notice goes by, so the window can take it down and a second one replaces the first.
#[derive(Debug)]
pub struct InterruptedNotice;

/// The notice for `waiting` interrupted replies. `resume` carries them on; `closed` runs once it
/// is gone, whether resumed or dismissed.
pub fn notice(
    waiting: usize,
    resume: impl Fn(&mut Window, &mut App) + 'static,
    closed: impl Fn(&mut Window, &mut App) + 'static,
) -> Toast {
    let resume = Rc::new(resume);
    Toast::new(label(waiting))
        .id::<InterruptedNotice>()
        .action(move |dismiss, _, _| {
            let resume = Rc::clone(&resume);
            let dismiss = dismiss.clone();
            patchwork_ui::button("resume-interrupted")
                .primary()
                .small()
                .label("Resume")
                .accessibility_label("Resume the interrupted replies")
                .on_click(move |_, window, cx| {
                    resume(window, cx);
                    dismiss.dismiss(window, cx);
                })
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
