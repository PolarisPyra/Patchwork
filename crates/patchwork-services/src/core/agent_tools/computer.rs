//! The computer tools: screenshots of the person's screen, and the pointer and keyboard,
//! each asked for first unless the chat has full access.
//!
//! They drive what the desktop offers: `grim`, `spectacle`, `gnome-screenshot` or
//! `ImageMagick`'s `import` for the screen, and `ydotool` or `xdotool` for input.

// Rust guideline compliant 2026-10-09

use patchwork_domain::chats::{CardKind, ToolCard};
use serde_json::{Value, json};

use super::{Cx, open, required, row, spec, text};
use crate::core::Error;

const SCREENSHOT: &str = "computer_screenshot";
const CLICK: &str = "computer_click";
const MOVE: &str = "computer_move";
const TYPE: &str = "computer_type";
const KEY: &str = "computer_key";
const SCROLL: &str = "computer_scroll";
const ACTIONS: &str = "computer_actions";

/// Whether `program` is on PATH.
fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

/// Runs `program` with `args`, failing with what it printed.
fn run(program: &str, args: &[String]) -> Result<(), Error> {
    let out = crate::platform::command(program)
        .args(args)
        .output()
        .map_err(|e| format!("Could not run {program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into())
    }
}

/// The input tool this desktop has.
fn input() -> Result<&'static str, Error> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if wayland && has("ydotool") {
        return Ok("ydotool");
    }
    if has("xdotool") {
        return Ok("xdotool");
    }
    if has("ydotool") {
        return Ok("ydotool");
    }
    Err(
        "Install xdotool, or ydotool on Wayland, to let the agent use the pointer and keyboard"
            .into(),
    )
}

