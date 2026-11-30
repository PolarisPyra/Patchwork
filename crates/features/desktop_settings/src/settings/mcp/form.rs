//! The form that adds one of Patchwork's MCP servers or changes it: a name, a
//! command line or URL, and its environment or headers. Pasted JSON imports every server in it.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use std::collections::BTreeMap;

use gpui::{AnyElement, Window, div, prelude::*, px};
use patchwork_client::local::core::provider::mcp::{self, McpServer};

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, alert, form_footer, labeled, remove_button};
use patchwork_design_theme::theme;

use crate::settings::mcp::{pairs_text, target};

/// Stands in for a stored value in the editor; saving it keeps the value.
pub const STORED: &str = "••••••";

/// The form's fields share this prefix, so closing it forgets them.
const PREFIX: &str = "mcp-form-";

/// A server being added (`previous` None) or changed, and the form's state.
#[derive(Default)]
pub struct Draft {
    previous: Option<String>,
    server: McpServer,
    name: String,
    line: String,
    pairs: String,
    busy: bool,
    error: Option<String>,
    confirm_remove: bool,
}

impl Draft {
    pub fn edit(previous: Option<String>, name: String, server: McpServer) -> Self {
        let line = if previous.is_some() {
            target(&server)
        } else {
            String::new()
        };
        let pairs = if server.url.is_some() {
            pairs_text(&server.headers, ": ")
        } else {
            pairs_text(&server.env, "=")
        };
        Self {
            previous,
            server,
            name,
            line,
            pairs,
            busy: false,
            error: None,
            confirm_remove: false,
        }
    }

    fn is_url(&self) -> bool {
        let line = self.line.trim().to_lowercase();
        line.starts_with("http://") || line.starts_with("https://")
    }

    fn is_json(&self) -> bool {
        self.line.trim().starts_with('{')
    }
}

/// Splits a command line into words, honoring quotes and backslashes.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && quote != Some('\'') && chars.peek().is_some() {
            word.get_or_insert_default().extend(chars.next());
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            } else {
                word.get_or_insert_default().push(c);
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
            word.get_or_insert_default();
        } else if c.is_whitespace() {
            out.extend(word.take());
        } else {
            word.get_or_insert_default().push(c);
        }
    }
    out.extend(word);
    out
}

fn parse_pairs(text: &str, sep: char) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let at = line.find(sep).filter(|&at| at > 0)?;
            let value = line[at + 1..].trim();
            // An empty value keeps the stored one.
            let value = if value == STORED { "" } else { value };
            Some((line[..at].trim().to_string(), value.to_string()))
        })
        .collect()
}

/// The servers in pasted JSON: an `mcpServers` or `servers` map, a bare map of servers, or one
/// server, which takes `name`.
fn parse_servers(text: &str, name: &str) -> Result<Vec<(String, McpServer)>, String> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let obj = json.as_object().ok_or("That JSON is not an object")?;
    let map = obj
        .get("mcpServers")
        .or_else(|| obj.get("servers"))
        .unwrap_or(&json);
    let is_server = |v: &serde_json::Value| v.get("command").is_some() || v.get("url").is_some();
    let read = |v: &serde_json::Value| -> Result<McpServer, String> {
        serde_json::from_value(v.clone())
            .map(clean)
            .map_err(|e| e.to_string())
    };
    if is_server(map) {
        if name.trim().is_empty() {
            return Err("Give the server a name".into());
        }
        return Ok(vec![(name.trim().to_string(), read(map)?)]);
    }
    let entries: Vec<(String, McpServer)> = map
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| is_server(v))
        .map(|(n, v)| read(v).map(|s| (n.clone(), s)))
        .collect::<Result<_, _>>()?;
    if entries.is_empty() {
        return Err("No servers with a command or URL in that JSON".into());
    }
    Ok(entries)
}

/// Only the fields Patchwork reads; other clients add their own, such as `type`.
fn clean(s: McpServer) -> McpServer {
    if s.url.is_some() {
        McpServer {
            url: s.url,
            headers: s.headers,
            disabled: s.disabled,
            ..Default::default()
        }
    } else {
        McpServer {
            command: s.command,
            args: s.args,
            env: s.env,
            disabled: s.disabled,
            ..Default::default()
        }
    }
}

