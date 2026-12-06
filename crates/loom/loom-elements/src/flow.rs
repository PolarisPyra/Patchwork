use std::ops::Range;

use loom_core::{Element, ElementKind, names};

/// Children laid out in rows that wrap.
#[must_use]
pub fn flow(gap: f32) -> Element {
    Element::new(ElementKind::Flow).with_prop(names::GAP, gap)
}

/// Splits items `widths` wide into lines no wider than `max`. An item wider than `max` gets a
/// line of its own.
#[must_use]
pub fn wrap_lines(widths: &[f32], max: f32, gap: f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0.;
    for (i, width) in widths.iter().enumerate() {
        if i > start && used + gap + width > max {
            lines.push(start..i);
            start = i;
            used = *width;
        } else {
            used += if i > start { gap + width } else { *width };
        }
    }
    if start < widths.len() {
        lines.push(start..widths.len());
    }
    lines
}
