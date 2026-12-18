//! A key cap that shows a keyboard shortcut, written the way the platform writes it.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    Action, App, IntoElement, KeyBinding, KeyContext, KeybindingKeystroke, Keystroke,
    ParentElement as _, RenderOnce, SharedString, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative,
};
use quilt_swatch::{radius, theme};

use crate::StyledExt as _;

/// A tag for displaying a keyboard shortcut.
#[derive(IntoElement, Clone, Debug)]
pub struct Kbd {
    style: StyleRefinement,
    stroke: Keystroke,
    appearance: bool,
    outline: bool,
}

impl From<Keystroke> for Kbd {
    fn from(stroke: Keystroke) -> Self {
        Self::new(stroke)
    }
}

impl Kbd {
    /// A key cap showing `stroke`.
    #[must_use]
    pub fn new(stroke: Keystroke) -> Self {
        Self {
            style: StyleRefinement::default(),
            stroke,
            appearance: true,
            outline: false,
        }
    }

    /// Draws the cap around the text when `appearance` is true, the default; false shows the
    /// text alone.
    #[must_use]
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    /// Draws the cap outlined on the page's color instead of filled.
    #[must_use]
    pub fn outline(mut self) -> Self {
        self.outline = true;
        self
    }

    /// The cap of the first key of the binding that runs `action`: the one bound in `context`
    /// when it is given and parses, else the one that wins wherever focus is.
    #[must_use]
    pub fn binding_for_action(
        action: &dyn Action,
        context: Option<&str>,
        window: &Window,
    ) -> Option<Self> {
        let key_context = context.and_then(|context| KeyContext::parse(context).ok());
        let binding = match key_context {
            Some(context) => {
                window.highest_precedence_binding_for_action_in_context(action, context)
            }
            None => window.highest_precedence_binding_for_action(action),
        }?;
        Self::from_binding(&binding)
    }

    fn from_binding(binding: &KeyBinding) -> Option<Self> {
        binding
            .keystrokes()
            .first()
            .map(Self::from_keybinding_keystroke)
    }

    /// Shows a keystroke as it was bound. On Windows its inner keystroke is what the keyboard
    /// reports instead: `alt-+` for `alt-shift-=`.
    fn from_keybinding_keystroke(key: &KeybindingKeystroke) -> Self {
        Self::new(Keystroke {
            modifiers: *key.modifiers(),
            key: key.key().into(),
            key_char: None,
        })
    }

    /// The text this cap shows: its keystroke formatted for the platform.
    fn text(&self) -> SharedString {
        Self::format(&self.stroke).into()
    }

