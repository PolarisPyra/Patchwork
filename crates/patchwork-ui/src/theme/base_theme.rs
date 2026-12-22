//! Project Quilt colors into the selection and text editing primitives.
use gpui::{App, Pixels, px};
use quilt_base::{ThemeAppearance, input::CursorBlink};
use quilt_swatch::{Theme, border_focus};

pub fn init_ui(cx: &mut App) {
    quilt_base::init(cx);
}

pub(crate) fn mirror(t: &Theme, blink: bool, cx: &mut App) {
    let base = quilt_base::Theme::global_mut(cx);
    base.appearance = if t.is_dark() {
        ThemeAppearance::Dark
    } else {
        ThemeAppearance::Light
    };
    base.cursor_blink = if blink {
        CursorBlink::default()
    } else {
        CursorBlink::steady()
    };
    let c = &mut base.tokens.colors;
    c.background = t.bg_app;
    c.foreground = t.text;
    c.surface = t.bg_panel;
    c.surface_foreground = t.text;
    c.primary = t.accent;
    c.primary_foreground = t.text;
    c.secondary = t.bg_hover;
    c.secondary_foreground = t.text;
    c.muted = t.bg_hover;
    c.muted_foreground = t.text_muted;
    c.accent = t.accent;
    c.accent_foreground = t.accent_text;
    c.destructive = t.danger;
    c.destructive_foreground = t.text;
    c.border = t.border;
    c.input = t.bg_input;
    c.ring = border_focus();
    c.selection = t.text_selection();
    base.tokens.typography.sans = quilt_swatch::font_ui();
    base.tokens.typography.mono = quilt_swatch::font_mono();
    slim_scrollbars(cx);
}

const THUMB: Pixels = px(4.);
const THUMB_ENGAGED: Pixels = px(6.);
const THUMB_INSET: Pixels = px(3.);

fn slim_scrollbars(cx: &mut App) {
    let base = quilt_base::Theme::global_mut(cx);
    let styles = base
        .scrollbar
        .styles()
        .clone()
        .thumb(|s| s.width(THUMB).inset(THUMB_INSET))
        .thumb_hover(|s| s.width(THUMB_ENGAGED).inset(THUMB_INSET))
        .thumb_active(|s| s.width(THUMB_ENGAGED).inset(THUMB_INSET));
    base.scrollbar = base.scrollbar.clone().with_styles(styles);
}
