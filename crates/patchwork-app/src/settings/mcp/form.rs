//! The form that adds one of Patchwork's MCP servers or changes it: a name, a
//! command line or URL, and its environment or headers. Pasted JSON imports every server in it.

use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use std::collections::BTreeMap;

use gpui::{AnyElement, Window, div, prelude::*, px};
use patchwork_client::local::core::mcp::{self, McpServer};

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, alert, form_footer, labeled, remove_button};
use patchwork_ui::theme;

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
    cwd: String,
    timeout: String,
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
        let cwd = server.cwd.clone().unwrap_or_default();
        let timeout = server
            .timeout_secs
            .map(|secs| secs.to_string())
            .unwrap_or_default();
        Self {
            previous,
            server,
            name,
            line,
            pairs,
            cwd,
            timeout,
            busy: false,
            error: None,
            confirm_remove: false,
        }
    }

    fn is_url(&self) -> bool {
        let line = self.line.trim().to_lowercase();
        line.starts_with("http://") || line.starts_with("https://")
    }

    fn is_import(&self) -> bool {
        let trimmed = self.line.trim_start();
        trimmed.starts_with(['{', '[']) || trimmed.starts_with("//") || trimmed.starts_with("/*")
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
        let timeout_secs = if draft.is_import() || draft.timeout.trim().is_empty() {
            None
        } else if let Ok(secs) = draft.timeout.trim().parse::<u64>() {
            Some(secs)
        } else {
            draft.error = Some("Timeout must be a whole number of seconds".into());
            cx.notify();
            return;
        };
        let work = if draft.is_import() {
            None
        } else {
            let mut server = if draft.is_url() {
                McpServer {
                    url: Some(draft.line.trim().to_string()),
                    headers: parse_pairs(&draft.pairs, ':'),
                    timeout_secs,
                    ..Default::default()
                }
            } else {
                let mut words = words(&draft.line).into_iter();
                let cwd = draft.cwd.trim();
                McpServer {
                    command: words.next(),
                    args: words.collect(),
                    env: parse_pairs(&draft.pairs, '='),
                    cwd: (!cwd.is_empty()).then(|| cwd.to_string()),
                    timeout_secs,
                    ..Default::default()
                }
            };
            server.disabled = draft.server.disabled;
            server
                .disabled_tools
                .clone_from(&draft.server.disabled_tools);
            server.share = draft.server.share;
            server
                .session_providers
                .clone_from(&draft.server.session_providers);
            Some(server)
        };
        let source = draft.line.clone();
        draft.busy = true;
        draft.error = None;
        self.run(
            move || {
                let json = work.is_none();
                let entries = match work {
                    Some(server) => vec![(name, server)],
                    None => mcp::client::parse_servers(&source, &name)?,
                };
                for (i, (name, server)) in entries.into_iter().enumerate() {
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
    let (name, line, pairs, cwd, timeout) = (
        draft.name.clone(),
        draft.line.clone(),
        draft.pairs.clone(),
        draft.cwd.clone(),
        draft.timeout.clone(),
    );
    let (is_url, is_import, busy, editing) = (
        draft.is_url(),
        draft.is_import(),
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
    let (line_key, other_key) = if is_import {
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
        if is_import {
            "JSON or TOML"
        } else {
            "Command or URL"
        },
        &line,
        if is_import {
            ""
        } else {
            r#"npx -y @playwright/mcp@latest, https://…, or {"mcpServers": …}"#
        },
        FieldKind {
            live: true,
            mono: true,
            lines: is_import,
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
    let pairs_field = (!is_import).then(|| {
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

    let cwd_field = (!is_import && !is_url).then(|| {
        d.field(
            format!("{PREFIX}cwd"),
            "Working directory",
            &cwd,
            "Optional path",
            FieldKind {
                live: true,
                mono: true,
                ..Default::default()
            },
            set(|draft, text| draft.cwd = text),
            window,
            cx,
        )
    });
    let timeout_field = (!is_import).then(|| {
        d.field(
            format!("{PREFIX}timeout"),
            "Tool timeout (seconds)",
            &timeout,
            "600",
            FieldKind {
                live: true,
                mono: true,
                ..Default::default()
            },
            set(|draft, text| draft.timeout = text),
            window,
            cx,
        )
    });

    let can_save = !busy && !line.trim().is_empty() && (is_import || !name.trim().is_empty());
    let muted = t.text_muted;
    div()
        .flex()
        .flex_col()
        .gap_3()
        .py_2p5()
        .child(labeled("Name", name_field, muted))
        .child(labeled(
            if is_import {
                "JSON or TOML"
            } else {
                "Command or URL"
            },
            if is_import {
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
        .children(cwd_field.map(|f| labeled("Working directory", f, muted)))
        .children(timeout_field.map(|f| labeled("Tool timeout (seconds)", f, muted)))
        .children(error.map(|e| alert("mcp-form-error", e).pt_0()))
        .child(
            form_footer(&t)
                .child(
                    patchwork_ui::action_button("mcp-form-save")
                        .primary()
                        .disabled(!can_save)
                        .accessibility_label("Save")
                        .loading(busy)
                        .label(if is_import { "Import" } else { "Save" })
                        .when(can_save, |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.save_mcp_form(cx)))
                        }),
                )
                .child(
                    patchwork_ui::action_button("mcp-form-cancel")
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
