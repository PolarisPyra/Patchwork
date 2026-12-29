//! Reloading the servers, running a server action, and opening a client's config.

use std::time::Duration;
use gpui::Context;
use patchwork_client::local::core::mcp::{self, McpServer, clis};
use crate::settings::SettingsDialog;
use crate::settings::mcp::Client;

/// How many seconds a notice such as "Signed in" shows.
const NOTICE_FOR: u64 = 5;

impl SettingsDialog {
    pub(super) fn reload_mcp(&mut self, cx: &mut Context<Self>) {
        if self.mcp.saving {
            return;
        }
        let projects = self.settings.projects.clone();
        let generation = self.mcp.reload_gen;
        self.run(
            move || (mcp::list(), clis::list(&projects), mcp::tool_budget()),
            move |d, (own, cli, budget), cx| {
                if d.mcp.reload_gen != generation || d.mcp.saving {
                    return;
                }
                let busy = own.iter().any(|s| s.status == "starting")
                    || cli
                        .iter()
                        .any(|g| g.servers.iter().any(|s| s.status == "listing"));
                d.mcp.servers = Some(own);
                d.mcp.clis = cli;
                d.mcp.budget = Some(budget);
                if busy && !d.mcp.polling {
                    d.mcp.polling = true;
                    patchwork_ui::tasks::after(cx, Duration::from_secs(1), |d, cx| {
                        d.mcp.polling = false;
                        d.reload_mcp(cx);
                    });
                }
            },
            cx,
        );
    }

    pub(super) fn enqueue_mcp_save(
        &mut self,
        name: String,
        server: McpServer,
        cx: &mut Context<Self>,
    ) {
        self.mcp.reload_gen = self.mcp.reload_gen.wrapping_add(1);
        if let Some((_, queued)) = self.mcp.pending_saves.iter_mut().find(|(n, _)| *n == name) {
            *queued = server;
        } else {
            self.mcp.pending_saves.push_back((name, server));
        }
        if !self.mcp.saving {
            self.drain_mcp_saves(cx);
        }
    }

    fn drain_mcp_saves(&mut self, cx: &mut Context<Self>) {
        let Some((name, server)) = self.mcp.pending_saves.pop_front() else {
            self.mcp.saving = false;
            self.reload_mcp(cx);
            return;
        };
        self.mcp.saving = true;
        self.mcp.reload_gen = self.mcp.reload_gen.wrapping_add(1);
        self.run(
            move || mcp::save(&name, Some(name.clone()), server),
            |d, out, cx| {
                if let Err(e) = out {
                    d.mcp.error = Some(e.to_string());
                }
                d.drain_mcp_saves(cx);
            },
            cx,
        );
    }

    pub(super) fn mcp_run(
        &mut self,
        work: impl FnOnce() -> Result<(), patchwork_client::local::core::Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.mcp.error = None;
        self.mcp.reload_gen = self.mcp.reload_gen.wrapping_add(1);
        self.run(
            work,
            |d, out, cx| {
                d.mcp.error = out.err().map(|e| e.to_string());
                d.reload_mcp(cx);
            },
            cx,
        );
    }

    /// Has `client` sign in to its server with this key, which waits on the user in the browser,
    /// and reads the servers again once that ends. For Patchwork the key is the server's name.
    /// `name` is the server's name, for the notice a finished sign-in shows.
    pub(super) fn mcp_sign_in(
        &mut self,
        client: Client,
        key: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let projects = self.settings.projects.clone();
        let id = (client, key.clone());
        self.mcp.error = None;
        self.mcp.notice = None;
        self.mcp.signing_in = Some(id.clone());
        self.run(
            move || match client.agent() {
                Some(agent) => mcp::sign_in(agent, &key, &projects),
                None => mcp::oauth::sign_in(&key),
            },
            move |d, out, cx| {
                // A sign-in the user cancelled says nothing more.
                if d.mcp.signing_in.as_ref() == Some(&id) {
                    d.mcp.signing_in = None;
                    match out {
                        Ok(()) => {
                            d.mcp_notice(format!("{} signed in to {name}", client.label()), cx);
                        }
                        Err(e) => d.mcp.error = Some(e.to_string()),
                    }
                }
                d.reload_mcp(cx);
            },
            cx,
        );
    }

    /// Shows `text` over the servers for a few seconds.
    pub(super) fn mcp_notice(&mut self, text: String, cx: &mut Context<Self>) {
        self.mcp.notice = Some(text.clone());
        patchwork_ui::tasks::after(cx, Duration::from_secs(NOTICE_FOR), move |d, cx| {
            // A later notice keeps its own time.
            if d.mcp.notice.as_ref() == Some(&text) {
                d.mcp.notice = None;
                cx.notify();
            }
        });
    }

    /// Stops the sign-in that is waiting on the browser.
    pub(super) fn mcp_cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some((client, key)) = self.mcp.signing_in.take() else {
            return;
        };
        let projects = self.settings.projects.clone();
        self.run(
            move || match client.agent() {
                Some(agent) => mcp::cancel_sign_in(agent, &key, &projects),
                None => mcp::oauth::cancel_sign_in(&key),
            },
            |_, (), _| {},
            cx,
        );
    }

    /// Has `client` drop its sign-in to its server with this key.
    pub(super) fn mcp_sign_out(&mut self, client: Client, key: String, cx: &mut Context<Self>) {
        let projects = self.settings.projects.clone();
        self.mcp_run(
            move || {
                if let Some(agent) = client.agent() {
                    return mcp::sign_out(agent, &key, &projects);
                }
                mcp::oauth::sign_out(&key);
                Ok(())
            },
            cx,
        );
    }

    /// The id of the server whose page is open, if any.
    pub(in crate::settings) fn mcp_server(&self) -> Option<String> {
        self.mcp.open_id.clone()
    }

    /// The name of the server whose card has this id, if it is listed.
    pub(in crate::settings) fn mcp_server_name(&self, id: &str) -> Option<String> {
        let servers = self.mcp.servers.as_ref()?;
        super::servers::merge(servers, &self.mcp.clis)
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name)
    }

    /// Opens the page of the server with this id, or with None goes back to the list.
    pub(in crate::settings) fn show_mcp_server(
        &mut self,
        id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.mcp.open_id = id;
        self.mcp.tool_query.clear();
        self.drop_fields("mcp-tools-filter");
        cx.notify();
    }

    /// Opens a server's config file in the editor.
    pub(super) fn open_mcp_config(&mut self, path: String, cx: &mut Context<Self>) {
        let projects = self.settings.projects.clone();
        self.mcp_run(
            move || {
                let path = std::path::PathBuf::from(path);
                if !clis::is_config_file(&path, &projects) {
                    return Err("That is not an MCP config file".into());
                }
                let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
                    return Err("That is not an MCP config file".into());
                };
                patchwork_services::platform::open_in_editor(
                    &dir.to_string_lossy(),
                    &name.to_string_lossy(),
                    None,
                )
            },
            cx,
        );
    }
}
