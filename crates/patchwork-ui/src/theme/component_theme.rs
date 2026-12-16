//! Patchwork's theme, mirrored into gpui-component's, so the kit's buttons, checkboxes,
//! tooltips and lists draw in the window's palette, fonts and corners.

use std::rc::Rc;

use gpui::base::input::CursorBlink;
use gpui::component::highlighter::HighlightTheme;
use gpui::component::theme::{Theme as KitTheme, ThemeMode, ThemeRegistry};
use gpui::{App, Hsla, Pixels, px};

use crate::palette::{Theme, border_focus};
use crate::sizes::{RADIUS_LG, STATUSBAR_H, font_mono, font_ui, fs, radius, radius_lg};

/// Initializes gpui-kit with Patchwork's fonts already named in its theme.
///
/// The kit otherwise looks for a monospace font on the computer, which reads every installed
/// font before the first frame, only for [`mirror`] to replace the answer.
pub fn init_kit(cx: &mut App) {
    let mut kit = KitTheme::default();
    kit.font_family = font_ui();
    kit.mono_font_family = font_mono();
    cx.set_global(kit);
    gpui::init(cx);
    // The kit fills these in only for a theme it made itself.
    let registry = ThemeRegistry::global(cx);
    let light = Rc::clone(registry.default_light_theme());
    let dark = Rc::clone(registry.default_dark_theme());
    KitTheme::update(cx, |kit| {
        kit.light_theme = light;
        kit.dark_theme = dark;
    });
    KitTheme::change(ThemeMode::Light, None, cx);
}

