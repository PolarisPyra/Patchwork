//! Native layout and size reports for declared views.

use std::collections::BTreeMap;

use gpui::{App, BorrowAppContext as _, Global};
use loom_core::MotionLayout;

#[derive(Debug, Default)]
struct Motion {
    layout: BTreeMap<String, MotionLayout>,
    size: BTreeMap<String, (f32, f32)>,
}

impl Global for Motion {}

/// Takes the layout the host reported for a motion view.
pub(crate) fn report_layout(name: String, layout: MotionLayout, cx: &mut App) {
    cx.default_global::<Motion>();
    cx.update_global::<Motion, _>(|motion, _| {
        motion.layout.insert(name, layout);
    });
}

/// Takes the size the host reported for a motion view, in dp.
pub(crate) fn report_size(name: String, width: f32, height: f32, cx: &mut App) {
    cx.default_global::<Motion>();
    cx.update_global::<Motion, _>(|motion, _| {
        motion.size.insert(name, (width, height));
    });
}

/// The size the host last reported for the motion view named `name`, in dp.
#[must_use]
pub(crate) fn size(name: &str, cx: &App) -> Option<(f32, f32)> {
    cx.try_global::<Motion>()
        .and_then(|motion| motion.size.get(name).copied())
}