/// Takes a screenshot of the whole screen to `path`.
fn capture(path: &std::path::Path) -> Result<(), Error> {
    let to = path.to_string_lossy().into_owned();
    let tries: [(&str, Vec<String>); 4] = [
        ("grim", vec![to.clone()]),
        (
            "spectacle",
            vec![
                "-b".into(),
                "-n".into(),
                "-f".into(),
                "-o".into(),
                to.clone(),
            ],
        ),
        ("gnome-screenshot", vec!["-f".into(), to.clone()]),
        ("import", vec!["-window".into(), "root".into(), to]),
    ];
    let mut last = String::from("Install grim, spectacle or ImageMagick to take screenshots");
    for (program, args) in tries {
        if !has(program) {
            continue;
        }
        match run(program, &args) {
            Ok(()) if path.is_file() => return Ok(()),
            Ok(()) => last = format!("{program} saved nothing"),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last.into())
}

/// The arguments that move the pointer to `x`, `y`.
fn move_args(tool: &str, x: i64, y: i64) -> Vec<String> {
    if tool == "ydotool" {
        vec![
            "mousemove".into(),
            "--absolute".into(),
            "-x".into(),
            x.to_string(),
            "-y".into(),
            y.to_string(),
        ]
    } else {
        vec!["mousemove".into(), x.to_string(), y.to_string()]
    }
}

/// The arguments that click the mouse button `button` (left, right, middle) `count` times.
fn click_args(tool: &str, button: &str, count: u64) -> Vec<String> {
    if tool == "ydotool" {
        let code = match button {
            "right" => "0xC1",
            "middle" => "0xC2",
            _ => "0xC0",
        };
        vec![
            "click".into(),
            "--repeat".into(),
            count.to_string(),
            code.into(),
        ]
    } else {
        let code = match button {
            "right" => "3",
            "middle" => "2",
            _ => "1",
        };
        vec![
            "click".into(),
            "--repeat".into(),
            count.to_string(),
            code.into(),
        ]
    }
}

/// The arguments that press (`down`) or release the mouse button `button`.
pub(super) fn press_args(tool: &str, button: &str, down: bool) -> Vec<String> {
    if tool == "ydotool" {
        // ydotool sets bit 0x40 for down and 0x80 for up on the button's number.
        let number = match button {
            "right" => 1,
            "middle" => 2,
            _ => 0,
        };
        let code = number | if down { 0x40 } else { 0x80 };
        vec!["click".into(), format!("{code:#04X}")]
    } else {
        let code = match button {
            "right" => "3",
            "middle" => "2",
            _ => "1",
        };
        let verb = if down { "mousedown" } else { "mouseup" };
        vec![verb.into(), code.into()]
    }
}

/// The button a step names, left when it names none.
fn button(action: &Value) -> &str {
    match text(action, "button") {
        "" => "left",
        b => b,
    }
}

/// Runs one step: `{"action": "click", "x": 10, "y": 20}` and the like.
fn step(action: &Value) -> Result<String, Error> {
    let tool = input()?;
    let point = || -> Option<(i64, i64)> {
        Some((
            action["x"].as_f64()?.round() as i64,
            action["y"].as_f64()?.round() as i64,
        ))
    };
    match required(action, "action")? {
        "move" => {
            let (x, y) = point().ok_or("Give x and y")?;
            run(tool, &move_args(tool, x, y))?;
            Ok(format!("Moved to {x}, {y}"))
        }
        "click" | "double_click" | "right_click" => {
            if let Some((x, y)) = point() {
                run(tool, &move_args(tool, x, y))?;
            }
            let kind = text(action, "action");
            let button = if kind == "right_click" {
                "right"
            } else {
                button(action)
            };
            let count = if kind == "double_click" {
                2
            } else {
                super::number(action, "count", 1).clamp(1, 3)
            };
            run(tool, &click_args(tool, button, count))?;
            Ok(format!("Clicked {button} {count} times"))
        }
        "type" => {
            let typed = required(action, "text")?;
            let args = if tool == "ydotool" {
                vec!["type".into(), "--".into(), typed.into()]
            } else {
                vec![
                    "type".into(),
                    "--delay".into(),
                    "12".into(),
                    "--".into(),
                    typed.into(),
                ]
            };
            run(tool, &args)?;
            Ok(format!(
                "Typed {}",
                super::count(typed.chars().count(), "character", "characters")
            ))
        }
        "key" => {
            let keys = required(action, "keys")?;
            if tool == "ydotool" {
                return Err("ydotool takes key codes; install xdotool for named keys".into());
            }
            run(tool, &["key".into(), "--".into(), keys.into()])?;
            Ok(format!("Pressed {keys}"))
        }
        "scroll" => {
            if let Some((x, y)) = point() {
                run(tool, &move_args(tool, x, y))?;
            }
            let amount = super::number(action, "amount", 3).clamp(1, 30);
            if tool == "ydotool" {
                let (dx, dy) = match text(action, "direction") {
                    "up" => ("0".to_string(), amount.to_string()),
                    "left" => (format!("-{amount}"), "0".to_string()),
                    "right" => (amount.to_string(), "0".to_string()),
                    _ => ("0".to_string(), format!("-{amount}")),
                };
                run(
                    tool,
                    &[
                        "mousemove".into(),
                        "--wheel".into(),
                        "-x".into(),
                        dx,
                        "-y".into(),
                        dy,
                    ],
                )?;
            } else {
                let button = match text(action, "direction") {
                    "up" => "4",
                    "left" => "6",
                    "right" => "7",
                    _ => "5",
                };
                run(
                    tool,
                    &[
                        "click".into(),
                        "--repeat".into(),
                        amount.to_string(),
                        button.into(),
                    ],
                )?;
            }
            Ok(format!(
                "Scrolled {}",
                match text(action, "direction") {
                    "" => "down",
                    d => d,
                }
            ))
        }
        "mouse_down" | "mouse_up" => {
            if let Some((x, y)) = point() {
                run(tool, &move_args(tool, x, y))?;
            }
            let down = text(action, "action") == "mouse_down";
            run(tool, &press_args(tool, button(action), down))?;
            Ok(format!(
                "{} the {} button",
                if down { "Pressed" } else { "Released" },
                button(action)
            ))
        }
        "drag" => {
            let (x, y) = point().ok_or("Give x and y to drag from")?;
            let to = (
                action["to_x"].as_f64().ok_or("Give to_x and to_y")?.round() as i64,
                action["to_y"].as_f64().ok_or("Give to_x and to_y")?.round() as i64,
            );
            run(tool, &move_args(tool, x, y))?;
            run(tool, &press_args(tool, button(action), true))?;
            std::thread::sleep(std::time::Duration::from_millis(60));
            let moved = run(tool, &move_args(tool, to.0, to.1));
            std::thread::sleep(std::time::Duration::from_millis(60));
            // Release even when the move failed, so the button is never left held.
            run(tool, &press_args(tool, button(action), false))?;
            moved?;
            Ok(format!("Dragged from {x}, {y} to {}, {}", to.0, to.1))
        }
        "hold_key" => {
            let keys = required(action, "keys")?;
            if tool == "ydotool" {
                return Err("ydotool takes key codes; install xdotool for named keys".into());
            }
            let ms = super::number(action, "ms", 500).min(10_000);
            run(tool, &["keydown".into(), "--".into(), keys.into()])?;
            std::thread::sleep(std::time::Duration::from_millis(ms));
            run(tool, &["keyup".into(), "--".into(), keys.into()])?;
            Ok(format!("Held {keys} for {ms} ms"))
        }
        "cursor_position" => {
            if tool == "ydotool" {
                return Err("ydotool cannot tell where the pointer is; install xdotool".into());
            }
            let out = crate::platform::command(tool)
                .args(["getmouselocation", "--shell"])
                .output()
                .map_err(|e| format!("Could not run {tool}: {e}"))?;
            let said = String::from_utf8_lossy(&out.stdout);
            let field = |name: &str| {
                said.lines()
                    .find_map(|l| l.strip_prefix(name))
                    .unwrap_or("?")
                    .trim()
                    .to_string()
            };
            Ok(format!(
                "The pointer is at {}, {}",
                field("X="),
                field("Y=")
            ))
        }
        "wait" => {
            std::thread::sleep(std::time::Duration::from_millis(
                super::number(action, "ms", 500).min(10_000),
            ));
            Ok("Waited".into())
        }
        other => Err(format!("No action {other}").into()),
    }
}

/// The part of the screen a screenshot keeps, when `args` gives one: x, y, width, height.
pub(super) fn region(args: &Value) -> Option<(u32, u32, u32, u32)> {
    let side = |key: &str| {
        args[key]
            .as_f64()
            .filter(|v| *v >= 0.0)
            .map(|v| v.round() as u32)
    };
    let (w, h) = (side("width")?, side("height")?);
    (w > 0 && h > 0).then(|| (side("x").unwrap_or(0), side("y").unwrap_or(0), w, h))
}

fn screenshot(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    cx.confirm(
        "Take a screenshot of your screen?",
        "The agent will see everything on your screen now.",
    )?;
    let path = cx
        .out_dir("screenshots")?
        .join(format!("screen-{}.png", crate::core::system::now_ms()));
    capture(&path)?;
    if let Some((x, y, w, h)) = region(args) {
        let mut full =
            image::open(&path).map_err(|e| format!("Could not read the screenshot: {e}"))?;
        if x >= full.width() || y >= full.height() {
            return Err(format!(
                "The screen is {} by {}; that part is outside it",
                full.width(),
                full.height()
            )
            .into());
        }
        full.crop(x, y, w, h)
            .save(&path)
            .map_err(|e| format!("Could not save the zoomed screenshot: {e}"))?;
    }
    let size = image::image_dimensions(&path)
        .map(|(w, h)| format!("{w} by {h}"))
        .unwrap_or_default();
    let title = if region(args).is_some() {
        "Part of the screen"
    } else {
        "Screen"
    };
    Ok(ToolCard::new(CardKind::Image, title)
        .image(path.to_string_lossy())
        .row(row(size, path.to_string_lossy()))
        .action(open("Open", &path))
        .data(json!({"path": path}))
        .to_json())
}

fn actions(cx: &Cx<'_>, steps: &[Value], title: &str) -> Result<String, Error> {
    let said: Vec<String> = steps
        .iter()
        .map(|s| {
            format!(
                "{} {}",
                text(s, "action"),
                [text(s, "text"), text(s, "keys")].concat()
            )
        })
        .collect();
    cx.confirm(title, &said.join("\n"))?;
    let mut done = Vec::new();
    for s in steps {
        if (cx.stopped)() {
            break;
        }
        done.push(step(s)?);
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    Ok(done.join("\n"))
}

pub(super) fn tools() -> Vec<Value> {
    let x = json!({"type": "number", "description": "Screen pixels from the left, as in the last screenshot"});
    let y = json!({"type": "number", "description": "Screen pixels from the top"});
    vec![
        spec(
            SCREENSHOT,
            "Take a screenshot of the person's screen, after they allow it. Give width and height, with x and y for the top left corner, to keep only that part, as a zoom.",
            json!({"x": x, "y": y, "width": {"type": "number"}, "height": {"type": "number"}}),
            &[],
        ),
        spec(
            CLICK,
            "Click on the person's screen, after they allow it.",
            json!({"x": x, "y": y, "button": {"type": "string", "enum": ["left", "right", "middle"]}, "count": {"type": "integer"}}),
            &["x", "y"],
        ),
        spec(
            MOVE,
            "Move the pointer on the person's screen.",
            json!({"x": x, "y": y}),
            &["x", "y"],
        ),
        spec(
            TYPE,
            "Type text into what has focus on the person's screen.",
            json!({"text": {"type": "string"}}),
            &["text"],
        ),
        spec(
            KEY,
            "Press keys on the person's computer, such as Return, ctrl+s or alt+Tab.",
            json!({"keys": {"type": "string"}}),
            &["keys"],
        ),
        spec(
            SCROLL,
            "Scroll the person's screen.",
            json!({"x": x, "y": y, "direction": {"type": "string", "enum": ["up", "down", "left", "right"]}, "amount": {"type": "integer"}}),
            &[],
        ),
        spec(
            ACTIONS,
            "Do several steps on the person's screen at once, asked for together: move, click, double_click, right_click, mouse_down, mouse_up, drag (from x, y to to_x, to_y), type, key, hold_key (keys for ms), scroll, cursor_position and wait. Clicks take button and count; count 3 is a triple click.",
            json!({
                "steps": {"type": "array", "items": {"type": "object", "properties": {"action": {"type": "string"}, "x": {"type": "number"}, "y": {"type": "number"}, "to_x": {"type": "number"}, "to_y": {"type": "number"}, "button": {"type": "string", "enum": ["left", "right", "middle"]}, "count": {"type": "integer"}, "text": {"type": "string"}, "keys": {"type": "string"}, "direction": {"type": "string"}, "ms": {"type": "integer"}}, "required": ["action"]}},
            }),
            &["steps"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    let one = |action: &str| {
        let mut step = args.clone();
        step["action"] = Value::from(action);
        vec![step]
    };
    Some(match tool {
        SCREENSHOT => screenshot(cx, args),
        CLICK => actions(cx, &one("click"), "Click on your screen?"),
        MOVE => actions(cx, &one("move"), "Move the pointer?"),
        TYPE => actions(cx, &one("type"), "Type on your computer?"),
        KEY => actions(cx, &one("key"), "Press keys on your computer?"),
        SCROLL => actions(cx, &one("scroll"), "Scroll your screen?"),
        ACTIONS => {
            let steps = args["steps"].as_array().cloned().unwrap_or_default();
            if steps.is_empty() {
                Err("Give steps".into())
            } else {
                actions(cx, &steps, "Use your computer?")
            }
        }
        _ => return None,
    })
}