impl SettingsDialog {
    pub(super) fn open_mcp_form(
        &mut self,
        draft: Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus_name = draft.name.is_empty();
        // Back comes back to the list or page where it was left.
        self.remember_scroll();
        // A new form replaces the one Back set aside.
        self.mcp.set_aside = None;
        self.drop_fields(PREFIX);
        self.mcp.editing = Some(draft);
        self.mcp.error = None;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        // The name takes focus while it is empty, as the web form's `autoFocus` does.
        let _ = render(self, window, cx);
        if focus_name && let Some(focus) = self.field_focus(&format!("{PREFIX}name"), cx) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Whether the server form is open, and if so whether it is saving.
    pub(in crate::settings) fn mcp_form(&self) -> Option<bool> {
        self.mcp.editing.as_ref().map(|d| d.busy)
    }

    /// The form's title, as the breadcrumb shows it.
    pub(in crate::settings) fn mcp_form_title(&self) -> String {
        match self.mcp.editing.as_ref().and_then(|d| d.previous.as_ref()) {
            Some(name) => format!("Edit {name}"),
            None => "Add server".into(),
        }
    }

    /// Closes the form, as Back does, keeping its draft for Forward to open again.
    pub(in crate::settings) fn set_mcp_form_aside(&mut self, cx: &mut Context<Self>) {
        self.mcp.set_aside = self.mcp.editing.take();
        self.close_mcp_form(cx);
    }

    /// Opens the form set aside by Back again, as it was left.
    pub(in crate::settings) fn reopen_mcp_form(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.mcp.set_aside.take() else {
            return;
        };
        self.drop_fields(PREFIX);
        self.mcp.editing = Some(draft);
        self.mcp.error = None;
        cx.notify();
    }

    /// Escape closes the open form, unless it is saving. False when no form is open.
    pub(crate) fn cancel_mcp_form(&mut self, cx: &mut Context<Self>) -> bool {
        match &self.mcp.editing {
            None => return false,
            Some(draft) if draft.busy => {}
            Some(_) => self.close_mcp_form(cx),
        }
        true
    }

    fn close_mcp_form(&mut self, cx: &mut Context<Self>) {
        self.mcp.editing = None;
        self.drop_fields(PREFIX);
        self.reload_mcp(cx);
        cx.notify();
    }

    fn save_mcp_form(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.mcp.editing.as_mut() else {
            return;
        };
        let (name, previous) = (draft.name.clone(), draft.previous.clone());
        let work: Result<Vec<(String, McpServer)>, String> = if draft.is_json() {
            parse_servers(&draft.line, &name)
        } else {
            let mut server = if draft.is_url() {
                McpServer {
                    url: Some(draft.line.trim().to_string()),
                    headers: parse_pairs(&draft.pairs, ':'),
                    ..Default::default()
                }
            } else {
                let mut words = words(&draft.line).into_iter();
                McpServer {
                    command: words.next(),
                    args: words.collect(),
                    env: parse_pairs(&draft.pairs, '='),
                    ..Default::default()
                }
            };
            server.disabled = draft.server.disabled;
            server
                .disabled_tools
                .clone_from(&draft.server.disabled_tools);
            server.share = draft.server.share;
            Ok(vec![(name, server)])
        };
        let json = draft.is_json();
        draft.busy = true;
        draft.error = None;
        self.run(
            move || {
                for (i, (name, server)) in work?.into_iter().enumerate() {
                    // An import adds servers; only a single server renames the one it edits.
                    let previous = if json || i > 0 {
                        None
                    } else {
                        previous.clone()
                    };
                    mcp::save(&name, previous, server)?;
                }
                Ok::<(), patchwork_client::local::core::Error>(())
            },
            |d, out, cx| match out {
                Ok(()) => d.close_mcp_form(cx),
                Err(e) => {
                    if let Some(draft) = &mut d.mcp.editing {
                        draft.busy = false;
                        draft.error = Some(e.to_string());
                    }
                }
            },
            cx,
        );
    }

    fn remove_mcp_server(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.mcp.editing.as_mut() else {
            return;
        };
        let name = draft.previous.clone().unwrap_or_else(|| draft.name.clone());
        draft.busy = true;
        self.run(
            move || mcp::remove(&name),
            |d, out, cx| match out {
                Ok(()) => d.close_mcp_form(cx),
                Err(e) => {
                    if let Some(draft) = &mut d.mcp.editing {
                        draft.busy = false;
                        draft.error = Some(e.to_string());
                    }
                }
            },
            cx,
        );
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let Some(draft) = d.mcp.editing.as_ref() else {
        return div().into_any_element();
    };
    let (name, line, pairs) = (draft.name.clone(), draft.line.clone(), draft.pairs.clone());
    let (is_url, is_json, busy, editing) = (
        draft.is_url(),
        draft.is_json(),
        draft.busy,
        draft.previous.is_some(),
    );
    let (error, confirm) = (draft.error.clone(), draft.confirm_remove);
    let field_kind = FieldKind {
        live: true,
        ..Default::default()
    };
    let set = |f: fn(&mut Draft, String)| {
        move |d: &mut SettingsDialog, text: String, cx: &mut Context<SettingsDialog>| {
            if let Some(draft) = &mut d.mcp.editing {
                f(draft, text);
            }
            cx.notify();
        }
    };

    let name_field = d.field(
        format!("{PREFIX}name"),
        "Name",
        &name,
        "",
        field_kind,
        set(|draft, text| draft.name = text),
        window,
        cx,
    );
    // Pasted JSON gets a taller field, which takes over the text and the focus.
    let (line_key, other_key) = if is_json {
        (format!("{PREFIX}json"), format!("{PREFIX}line"))
    } else {
        (format!("{PREFIX}line"), format!("{PREFIX}json"))
    };
    let switched = d
        .field_focus(&other_key, cx)
        .is_some_and(|f| f.is_focused(window));
    if switched {
        d.drop_fields(&line_key);
    }
    let line_field = d.field(
        line_key.clone(),
        if is_json { "JSON" } else { "Command or URL" },
        &line,
        if is_json {
            ""
        } else {
            r#"npx -y @playwright/mcp@latest, https://…, or {"mcpServers": …}"#
        },
        FieldKind {
            live: true,
            mono: true,
            lines: is_json,
            ..Default::default()
        },
        set(|draft, text| draft.line = text),
        window,
        cx,
    );
    if switched {
        d.drop_fields(&other_key);
        if let Some(focus) = d.field_focus(&line_key, cx) {
            window.focus(&focus, cx);
        }
    }
    let pairs_field = (!is_json).then(|| {
        d.field(
            format!("{PREFIX}pairs"),
            if is_url { "Headers" } else { "Environment" },
            &pairs,
            if is_url {
                "Authorization: Bearer …"
            } else {
                "API_KEY=…"
            },
            FieldKind {
                live: true,
                mono: true,
                lines: true,
                ..Default::default()
            },
            set(|draft, text| draft.pairs = text),
            window,
            cx,
        )
    });

    let can_save = !busy && !line.trim().is_empty() && (is_json || !name.trim().is_empty());
    let muted = t.text_muted;
    div()
        .flex()
        .flex_col()
        .gap_3()
        .py_2p5()
        .child(labeled("Name", name_field, muted))
        .child(labeled(
            if is_json { "JSON" } else { "Command or URL" },
            if is_json {
                line_field.min_h(px(160.))
            } else {
                line_field
            },
            muted,
        ))
        .children(pairs_field.map(|f| {
            labeled(
                if is_url { "Headers" } else { "Environment" },
                f.min_h_20(),
                muted,
            )
        }))
        .children(error.map(|e| alert("mcp-form-error", e).pt_0()))
        .child(
            form_footer(&t)
                .child(
                    patchwork_design_theme::button("mcp-form-save")
                        .primary()
                        .small()
                        .disabled(!can_save)
                        .accessibility_label("Save")
                        .loading(busy)
                        .label(if is_json { "Import" } else { "Save" })
                        .when(can_save, |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.save_mcp_form(cx)))
                        }),
                )
                .child(
                    patchwork_design_theme::button("mcp-form-cancel")
                        .small()
                        .disabled(busy)
                        .label("Cancel")
                        .when(!busy, |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.close_mcp_form(cx)))
                        }),
                )
                .when(editing, |row| {
                    let click =
                        |d: &mut SettingsDialog, confirm, cx: &mut Context<SettingsDialog>| {
                            if confirm {
                                d.remove_mcp_server(cx);
                            } else if let Some(draft) = &mut d.mcp.editing {
                                draft.confirm_remove = true;
                                cx.notify();
                            }
                        };
                    let remove =
                        remove_button("mcp-form-remove", "Remove server", confirm, busy, click, cx);
                    row.child(remove.ml_auto())
                }),
        )
        .into_any_element()
}
