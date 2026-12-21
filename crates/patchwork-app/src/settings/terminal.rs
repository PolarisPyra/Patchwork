//! Settings → Terminal: how the integrated terminal starts, looks, and behaves.
//!
//! The rows most people change show; the rest wait under Advanced, which opens itself when a
//! search lands on one of them.

use quilt::button::ButtonVariants as _;
use quilt::Sizable as _;
use gpui::{AnyElement, Div, SharedString, Stateful, Window, div, prelude::*, px};
use patchwork_client::local::core::settings::{
    CursorStyle, DetectLocale, RightClickBehavior, TerminalSettings,
};

use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, segmented, sought, switch_row, tint, token_row};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_md, fs_sm, radius_lg, switch, theme};

/// Width of the settings' text fields (`TextField`'s default).
const FIELD_WIDTH: f32 = 220.;

/// The rows under Advanced, by the names the search finds them by. A search that lands on one
/// opens Advanced, so the row it scrolls to is drawn.
pub(super) const ADVANCED: &[&str] = &[
    "Advanced",
    "Inherit environment",
    "UTF-8 locale",
    "Font weight",
    "Cursor width",
    "Contrast",
    "Alt-click moves the cursor",
    "Scroll speed",
];

/// The weights the terminal's font can take, as the setting stores them and as the menu names
/// them. The shell reads a name or a number (`dock/terminal/shell.rs`).
const WEIGHTS: &[(&str, &str)] = &[
    ("300", "Light"),
    ("normal", "Normal"),
    ("500", "Medium"),
    ("600", "Semibold"),
    ("bold", "Bold"),
];

impl SettingsDialog {
    /// Saves the terminal settings as `change` leaves them.
    fn set_terminal(&mut self, change: impl FnOnce(&mut TerminalSettings), cx: &mut Context<Self>) {
        self.update(|s| change(&mut s.terminal), cx);
    }
}

/// The terminal's environment variables (`EnvEditor`). A removed variable is kept as `None`,
/// which takes it out of the shell's environment.
fn env_editor(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let entries: Vec<(String, Option<String>)> = d
        .settings
        .terminal
        .env
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let rows: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(i, (name, value))| {
            let name_field = d.text_field(
                format!("term-env-name-{i}"),
                "Variable name",
                name,
                "",
                Some(160.),
                {
                    let (old, value) = (name.clone(), value.clone());
                    move |d, next, cx| {
                        let next = next.trim().to_string();
                        let (old, value) = (old.clone(), value.clone());
                        d.set_terminal(
                            |s| {
                                s.env.remove(&old);
                                if !next.is_empty() {
                                    s.env.insert(next, value);
                                }
                            },
                            cx,
                        );
                    }
                },
                window,
                cx,
            );
            let value_field = d.text_field(
                format!("term-env-value-{i}"),
                format!("{name} value"),
                value.as_deref().unwrap_or(""),
                if value.is_none() {
                    "Removed from the shell"
                } else {
                    ""
                },
                None,
                {
                    let name = name.clone();
                    move |d, next, cx| {
                        let name = name.clone();
                        d.set_terminal(
                            |s| {
                                s.env.insert(name, Some(next));
                            },
                            cx,
                        );
                    }
                },
                window,
                cx,
            );
            let removed = value.is_none();
            let (toggle, delete) = (name.clone(), name.clone());
            div()
                .mt_1p5()
                .flex()
                .items_center()
                .gap_1p5()
                .child(name_field)
                .child(div().min_w_0().flex_1().child(value_field))
                .child(
                    patchwork_ui::action_button(SharedString::from(format!("term-env-remove-{i}")))
                        .accessibility_label("Remove from shell")
                        .toggled(removed)
                        .when(removed, |b| b.bg(t.bg_selected_muted))
                        .child("Remove from shell")
                        .on_click(cx.listener(move |d, _, _, cx| {
                            let name = toggle.clone();
                            d.set_terminal(
                                |s| {
                                    s.env.insert(name, removed.then(String::new));
                                },
                                cx,
                            );
                        })),
                )
                .child(
                    patchwork_ui::button(SharedString::from(format!("term-env-delete-{i}")))
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .accessibility_label(format!("Delete {name}"))
                        .on_click(cx.listener(move |d, _, _, cx| {
                            let name = delete.clone();
                            d.set_terminal(
                                |s| {
                                    s.env.remove(&name);
                                },
                                cx,
                            );
                        })),
                )
        })
        .collect();
    div()
        .px_4()
        .py_2p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(div().text_size(px(fs_md())).child("Environment variables")),
                )
                .child(
                    patchwork_ui::action_button("term-env-add")
                        .label("Add")
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.set_terminal(
                                |s| {
                                    let mut name = "NAME".to_string();
                                    let mut n = 2;
                                    while s.env.contains_key(&name) {
                                        name = format!("NAME_{n}");
                                        n += 1;
                                    }
                                    s.env.insert(name, Some(String::new()));
                                },
                                cx,
                            );
                        })),
                ),
        )
        .children(rows)
        .into_any_element()
}