/// Copies `theme` into gpui-component's global theme, with the caret blinking when `blink` is on.
/// Does nothing before `gpui::init`.
pub(crate) fn mirror(theme: &Theme, blink: bool, cx: &mut App) {
    if !cx.has_global::<KitTheme>() {
        return;
    }
    let mode = if theme.is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    // A mode change reloads the kit's own palette, so it goes first and the colours over it.
    KitTheme::update(cx, |kit| kit.mode = mode);
    let t = *theme;
    KitTheme::update(cx, |kit| {
        kit.font_family = font_ui();
        kit.mono_font_family = font_mono();
        // The kit's root makes this the window's rem, which its components size their text and
        // padding by: GPUI's 16px, at the text size in Settings.
        kit.font_size = px(fs(16.));
        kit.radius = px(radius());
        kit.radius_lg = px(radius_lg());
        kit.window_radius = px(RADIUS_LG);
        // Code is coloured by the kit's own syntax theme, its light or dark one by the window's.
        kit.highlight_theme = if t.is_dark() {
            HighlightTheme::default_dark()
        } else {
            HighlightTheme::default_light()
        };
        kit.shadow = false;
        kit.cursor_blink = if blink {
            CursorBlink::default()
        } else {
            CursorBlink::steady()
        };
        // Notifications rise from the bottom right, clear of the status bar.
        kit.notification.placement = gpui::Anchor::BottomRight;
        kit.notification.margins.bottom = px(STATUSBAR_H + 12.);
        // Narrower than the kit's 382px, so a one-line notice and its button fill the toast
        // without a gap between them; it grows with the text size, as its words do.
        kit.notification.width = px(fs(300.));

        let c = &mut kit.colors;
        c.background = t.bg_app;
        c.foreground = t.text;
        c.border = t.border;
        c.input = t.border_strong;
        c.ring = border_focus();
        c.caret = t.text;
        c.selection = t.bg_selected;
        c.overlay = t.shadow;
        c.window_border = t.border;
        c.link = t.accent_text;
        c.link_hover = t.accent_text;
        c.link_active = t.accent_text;

        c.primary = t.accent;
        c.primary_hover = t.accent_hover;
        c.primary_active = t.accent_hover;
        c.primary_foreground = t.text_on_accent;
        c.secondary = t.bg_editor;
        c.secondary_hover = t.bg_hover;
        c.secondary_active = t.bg_selected;
        c.secondary_foreground = t.text;
        c.muted = t.bg_panel;
        c.muted_foreground = t.text_muted;
        c.accent = t.bg_hover;
        c.accent_foreground = t.text;
        c.popover = t.bg_elevated;
        c.popover_foreground = t.text;

        c.success = t.success;
        c.success_hover = t.success;
        c.success_active = t.success;
        c.success_foreground = t.text_on_accent;
        c.danger = t.danger;
        c.danger_hover = t.danger;
        c.danger_active = t.danger;
        c.danger_foreground = t.text_on_accent;
        c.warning = t.warning;
        c.warning_hover = t.warning;
        c.warning_active = t.warning;
        c.warning_foreground = t.text_on_accent;

        c.button = t.bg_editor;
        c.button_hover = t.bg_hover;
        c.button_active = t.bg_selected;
        c.button_foreground = t.text;
        c.button_primary = t.accent;
        c.button_primary_hover = t.accent_hover;
        c.button_primary_active = t.accent_hover;
        c.button_primary_foreground = t.text_on_accent;
        c.button_secondary = t.bg_editor;
        c.button_secondary_hover = t.bg_hover;
        c.button_secondary_active = t.bg_selected;
        c.button_secondary_foreground = t.text;
        c.button_success = t.success;
        // `filter: brightness(0.92)`, as Patchwork's own success button hovers.
        c.button_success_hover = Hsla {
            l: t.success.l * 0.92,
            ..t.success
        };
        c.button_success_active = t.success;
        c.button_success_foreground = t.text_on_accent;
        c.button_danger = t.danger;
        c.button_danger_hover = t.danger;
        c.button_danger_active = t.danger;
        c.button_danger_foreground = t.text_on_accent;

        c.list = t.bg_panel;
        c.list_hover = t.bg_hover;
        c.list_active = t.bg_selected;
        c.list_active_border = t.bg_selected;
        c.list_even = t.bg_panel;
        c.list_head = t.bg_panel;
        c.sidebar = t.bg_panel;
        c.sidebar_foreground = t.text;
        c.sidebar_border = t.border;
        c.sidebar_accent = t.bg_hover;
        c.sidebar_accent_foreground = t.text;
        c.sidebar_primary = t.accent;
        c.sidebar_primary_foreground = t.text_on_accent;
        c.title_bar = t.bg_panel;
        c.title_bar_border = t.border;
        c.status_bar = t.bg_panel;
        c.status_bar_border = t.border;
        c.tab_bar = t.bg_panel;
        c.tab = t.bg_panel;
        c.tab_active = t.bg_editor;
        c.tab_foreground = t.text_muted;
        c.tab_active_foreground = t.text;
        c.switch = t.border_strong;
        c.switch_thumb = t.bg_editor;
        c.slider_bar = t.accent;
        c.slider_thumb = t.bg_editor;
        c.progress_bar = t.accent;
        c.skeleton = t.bg_hover;
        c.drop_target = t.bg_accent_soft;
        c.drag_border = t.accent;
        // Every scrollbar: a plain grey thumb that reads on light and dark, over no track. The
        // kit's own default is tinted.
        c.scrollbar = gpui::transparent_black();
        c.scrollbar_thumb = t.scrollbar_thumb();
        c.scrollbar_thumb_hover = t.scrollbar_thumb_hover();

        // Information takes the accent: the palette has no separate blue for it.
        c.info = t.accent;
        c.info_hover = t.accent_hover;
        c.info_active = t.accent_hover;
        c.info_foreground = t.text_on_accent;
        c.button_info = t.accent;
        c.button_info_hover = t.accent_hover;
        c.button_info_active = t.accent_hover;
        c.button_info_foreground = t.text_on_accent;
        c.button_warning = t.warning;
        c.button_warning_hover = t.warning;
        c.button_warning_active = t.warning;
        c.button_warning_foreground = t.text_on_accent;

        // Tables, such as a reply's Markdown tables, draw as the panels' lists do.
        c.table = t.bg_editor;
        c.table_hover = t.bg_hover;
        c.table_active = t.bg_selected;
        c.table_active_border = t.bg_selected;
        c.table_even = t.bg_editor;
        c.table_head = t.bg_panel;
        c.table_head_foreground = t.text_muted;
        c.table_foot = t.bg_panel;
        c.table_foot_foreground = t.text_muted;
        c.table_row_border = t.border;
        c.list_highlight_foreground = t.accent_text;

        c.group_box = t.bg_panel;
        c.group_box_foreground = t.text;
        c.accordion = t.bg_panel;
        c.description_list_label = t.bg_panel;
        c.description_list_label_foreground = t.text_muted;
        c.tab_bar_segmented = t.bg_hover;
        c.chart_grid = t.border;
    });
    // Last: every kit update above rebuilds the Base theme, scrollbars included, from scratch.
    slim_scrollbars(cx);
}

/// How wide a scrollbar's thumb is at rest: under the kit's 6px.
const THUMB: Pixels = px(4.);
/// How wide it is under the pointer or in a drag: under the kit's 8px.
const THUMB_ENGAGED: Pixels = px(6.);
/// How far the thumb sits in from the edge of what it scrolls: under the kit's 4px.
const THUMB_INSET: Pixels = px(3.);

/// Makes every scrollbar's thumb slimmer than the kit draws it.
///
/// The kit fixes the widths where it projects its theme onto Base, which paints the scrollbars,
/// so they are set on that projection. The band the pointer can grab stays as wide as before.
fn slim_scrollbars(cx: &mut App) {
    let base = gpui::base::Theme::global_mut(cx);
    let styles = base
        .scrollbar
        .styles()
        .clone()
        .thumb(|s| s.width(THUMB).inset(THUMB_INSET))
        .thumb_hover(|s| s.width(THUMB_ENGAGED).inset(THUMB_INSET))
        .thumb_active(|s| s.width(THUMB_ENGAGED).inset(THUMB_INSET));
    base.scrollbar = base.scrollbar.clone().with_styles(styles);
}
