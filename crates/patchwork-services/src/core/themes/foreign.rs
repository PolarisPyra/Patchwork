//! Color schemes read from the theme files other editors use: a base16 scheme, the JSON color
//! theme many editors share, and a Zed theme family.
//!
//! Only the window's colors are read. Code is colored by gpui-kit's syntax theme, so the colors a
//! file gives code are left out.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use patchwork_model::themes::{Anchors, Color, Fonts, Overrides, Scheme, ThemeFile};
use serde_json::Value;

/// The color scheme of a base16 scheme: its YAML file's sixteen colors, of which the window
/// uses eight.
///
/// The window is dark when the scheme's background, `base00`, is. None when `text` is not a
/// base16 scheme.
pub(super) fn from_base16(text: &str) -> Option<ThemeFile> {
    let mut fields: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        let line = line.split(" #").next().unwrap_or(line);
        if let Some((key, value)) = line.split_once(':') {
            let value = value.trim().trim_matches(['"', '\'']);
            fields.insert(key.trim(), value);
        }
    }
    let color = |key: &str| hex(fields.get(key)?, None);
    let surface = color("base00")?;
    let name = ["name", "scheme"]
        .iter()
        .find_map(|key| fields.get(key).filter(|name| !name.is_empty()))
        .map_or_else(|| "Base16".to_string(), |name| (*name).to_string());
    Some(ThemeFile {
        name,
        scheme: if is_dark(surface) {
            Scheme::Dark
        } else {
            Scheme::Light
        },
        backdrop: None,
        colors: Anchors {
            surface,
            text: color("base05")?,
            muted: color("base04")?,
            accent: color("base0D")?,
        },
        overrides: Overrides {
            bg_panel: color("base01"),
            bg_selected: color("base02"),
            danger: color("base08"),
            warning: color("base0A"),
            success: color("base0B"),
            ..Overrides::default()
        },
        fonts: Fonts::default(),
        radius: None,
    })
}

/// JSON that has comments and trailing commas in it, as editors' theme files do.
pub(super) fn relaxed(text: &str) -> Option<Value> {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if quoted {
            plain.push(c);
            match c {
                '\\' => plain.extend(chars.next()),
                '"' => quoted = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                quoted = true;
                plain.push(c);
            }
            ('/', Some('/')) => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                plain.push('\n');
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            (']' | '}', _) => {
                // A comma before the closing bracket is the trailing one.
                let kept = plain.trim_end().len();
                if plain[..kept].ends_with(',') {
                    plain.truncate(kept - 1);
                }
                plain.push(c);
            }
            _ => plain.push(c),
        }
    }
    serde_json::from_str(&plain).ok()
}

/// A color written `#rgb`, `#rrggbb` or `#rrggbbaa`. One that is see-through is laid over
/// `under`, or loses its transparency when there is nothing under it.
fn hex(text: &str, under: Option<Color>) -> Option<Color> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.is_ascii() {
        return None;
    }
    let wide = match digits.len() {
        3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => digits.to_string(),
        _ => return None,
    };
    let color = u32::from_str_radix(&wide[..6], 16).ok()?;
    let alpha = match wide.get(6..8) {
        Some(alpha) => u32::from_str_radix(alpha, 16).ok()?,
        None => 255,
    };
    let Some(Color(under)) = under.filter(|_| alpha < 255) else {
        return Some(Color(color));
    };
    let mixed = [16, 8, 0].map(|shift| {
        let (over, under) = ((color >> shift) & 0xff, (under >> shift) & 0xff);
        ((over * alpha + under * (255 - alpha)) / 255) << shift
    });
    Some(Color(mixed[0] | mixed[1] | mixed[2]))
}

/// Whether a color is a dark one.
fn is_dark(Color(color): Color) -> bool {
    let [r, g, b] = [color >> 16, color >> 8, color].map(|c| c & 0xff);
    r * 299 + g * 587 + b * 114 < 128_000
}

/// The color halfway between two.
fn halfway(Color(a): Color, Color(b): Color) -> Color {
    let mixed =
        [16, 8, 0].map(|shift| u32::midpoint((a >> shift) & 0xff, (b >> shift) & 0xff) << shift);
    Color(mixed[0] | mixed[1] | mixed[2])
}

/// The first of `keys` that `colors` gives a color.
fn first(colors: &Value, keys: &[&str], under: Option<Color>) -> Option<Color> {
    keys.iter()
        .find_map(|key| hex(colors.get(key)?.as_str()?, under))
}

/// The color scheme of an editor's JSON color theme: a `colors` table keyed by the part of the
/// window. None when `json` is not one.
pub(super) fn from_color_theme(json: &Value, fallback_name: &str) -> Option<ThemeFile> {
    let colors = json.get("colors")?;
    let surface = first(colors, &["editor.background"], None)?;
    let over = Some(surface);
    let pick = |keys: &[&str]| first(colors, keys, over);
    let text = pick(&["editor.foreground", "foreground"])?;
    let muted = pick(&["descriptionForeground", "editorLineNumber.foreground"])
        .unwrap_or_else(|| halfway(text, surface));
    let accent = pick(&["button.background", "focusBorder", "textLink.foreground"]).unwrap_or(text);
    let scheme = match json.get("type").and_then(Value::as_str) {
        Some("light" | "hc-light") => Scheme::Light,
        Some(_) => Scheme::Dark,
        None if is_dark(surface) => Scheme::Dark,
        None => Scheme::Light,
    };
    let name = json.get("name").and_then(Value::as_str);
    Some(ThemeFile {
        name: name.unwrap_or(fallback_name).to_string(),
        scheme,
        backdrop: None,
        colors: Anchors {
            surface,
            text,
            muted,
            accent,
        },
        overrides: Overrides {
            bg_panel: pick(&["sideBar.background"]),
            bg_input: pick(&["input.background"]),
            bg_hover: pick(&["list.hoverBackground"]),
            bg_selected: pick(&["list.activeSelectionBackground"]),
            bg_selected_muted: pick(&["list.inactiveSelectionBackground"]),
            bg_elevated: pick(&["editorWidget.background", "menu.background"]),
            border: pick(&["panel.border", "editorGroup.border", "sideBar.border"]),
            text_on_accent: pick(&["button.foreground"]),
            accent_hover: pick(&["button.hoverBackground"]),
            accent_text: pick(&["textLink.foreground"]),
            success: pick(&["terminal.ansiGreen"]),
            danger: pick(&["errorForeground", "editorError.foreground"]),
            warning: pick(&["editorWarning.foreground"]),
            ..Overrides::default()
        },
        fonts: Fonts::default(),
        radius: None,
    })
}