/// The button in the page's header that puts every terminal setting back to its default.
pub(super) fn reset_button(cx: &mut Context<SettingsDialog>) -> AnyElement {
    patchwork_ui::action_button("term-reset")
        .label("Reset to defaults")
        .on_click(cx.listener(|d, _, _, cx| {
            d.set_terminal(|s| *s = TerminalSettings::default(), cx);
        }))
        .into_any_element()
}

/// A small muted label beside one of two controls that share a row.
fn part_label(text: &'static str, t: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .child(text)
}

/// The controls of a row that holds more than one, side by side at its right.
fn parts() -> Div {
    div().flex().flex_none().items_center().gap_2()
}

/// A switch for one of a row's parts, named `label` for screen readers.
fn part_switch(
    id: &'static str,
    label: &'static str,
    on: bool,
    set: fn(&mut TerminalSettings, bool),
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> impl IntoElement {
    switch(id, label, on, t).on_click(cx.listener(move |d, _, _, cx| {
        d.set_terminal(|s| set(s, !on), cx);
    }))
}

/// The menu's name for the weight `value`, or `value` itself when it is a number no entry
/// names, as an older settings file may hold.
fn weight_label(value: &str) -> SharedString {
    WEIGHTS
        .iter()
        .find(|(stored, _)| *stored == value)
        .map_or_else(
            || SharedString::from(value.to_owned()),
            |(_, name)| (*name).into(),
        )
}

/// The terminal page's sections: Shell, Text, Behavior, and Advanced, closed until opened.
pub fn sections(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Vec<AnyElement> {
    let t = *theme(cx);
    let term = d.settings.terminal.clone();
    if sought().is_some_and(|name| ADVANCED.iter().any(|row| row.eq_ignore_ascii_case(name))) {
        d.terminal_advanced = true;
    }

    let term_switch = |title: &'static str,
                       on: bool,
                       set: fn(&mut TerminalSettings, bool),
                       cx: &mut Context<SettingsDialog>| {
        let id = format!("term-{title}");
        switch_row(
            id,
            title,
            on,
            move |d, on, cx| d.set_terminal(|s| set(s, on), cx),
            cx,
        )
    };
    macro_rules! number_field {
        ($key:expr, $label:expr, $value:expr, $step:expr, $min:expr, $max:expr, $set:expr) => {{
            let set: fn(&mut TerminalSettings, f64) = $set;
            d.number_field(
                concat!("term-", $key),
                $label,
                // Through its text, so an f32 such as 1.2 is not shown as 1.2000000476837158.
                format!("{}", $value).parse::<f64>().unwrap_or_default(),
                $step,
                $min,
                $max,
                move |d, n, cx| d.set_terminal(|s| set(s, n), cx),
                window,
                cx,
            )
        }};
    }
    macro_rules! number_row {
        ($title:expr, $value:expr, $step:expr, $min:expr, $max:expr, $set:expr) => {{
            let field = number_field!($title, $title, $value, $step, $min, $max, $set);
            token_row($title, &t).child(field)
        }};
    }
    let text_row = |d: &mut SettingsDialog,
                    title: &'static str,
                    value: &str,
                    placeholder: &str,
                    set: fn(&mut TerminalSettings, String),
                    window: &mut Window,
                    cx: &mut Context<SettingsDialog>| {
        let field = d.text_field(
            format!("term-{title}"),
            title,
            value,
            placeholder,
            Some(FIELD_WIDTH),
            move |d, text, cx| d.set_terminal(|s| set(s, text), cx),
            window,
            cx,
        );
        token_row(title, &t).child(field)
    };
    let weight_select = |d: &mut SettingsDialog,
                         key: &'static str,
                         label: &'static str,
                         value: &str,
                         set: fn(&mut TerminalSettings, String),
                         window: &mut Window,
                         cx: &mut Context<SettingsDialog>| {
        let options = WEIGHTS
            .iter()
            .map(|(stored, name)| ((*stored).to_owned(), SharedString::from(*name)))
            .collect();
        d.select(
            key,
            label,
            weight_label(value),
            options,
            &value.to_owned(),
            move |d, weight, cx| d.set_terminal(|s| set(s, weight), cx),
            window,
            cx,
        )
    };

    // Shell: where it starts and what it is given.
    let cwd = text_row(
        d,
        "Starting folder",
        term.cwd.as_deref().unwrap_or(""),
        "Project folder",
        |s, text| s.cwd = Some(text.trim().to_string()).filter(|c| !c.is_empty()),
        window,
        cx,
    );
    let env = env_editor(d, window, cx);
    let shell = Section::new("Shell").child(cwd).child(env);

    // Text: the font and the cursor.
    let font = text_row(
        d,
        "Font",
        term.font_family.as_deref().unwrap_or(""),
        "App monospace font",
        |s, text| s.font_family = Some(text.trim().to_string()).filter(|f| !f.is_empty()),
        window,
        cx,
    );
    let font_size = number_row!(
        "Font size",
        term.font_size,
        1.,
        Some(6.),
        Some(100.),
        |s, n| s.font_size = n as f32
    );
    let line_height = number_row!(
        "Line height",
        term.line_height,
        0.1,
        Some(1.),
        None,
        |s, n| s.line_height = n as f32
    );
    let cursor = token_row("Cursor", &t).child(
        parts()
            .gap_4()
            .child(segmented(
                "term-cursor",
                "Cursor style",
                term.cursor_style,
                &[
                    (CursorStyle::Block, "Block"),
                    (CursorStyle::Line, "Line"),
                    (CursorStyle::Underline, "Underline"),
                ],
                &t,
                |d, value, cx| d.set_terminal(|s| s.cursor_style = value, cx),
                cx,
            ))
            .child(parts().child(part_label("Blink", &t)).child(part_switch(
                "term-cursor-blink",
                "Cursor blinks",
                term.cursor_blinking,
                |s, on| s.cursor_blinking = on,
                &t,
                cx,
            ))),
    );
    let text = Section::new("Text")
        .child(font)
        .child(font_size)
        .child(line_height)
        .child(cursor);

    // Behavior: what it keeps and what the mouse does.
    let scrollback = number_row!("Scrollback", term.scrollback, 1., Some(0.), None, |s, n| {
        s.scrollback = n as u32;
    });
    let right_click = token_row("Right click", &t).child(segmented(
        "term-right-click",
        "Right click",
        term.right_click_behavior,
        &[
            (RightClickBehavior::Default, "Menu"),
            (RightClickBehavior::CopyPaste, "Copy or paste"),
            (RightClickBehavior::Paste, "Paste"),
            (RightClickBehavior::SelectWord, "Select word"),
            (RightClickBehavior::Nothing, "Nothing"),
        ],
        &t,
        |d, value, cx| d.set_terminal(|s| s.right_click_behavior = value, cx),
        cx,
    ));
    let behavior = Section::new("Behavior")
        .child(scrollback)
        .child(term_switch(
            "Copy on selection",
            term.copy_on_selection,
            |s, on| s.copy_on_selection = on,
            cx,
        ))
        .child(right_click);

    // Advanced's rows are only built while it is open, so a closed Advanced draws no fields.
    let open = d.terminal_advanced;
    let advanced_rows = if open {
        let locale = token_row("UTF-8 locale", &t).child(segmented(
            "term-locale",
            "UTF-8 locale",
            term.detect_locale,
            &[
                (DetectLocale::Auto, "Auto"),
                (DetectLocale::On, "On"),
                (DetectLocale::Off, "Off"),
            ],
            &t,
            |d, value, cx| d.set_terminal(|s| s.detect_locale = value, cx),
            cx,
        ));
        let regular = weight_select(
            d,
            "term-weight",
            "Font weight",
            &term.font_weight,
            |s, weight| s.font_weight = weight,
            window,
            cx,
        );
        let bold = weight_select(
            d,
            "term-weight-bold",
            "Bold font weight",
            &term.font_weight_bold,
            |s, weight| s.font_weight_bold = weight,
            window,
            cx,
        );
        let weight = token_row("Font weight", &t).child(
            parts()
                .gap_3()
                .child(parts().child(part_label("Regular", &t)).child(regular))
                .child(parts().child(part_label("Bold", &t)).child(bold)),
        );
        let cursor_width = (term.cursor_style == CursorStyle::Line).then(|| {
            number_row!(
                "Cursor width",
                term.cursor_width,
                1.,
                Some(1.),
                None,
                |s, n| s.cursor_width = n as u32
            )
        });
        let ratio = number_field!(
            "contrast",
            "Minimum contrast ratio",
            term.minimum_contrast_ratio,
            0.5,
            Some(1.),
            Some(21.),
            |s, n| s.minimum_contrast_ratio = n as f32
        );
        let contrast = token_row("Contrast", &t).child(
            parts()
                .gap_4()
                .child(parts().child(part_label("Minimum ratio", &t)).child(ratio))
                .child(
                    parts()
                        .child(part_label("Bright bold text", &t))
                        .child(part_switch(
                            "term-bright-bold",
                            "Bold text in bright colors",
                            term.draw_bold_text_in_bright_colors,
                            |s, on| s.draw_bold_text_in_bright_colors = on,
                            &t,
                            cx,
                        )),
                ),
        );
        let speed = number_field!(
            "scroll-speed",
            "Scroll speed",
            term.mouse_wheel_scroll_sensitivity,
            0.5,
            Some(0.1),
            None,
            |s, n| s.mouse_wheel_scroll_sensitivity = n as f32
        );
        let fast = number_field!(
            "fast-scroll",
            "Scroll speed with Alt held",
            term.fast_scroll_sensitivity,
            0.5,
            Some(0.1),
            None,
            |s, n| s.fast_scroll_sensitivity = n as f32
        );
        let scroll = token_row("Scroll speed", &t).child(
            parts()
                .gap_4()
                .child(parts().child(part_label("Normal", &t)).child(speed))
                .child(parts().child(part_label("With Alt", &t)).child(fast)),
        );
        let mut rows = vec![
            term_switch(
                "Inherit environment",
                term.inherit_env,
                |s, on| s.inherit_env = on,
                cx,
            )
            .into_any_element(),
            locale.into_any_element(),
            weight.into_any_element(),
        ];
        rows.extend(cursor_width.map(IntoElement::into_any_element));
        rows.extend([
            contrast.into_any_element(),
            term_switch(
                "Alt-click moves the cursor",
                term.alt_click_moves_cursor,
                |s, on| s.alt_click_moves_cursor = on,
                cx,
            )
            .into_any_element(),
            scroll.into_any_element(),
        ]);
        rows
    } else {
        Vec::new()
    };
    let advanced = advanced(open, advanced_rows, cx);

    vec![
        shell.into_any_element(),
        text.into_any_element(),
        behavior.into_any_element(),
        advanced,
    ]
}

/// The Advanced section: a heading that opens and closes it, and `rows`' card while open.
fn advanced(open: bool, rows: Vec<AnyElement>, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
    let header = advanced_header(open, &t).on_click(cx.listener(|d, _, _, cx| {
        d.terminal_advanced = !d.terminal_advanced;
        cx.notify();
    }));
    let content = open.then(|| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_hidden()
            .rounded(px(radius_lg()))
            .bg(tint(&t))
            .children(rows)
    });
    Section::untitled()
        .bare()
        .child(
            quilt::Collapsible::new()
                .open(open)
                .child(header)
                .when_some(content, quilt::Collapsible::content),
        )
        .into_any_element()
}

/// The heading that opens and closes Advanced, with a caret that says which it will do.
fn advanced_header(open: bool, t: &Theme) -> Stateful<Div> {
    crate::settings::controls::anchored(div().id("term-advanced"), "Advanced")
        .role(gpui::Role::Button)
        .aria_expanded(open)
        .aria_label("Advanced")
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_1p5()
        .min_h_7()
        .mb_2()
        .text_size(px(fs_md()))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(t.text)
        .child(icon(
            if open {
                IconName::CaretDown
            } else {
                IconName::CaretRight
            },
            14.,
        ))
        .child("Advanced")
}
