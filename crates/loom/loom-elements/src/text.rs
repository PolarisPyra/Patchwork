use loom_core::{Element, ElementKind, names};

#[must_use]
pub fn text(content: &str) -> Element {
    Element::new(ElementKind::Text).with_prop(names::TEXT, content)
}

/// A heading at `level` 1 to 6, sized down as the level rises.
#[must_use]
pub fn heading(content: &str, level: u8) -> Element {
    let level = level.clamp(1, 6);
    text(content)
        .with_prop(names::ROLE, "heading")
        .with_prop("level", i64::from(level))
        .with_prop(names::FONT_SIZE, 32. - 4. * f32::from(level - 1))
}

/// `content` cut to at most `max_chars` characters, ending in an ellipsis when cut.
#[must_use]
pub fn truncate(content: &str, max_chars: usize) -> String {
    if content.chars().count() <= max_chars {
        return content.to_owned();
    }
    let kept: String = content.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}