/// The color schemes of a Zed theme family: each of its `themes`, with its `style`. Empty when
/// `json` is not one.
pub(super) fn from_zed_family(json: &Value) -> Vec<ThemeFile> {
    let themes = json.get("themes").and_then(Value::as_array);
    themes
        .into_iter()
        .flatten()
        .filter_map(|theme| {
            let style = theme.get("style")?;
            let surface = first(style, &["editor.background", "background"], None)?;
            let over = Some(surface);
            let pick = |keys: &[&str]| first(style, keys, over);
            let text = pick(&["text", "editor.foreground"])?;
            let muted = pick(&["text.muted"]).unwrap_or_else(|| halfway(text, surface));
            let scheme = match theme.get("appearance").and_then(Value::as_str) {
                Some("light") => Scheme::Light,
                Some(_) => Scheme::Dark,
                None if is_dark(surface) => Scheme::Dark,
                None => Scheme::Light,
            };
            Some(ThemeFile {
                name: theme.get("name")?.as_str()?.to_string(),
                scheme,
                backdrop: None,
                colors: Anchors {
                    surface,
                    text,
                    muted,
                    accent: pick(&["text.accent", "border.focused"]).unwrap_or(text),
                },
                overrides: Overrides {
                    bg_panel: pick(&["panel.background", "surface.background"]),
                    bg_hover: pick(&["element.hover", "ghost_element.hover"]),
                    bg_selected: pick(&["element.selected", "ghost_element.selected"]),
                    bg_elevated: pick(&["elevated_surface.background"]),
                    border: pick(&["border"]),
                    border_strong: pick(&["border.selected"]),
                    text_subtle: pick(&["text.placeholder"]),
                    success: pick(&["success"]),
                    danger: pick(&["error"]),
                    warning: pick(&["warning"]),
                    ..Overrides::default()
                },
                fonts: Fonts::default(),
                radius: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{from_base16, from_color_theme, from_zed_family};
    use crate::core::themes::library::THEMES;
    use patchwork_model::themes::{Color, Scheme};
    use serde_json::json;

    #[test]
    fn a_scheme_with_the_old_code_colors_still_reads() {
        let text = r##"{
            "name": "Old",
            "colors": { "surface": "#000000", "text": "#ffffff", "muted": "#999999", "accent": "#3366ff" },
            "overrides": {
                "border": "#222222",
                "syntax": { "keyword": "#ff0000", "string": "#00ff00", "property": "#0000ff",
                    "ty": "#ffff00", "number": "#00ffff", "comment": "#888888",
                    "function": "#ff00ff", "tag": "#ffffff" }
            }
        }"##;
        let theme = THEMES.parse(text).expect("an old file still reads");
        assert_eq!(theme.overrides.border, Some(Color(0x22_2222)));
        let written = serde_json::to_string(&theme).expect("it writes");
        assert!(!written.contains("syntax"), "{written}");
    }

    #[test]
    fn an_unknown_override_is_still_refused() {
        let text = r##"{
            "name": "Typo",
            "colors": { "surface": "#000000", "text": "#ffffff", "muted": "#999999", "accent": "#3366ff" },
            "overrides": { "bordr": "#222222" }
        }"##;
        let error = THEMES.parse(text).unwrap_err();
        assert!(error.contains("bordr"), "{error}");
    }

    #[test]
    fn a_base16_scheme_reads_as_a_color_scheme() {
        let text = "scheme: \"Paper\"\nbase00: \"f8f8f8\"\nbase01: \"eeeeee\"\nbase04: \"777777\"\n\
                    base05: \"222222\"\nbase0D: \"3366cc\"\n";
        let theme = from_base16(text).expect("a base16 scheme");
        assert_eq!(theme.name, "Paper");
        assert_eq!(theme.scheme, Scheme::Light);
        assert_eq!(theme.colors.surface, Color(0xf8_f8f8));
        assert_eq!(theme.overrides.bg_panel, Some(Color(0xee_eeee)));
    }

    #[test]
    fn a_color_theme_with_token_colors_reads_without_them() {
        let json = json!({
            "name": "Ink",
            "type": "dark",
            "colors": { "editor.background": "#101010", "editor.foreground": "#eeeeee" },
            "tokenColors": [{ "scope": "keyword", "settings": { "foreground": "#ff0000" } }]
        });
        let theme = from_color_theme(&json, "fallback").expect("a color theme");
        assert_eq!(theme.colors.text, Color(0xee_eeee));
    }

    #[test]
    fn a_zed_family_with_syntax_reads_without_it() {
        let json = json!({
            "themes": [{
                "name": "Zed Ink",
                "appearance": "dark",
                "style": {
                    "background": "#101010",
                    "text": "#eeeeee",
                    "syntax": { "keyword": { "color": "#ff0000" } }
                }
            }]
        });
        let themes = from_zed_family(&json);
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].scheme, Scheme::Dark);
    }
}
