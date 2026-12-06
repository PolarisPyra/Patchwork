//! Loom's desktop host on GPUI. Operations build a scene that renders as GPUI elements; the
//! clipboard and links queue up until [`GpuiHost::flush`] hands them to the app.

use gpui::{AnyElement, App, ClipboardItem, IntoElement, ParentElement, Styled, div, px};
use loom_core::{Align, Axis, ElementId, ElementKind, Op, names};
use loom_platform::{
    Capabilities, Haptic, Host, HostError, Insets, Platform, Scene, TextSize, check_url,
    estimate_text,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Effect {
    WriteClipboard(String),
    OpenUrl(String),
}

/// A Loom host drawing with GPUI on the desktop.
#[derive(Debug, Default)]
pub struct GpuiHost {
    scene: Scene,
    clipboard: Option<String>,
    effects: Vec<Effect>,
}

impl GpuiHost {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Whether clipboard writes or links wait for [`Self::flush`].
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.effects.is_empty()
    }

    /// Hands queued clipboard writes and links to the app, in the order they were asked for.
    pub fn flush(&mut self, cx: &App) {
        for effect in self.effects.drain(..) {
            match effect {
                Effect::WriteClipboard(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                Effect::OpenUrl(url) => cx.open_url(&url),
            }
        }
    }

    /// Reads the system clipboard so [`Host::clipboard_text`] sees what is on it now.
    pub fn sync_clipboard(&mut self, cx: &App) {
        self.clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    }

    /// The scene as GPUI elements, or nothing before the first render.
    #[must_use]
    pub fn element(&self) -> Option<AnyElement> {
        self.scene.root().map(|root| self.build(root))
    }

    fn build(&self, id: ElementId) -> AnyElement {
        let Some(node) = self.scene.node(id) else {
            return div().into_any_element();
        };
        let props = &node.props;
        if props.flag(names::HIDDEN) {
            return div().into_any_element();
        }
        let mut el = div();
        if let Some(width) = props.float(names::WIDTH) {
            el = el.w(px(width));
        }
        if let Some(height) = props.float(names::HEIGHT) {
            el = el.h(px(height));
        }
        if let Some(padding) = props.float(names::PADDING) {
            el = el.p(px(padding));
        }
        if let Some(grow) = props.float(names::GROW)
            && grow > 0.
        {
            el = el.flex_grow(grow);
        }
        if matches!(
            node.kind,
            ElementKind::Stack | ElementKind::Flow | ElementKind::List
        ) {
            el = el.flex().gap(px(props.float(names::GAP).unwrap_or(0.)));
            el = match props.text(names::AXIS).and_then(Axis::parse) {
                Some(Axis::Horizontal) => el.flex_row(),
                _ => el.flex_col(),
            };
            if node.kind == ElementKind::Flow {
                el = el.flex_row().flex_wrap();
            }
            el = match props.text(names::ALIGN).and_then(Align::parse) {
                Some(Align::Start) => el.items_start(),
                Some(Align::Center) => el.items_center(),
                Some(Align::End) => el.items_end(),
                Some(Align::Stretch) | None => el,
            };
        }
        if node.kind == ElementKind::Text
            && let Some(text) = props.text(names::TEXT)
        {
            el = el.child(text.to_owned());
        }
        el.children(node.children.iter().map(|child| self.build(*child)))
            .into_any_element()
    }
}

impl Host for GpuiHost {
    fn platform(&self) -> Platform {
        Platform::Desktop
    }

    fn capabilities(&self) -> Capabilities {
        Platform::Desktop.default_capabilities()
    }

    fn apply(&mut self, ops: &[Op]) -> Result<(), HostError> {
        self.scene.apply_all(ops)
    }

    fn measure_text(&self, text: &str, font_size: f32, max_width: Option<f32>) -> TextSize {
        estimate_text(text, font_size, max_width)
    }

    fn clipboard_text(&self) -> Result<Option<String>, HostError> {
        Ok(self.clipboard.clone())
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), HostError> {
        self.clipboard = Some(text.to_owned());
        self.effects.push(Effect::WriteClipboard(text.to_owned()));
        Ok(())
    }

    fn open_url(&mut self, url: &str) -> Result<(), HostError> {
        check_url(url)?;
        self.effects.push(Effect::OpenUrl(url.to_owned()));
        Ok(())
    }

    fn haptic(&mut self, _haptic: Haptic) -> Result<(), HostError> {
        Err(HostError::Unsupported(loom_platform::Capability::Haptics))
    }

    fn safe_area(&self) -> Insets {
        Insets::default()
    }
}