    /// The keystroke as the platform writes it: `⌘A` on macOS, `Ctrl+A` elsewhere.
    ///
    /// The modifiers come in the platform's order: ⌃⌥⇧⌘ on macOS
    /// (<https://support.apple.com/en-us/HT201236>), Ctrl+Alt+Shift+Win elsewhere.
    #[must_use]
    pub fn format(key: &Keystroke) -> String {
        #[cfg(target_os = "macos")]
        const SEPARATOR: &str = "";
        #[cfg(not(target_os = "macos"))]
        const SEPARATOR: &str = "+";

        let mut parts = vec![];

        // `fn` is a modifier like the others. macOS writes it as the word
        // printed on the key rather than a glyph, and GPUI spells it first in
        // `Keystroke::unparse`, so it leads here too.
        if key.modifiers.function {
            #[cfg(target_os = "macos")]
            parts.push("fn");

            #[cfg(not(target_os = "macos"))]
            parts.push("Fn");
        }

        // The key map order in macOS is: ⌃⌥⇧⌘
        // And in Windows is: Ctrl+Alt+Shift+Win

        if key.modifiers.control {
            #[cfg(target_os = "macos")]
            parts.push("⌃");

            #[cfg(not(target_os = "macos"))]
            parts.push("Ctrl");
        }

        if key.modifiers.alt {
            #[cfg(target_os = "macos")]
            parts.push("⌥");

            #[cfg(not(target_os = "macos"))]
            parts.push("Alt");
        }

        if key.modifiers.shift {
            #[cfg(target_os = "macos")]
            parts.push("⇧");

            #[cfg(not(target_os = "macos"))]
            parts.push("Shift");
        }

        if key.modifiers.platform {
            #[cfg(target_os = "macos")]
            parts.push("⌘");

            #[cfg(not(target_os = "macos"))]
            parts.push("Win");
        }

        let mut keys = String::new();
        let key_str = key.key.as_str();
        match key_str {
            #[cfg(target_os = "macos")]
            "ctrl" => keys.push('⌃'),
            #[cfg(not(target_os = "macos"))]
            "ctrl" => keys.push_str("Ctrl"),
            #[cfg(target_os = "macos")]
            "alt" => keys.push('⌥'),
            #[cfg(not(target_os = "macos"))]
            "alt" => keys.push_str("Alt"),
            #[cfg(target_os = "macos")]
            "shift" => keys.push('⇧'),
            #[cfg(not(target_os = "macos"))]
            "shift" => keys.push_str("Shift"),
            #[cfg(target_os = "macos")]
            "cmd" => keys.push('⌘'),
            #[cfg(not(target_os = "macos"))]
            "cmd" => keys.push_str("Win"),
            #[cfg(target_os = "macos")]
            "space" => keys.push_str("Space"),
            #[cfg(target_os = "macos")]
            "backspace" => keys.push('⌫'),
            #[cfg(not(target_os = "macos"))]
            "backspace" => keys.push_str("Backspace"),
            #[cfg(target_os = "macos")]
            "delete" => keys.push('⌫'),
            #[cfg(not(target_os = "macos"))]
            "delete" => keys.push_str("Delete"),
            #[cfg(target_os = "macos")]
            "escape" => keys.push('⎋'),
            #[cfg(not(target_os = "macos"))]
            "escape" => keys.push_str("Esc"),
            #[cfg(target_os = "macos")]
            "enter" => keys.push('⏎'),
            #[cfg(not(target_os = "macos"))]
            "enter" => keys.push_str("Enter"),
            "pagedown" => keys.push_str("Page Down"),
            "pageup" => keys.push_str("Page Up"),
            #[cfg(target_os = "macos")]
            "left" => keys.push('←'),
            #[cfg(not(target_os = "macos"))]
            "left" => keys.push_str("Left"),
            #[cfg(target_os = "macos")]
            "right" => keys.push('→'),
            #[cfg(not(target_os = "macos"))]
            "right" => keys.push_str("Right"),
            #[cfg(target_os = "macos")]
            "up" => keys.push('↑'),
            #[cfg(not(target_os = "macos"))]
            "up" => keys.push_str("Up"),
            #[cfg(target_os = "macos")]
            "down" => keys.push('↓'),
            #[cfg(not(target_os = "macos"))]
            "down" => keys.push_str("Down"),
            _ => {
                // A word such as `tab` or `f12` is capitalized; one letter is upper case.
                let mut chars = key_str.chars();
                if let Some(first) = chars.next() {
                    keys.extend(first.to_uppercase());
                    keys.push_str(chars.as_str());
                }
            }
        }

        parts.push(&keys);
        parts.join(SEPARATOR)
    }
}

impl Styled for Kbd {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self.text();
        if !self.appearance {
            return text.into_any_element();
        }
        let t = theme(cx);

        div()
            .text_color(t.text_muted)
            .bg(t.bg_panel)
            .when(self.outline, |this| {
                this.border_1().border_color(t.border).bg(t.bg_app)
            })
            .py_0p5()
            .px_1()
            .min_w_5()
            .text_center()
            // Half a button's corner, as gpui-component drew a key cap.
            .rounded(px(radius() / 2.))
            .line_height(relative(1.))
            .text_xs()
            .whitespace_normal()
            .flex_shrink_0()
            .refine_style(&self.style)
            .child(text)
            .into_any_element()
    }
}
