use std::fmt::Write;

use loom_core::ElementKind;

/// The node id that stands for the page's container element.
pub const ROOT: u64 = 0;
/// The attribute that names the Loom kind an element was made for.
pub const KIND_ATTRIBUTE: &str = "data-loom-kind";

/// One DOM mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomCommand {
    Create {
        node: u64,
        tag: &'static str,
    },
    SetAttribute {
        node: u64,
        name: String,
        value: String,
    },
    RemoveAttribute {
        node: u64,
        name: String,
    },
    SetText {
        node: u64,
        text: String,
    },
    ClearText {
        node: u64,
    },
    /// Puts `node` under `parent` before `before`, or last when there is none, moving it if it
    /// is already in place elsewhere, as `insertBefore` does.
    InsertBefore {
        parent: u64,
        node: u64,
        before: Option<u64>,
    },
    Remove {
        node: u64,
    },
}

/// The tag a kind of element becomes.
#[must_use]
pub fn tag_for(kind: ElementKind) -> &'static str {
    match kind {
        ElementKind::Text => "span",
        ElementKind::Image => "img",
        ElementKind::Input => "input",
        ElementKind::Canvas => "canvas",
        ElementKind::Media => "video",
        ElementKind::View
        | ElementKind::Stack
        | ElementKind::Flow
        | ElementKind::Scroll
        | ElementKind::List
        | ElementKind::Navigator
        | ElementKind::Overlay => "div",
    }
}

/// The attribute a property becomes.
#[must_use]
pub fn attribute_for(prop: &str) -> String {
    match prop {
        "label" => "aria-label".to_owned(),
        "src" | "value" | "placeholder" | "role" => prop.to_owned(),
        _ => format!("data-{prop}"),
    }
}

/// The property an attribute came from, if it came from one.
#[must_use]
pub fn prop_for(attribute: &str) -> Option<String> {
    match attribute {
        KIND_ATTRIBUTE => None,
        "aria-label" => Some("label".to_owned()),
        "src" | "value" | "placeholder" | "role" => Some(attribute.to_owned()),
        _ => attribute.strip_prefix("data-").map(str::to_owned),
    }
}

fn json_string(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl DomCommand {
    /// The command as a JSON object with an `op` field naming it.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let field = |out: &mut String, name: &str, value: &str| {
            out.push(',');
            json_string(out, name);
            out.push(':');
            json_string(out, value);
        };
        let (op, node) = match self {
            Self::Create { node, .. } => ("create", node),
            Self::SetAttribute { node, .. } => ("setAttribute", node),
            Self::RemoveAttribute { node, .. } => ("removeAttribute", node),
            Self::SetText { node, .. } => ("setText", node),
            Self::ClearText { node } => ("clearText", node),
            Self::InsertBefore { node, .. } => ("insertBefore", node),
            Self::Remove { node } => ("remove", node),
        };
        let _ = write!(out, "{{\"op\":\"{op}\",\"node\":{node}");
        match self {
            Self::Create { tag, .. } => field(&mut out, "tag", tag),
            Self::SetAttribute { name, value, .. } => {
                field(&mut out, "name", name);
                field(&mut out, "value", value);
            }
            Self::RemoveAttribute { name, .. } => field(&mut out, "name", name),
            Self::SetText { text, .. } => field(&mut out, "text", text),
            Self::InsertBefore { parent, before, .. } => {
                let before = before.map_or_else(|| "null".to_owned(), |b| b.to_string());
                let _ = write!(out, ",\"parent\":{parent},\"before\":{before}");
            }
            Self::ClearText { .. } | Self::Remove { .. } => {}
        }
        out.push('}');
        out
    }
}

/// The commands as a JSON array.
#[must_use]
pub fn commands_to_json(commands: &[DomCommand]) -> String {
    let body: Vec<String> = commands.iter().map(DomCommand::to_json).collect();
    format!("[{}]", body.join(","))
}

#[cfg(test)]
mod tests {
    use loom_core::ElementKind;

    use super::{DomCommand, attribute_for, commands_to_json, prop_for, tag_for};

    #[test]
    fn props_and_attributes_map_both_ways() {
        for prop in ["label", "src", "gap", "font_size", "role"] {
            assert_eq!(prop_for(&attribute_for(prop)).as_deref(), Some(prop));
        }
        assert_eq!(attribute_for("label"), "aria-label");
        assert_eq!(prop_for("data-loom-kind"), None);
        assert_eq!(prop_for("class"), None);
        assert_eq!(tag_for(ElementKind::Text), "span");
        assert_eq!(tag_for(ElementKind::Stack), "div");
    }

    #[test]
    fn commands_serialize_to_escaped_json() {
        let json = commands_to_json(&[
            DomCommand::Create {
                node: 1,
                tag: "span",
            },
            DomCommand::SetText {
                node: 1,
                text: "say \"hi\"\n\u{1}".to_owned(),
            },
            DomCommand::InsertBefore {
                parent: 0,
                node: 1,
                before: None,
            },
            DomCommand::Remove { node: 1 },
        ]);
        assert_eq!(
            json,
            r#"[{"op":"create","node":1,"tag":"span"},{"op":"setText","node":1,"text":"say \"hi\"\n\u0001"},{"op":"insertBefore","node":1,"parent":0,"before":null},{"op":"remove","node":1}]"#
        );
    }
}
