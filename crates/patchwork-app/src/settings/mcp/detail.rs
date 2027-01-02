//! A server's page: who runs it and from which file, its status, its
//! environment's names, and its tools, which Patchwork's own copy can leave out of API turns.

use std::fmt::Write as _;
use quilt::button::ButtonVariants as _;
use patchwork_ui::switch;
use quilt::Sizable as _;
use gpui::{AnyElement, FontWeight, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::mcp::{self, McpServer, clis};
use patchwork_domain::provider::AgentKind;

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, alert, letter_badge};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_lg, fs_sm, fs_xs, radius, radius_sm, Theme, theme};

use crate::settings::mcp::{Card, Client, Draft};
use crate::settings::controls::tildify;
use super::rows::logo_disc;

/// The field the tools are filtered with.
const TOOLS_FILTER: &str = "mcp-tools-filter";

impl SettingsDialog {
    fn save_own(
        &mut self,
        name: &str,
        change: impl FnOnce(&mut McpServer),
        cx: &mut Context<Self>,
    ) {
        let Some(servers) = self.mcp.servers.as_mut() else {
            return;
        };
        let Some(view) = servers.iter_mut().find(|s| s.name == name) else {
            return;
        };
        change(&mut view.server);
        if view.server.disabled {
            view.status = "off";
        } else if view.status == "off" {
            view.status = "starting";
        }
        let server = view.server.clone();
        self.mcp.error = None;
        self.enqueue_mcp_save(name.to_string(), server, cx);
        cx.notify();
    }
}

/// One client's entry: its logo and status, its file, its scope, and what can be done with it.
/// `signing` is whether its CLI is signing in to it now.
fn use_row(
    u: &super::Use,
    signing: bool,
    app_icon: &SharedString,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let client = u.client.label();
    let file = u.file.clone();
    let muted = t.text_muted;
    let status = u.status;
    let line = match &u.error {
        // The server is fine; it waits on the Sign in button beside this.
        Some(_) if status == "signin" => div().text_size(px(fs_sm())).text_color(t.warning).child(
            div()
                .id("mcp-signin-needed")
                .role(gpui::Role::Status)
                .child("Sign-in needed"),
        ),
        // Wraps, so the whole reason can be read.
        Some(e) => div()
            .min_w_0()
            .text_size(px(fs_sm()))
            .text_color(t.danger)
            .child(
                div()
                    .id("mcp-error")
                    .role(gpui::Role::Alert)
                    .child(e.clone()),
            ),
        None => div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .text_size(px(fs_xs()))
            .text_color(muted)
            .child(
                // The kit's text button brightens to the text colour on hover.
                patchwork_ui::button(SharedString::from(format!("mcp-file-{client}-{}", u.name)))
                    .text()
                    .accessibility_label("Open in editor")
                    .group("mcp-file")
                    .flex_shrink(1.)
                    .min_w_0()
                    .text_color(muted)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(font_mono())
                            .text_size(px(fs_xs()))
                            .group_hover("mcp-file", gpui::Styled::underline)
                            .child(tildify(&u.file)),
                    )
                    .on_click(cx.listener(move |d, _, _, cx| d.open_mcp_config(file.clone(), cx))),
            )
            .when(u.cli.as_ref().is_some_and(|(_, relayed)| *relayed), |d| {
                d.child(div().flex_none().child("· runs Patchwork's copy"))
            })
            .when(u.signed_in, |d| {
                d.child(div().flex_none().child(if u.own.is_some() {
                    "· signed in".to_string()
                } else {
                    format!("· signed in to {client}")
                }))
            })
            .when(status == "cli", |d| {
                d.child(div().flex_none().child("· sign in through an external CLI"))
            })
            .when(status == "unapproved", |d| {
                let reason = match u.client.agent() {
                    Some(AgentKind::Codex) => "· project not trusted in Codex",
                    Some(AgentKind::Grok) => "· project not trusted in Grok Build",
                    Some(AgentKind::Claude) => "· not approved in Claude Code",
                    Some(_) => "· project config not auto-started",
                    None => "· not approved",
                };
                d.child(div().flex_none().child(reason))
            }),
    };
    let mut row = div()
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .px_3()
        .py_2p5()
        .child(
            div()
                .relative()
                .flex_none()
                .child(logo_disc(u.client, 32., 16., app_icon, t))
                .child(
                    div()
                        .absolute()
                        .right(px(-2.))
                        .bottom(px(-2.))
                        .size_2p5()
                        .rounded_full()
                        .border_2()
                        .border_color(t.bg_elevated)
                        // Amber while it waits on a sign-in, as the list shows it.
                        .bg(if status == "signin" && !(u.signed_in && u.own.is_none()) {
                            t.warning
                        } else {
                            super::dot(status, t)
                        }),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(div().font_weight(FontWeight::MEDIUM).child(client))
                .child(line),
        )
        .children(u.scope.clone().map(|scope| {
            div()
                .flex_none()
                .rounded(px(radius_sm()))
                .bg(t.bg_hover)
                .px_1p5()
                .text_size(px(fs_xs()))
                .text_color(muted)
                .child(scope)
        }));
    if let Some(own) = u.own.clone() {
        let name = u.name.clone();
        if status == "error" || status == "ready" {
            let restart = name.clone();
            row = row.child(
                patchwork_ui::button(SharedString::from(format!("mcp-restart-{name}")))
                    .ghost()
                    .small()
                    .icon(IconName::ArrowClockwise)
                    .accessibility_label(format!("Restart {name} for {client}"))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        let name = restart.clone();
                        d.mcp_run(
                            move || {
                                mcp::restart(&name);
                                Ok(())
                            },
                            cx,
                        );
                    })),
            );
        }
        let edit = own.clone();
        let toggle_name = own.name;
        row = row
            .child(
                patchwork_ui::action_button(SharedString::from(format!("mcp-edit-{name}")))
                    .accessibility_label(format!("Edit {name}"))
                    .child("Edit")
                    .on_click(cx.listener(move |d, _, window, cx| {
                        let draft = Draft::edit(
                            Some(edit.name.clone()),
                            edit.name.clone(),
                            edit.server.clone(),
                        );
                        d.open_mcp_form(draft, window, cx);
                    })),
            )
            .child(
                switch(
                    SharedString::from(format!("mcp-use-{name}")),
                    format!("Use {name}"),
                    status != "off",
                    t,
                )
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.save_own(&toggle_name, |s| s.disabled = !s.disabled, cx);
                })),
            );
    }
    if let Some(key) = u.sign_in_key()
        && u.can_sign_in()
    {
        let who = u.client;
        let server = u.name.clone();
        let id = SharedString::from(format!("mcp-signin-{client}-{key}"));
        row = if signing {
            row.child(
                div()
                    .flex_none()
                    .text_size(px(fs_sm()))
                    .text_color(muted)
                    .child("Finish in your browser"),
            )
            .child(
                patchwork_ui::action_button(id)
                    .accessibility_label(format!("Cancel signing in to {}", u.name))
                    .child("Cancel")
                    .on_click(cx.listener(|d, _, _, cx| d.mcp_cancel_sign_in(cx))),
            )
        } else if u.signed_in && status != "signin" {
            if u.can_sign_out() {
                row.child(
                    patchwork_ui::action_button(id)
                        .accessibility_label(format!("Sign {client} out of {}", u.name))
                        .child("Sign out")
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.mcp_sign_out(who, key.clone(), cx);
                        })),
                )
            } else {
                row
            }
        } else {
            let button = patchwork_ui::action_button(id);
            // The server is waiting on it, so it is the step to take.
            let button = if status == "signin" {
                button.primary()
            } else {
                button
            };
            row.child(
                button
                    .accessibility_label(format!("Sign {client} in to {}", u.name))
                    .child("Sign in")
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.mcp_sign_in(who, key.clone(), server.clone(), cx);
                    })),
            )
        };
    } else if u.at_url && status == "signin" && !u.supports_cli_sign_in() {
        row = row.child(
            div()
                .flex_none()
                .text_size(px(fs_xs()))
                .text_color(muted)
                .child(u.limitation.unwrap_or("Sign in via CLI")),
        );
    }
    if let Some((key, _)) = u.cli.clone() {
        row = if status != "off" && status != "listing" && status != "unapproved" {
            row.child(
                patchwork_ui::button(SharedString::from(format!("mcp-refresh-{key}")))
                    .ghost()
                    .small()
                    .icon(IconName::ArrowsClockwise)
                    .accessibility_label("List tools again")
                    .on_click(cx.listener(move |d, _, _, cx| {
                        let (key, projects) = (key.clone(), d.settings.projects.clone());
                        d.mcp_run(
                            move || {
                                clis::refresh(&key, &projects);
                                Ok(())
                            },
                            cx,
                        );
                    })),
            )
        } else {
            // Keeps the scope in line with the rows that have the button.
            row.child(div().flex_none().size_7())
        };
    }
    row.into_any_element()
}

fn sanitize_target(target: &str) -> String {
    let trimmed = target.trim();
    if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && let Some((base, _)) = trimmed.split_once(['?', '#'])
    {
        return format!("{base}?[redacted]");
    }
    trimmed.to_owned()
}

fn diagnostics_summary(card: &Card) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "MCP server: {}", card.name);
    let _ = writeln!(out, "Status: {}", card.status);
    let _ = writeln!(out, "Target: {}", sanitize_target(&card.target));
    if let Some(summary) = card
        .own
        .as_ref()
        .and_then(|o| o.protocol_summary.as_deref())
    {
        let _ = writeln!(out, "Protocol: {summary}");
    }
    let _ = writeln!(
        out,
        "Tools: {} enabled of {}",
        card.on_tools().len(),
        card.tools.len()
    );
    if !card.resources.is_empty() || !card.resource_templates.is_empty() {
        let _ = writeln!(
            out,
            "Resources: {} ({} templates)",
            card.resources.len(),
            card.resource_templates.len()
        );
    }
    if !card.prompts.is_empty() {
        let _ = writeln!(out, "Prompts: {}", card.prompts.len());
    }
    if !card.env.is_empty() {
        let _ = writeln!(out, "Env keys: {}", card.env.join(", "));
    }
    for u in &card.uses {
        let mut line = format!("{} [{}]: {}", u.client.label(), u.status, tildify(&u.file));
        if let Some(scope) = &u.scope {
            let _ = write!(line, " ({scope})");
        }
        if let Some(error) = &u.error {
            let _ = write!(line, " - {error}");
        }
        let _ = writeln!(out, "Client: {line}");
    }
    out
}

pub fn render(
    d: &mut SettingsDialog,
    card: &Card,
    app_icon: &SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let typed = d.mcp.tool_query.clone();
    let query = typed.trim().to_lowercase();
    let tools: Vec<_> = card
        .tools
        .iter()
        .filter(|tool| {
            query.is_empty()
                || format!("{} {}", tool.name, tool.description)
                    .to_lowercase()
                    .contains(&query)
        })
        .cloned()
        .collect();
    let own = card.own.clone();
    let off: Vec<String> = own
        .as_ref()
        .map(|o| o.server.disabled_tools.clone())
        .unwrap_or_default();
    // A CLI's server Patchwork can run too, unless it signs in through the CLI.
    let enable = if card.uses.iter().any(|u| u.client == Client::Patchwork) {
        None
    } else {
        card.uses
            .iter()
            .find(|u| u.cli.is_some() && u.status != "signin" && u.status != "unapproved")
            .and_then(|u| u.cli.as_ref().map(|(key, _)| key.clone()))
    };

    let diagnostics = diagnostics_summary(card);
    let header = div()
        .flex()
        .items_center()
        .gap_3()
        .pt_3()
        .child(
            patchwork_ui::button("mcp-back")
                .ghost()
                .small()
                .icon(IconName::CaretLeft)
                .accessibility_label("Back")
                // The same step as the mouse's back button, so Forward comes back here.
                .on_click(cx.listener(|d, _, _, cx| d.go_back(cx))),
        )
        .child(letter_badge(&card.name, 40., &t))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .id("mcp-detail-title")
                        .role(gpui::Role::Heading)
                        .text_size(px(fs_lg()))
                        .font_weight(FontWeight::BOLD)
                        .child(card.name.clone()),
                )
                .child(
                    div()
                        .font_family(font_mono())
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(card.target.clone()),
                ),
        )
        .child(
            patchwork_ui::button("mcp-copy-diagnostics")
                .ghost()
                .small()
                .icon(IconName::Copy)
                .accessibility_label("Copy server diagnostics")
                .on_click(cx.listener(move |d, _, _, cx| {
                    patchwork_clipboard::write_text(diagnostics.clone(), cx);
                    d.mcp.notice = Some("Copied server diagnostics".into());
                    cx.notify();
                })),
        )
        .children(enable.map(|key| {
            patchwork_ui::action_button("mcp-enable")
                .primary()
                .label("Enable in Patchwork")
                .on_click(cx.listener(move |d, _, _, cx| {
                    let (key, projects) = (key.clone(), d.settings.projects.clone());
                    d.mcp_run(move || clis::enable(&key, &projects), cx);
                }))
        }));

    let guide = cli_guide(d, card, &t, cx);

    // A server left to the CLIs lists their rows first: they are the ones to sign in.
    let mut ordered: Vec<&super::Use> = card.uses.iter().collect();
    ordered.sort_by_key(|u| u.status == "cli");
    let uses: Vec<AnyElement> = ordered
        .into_iter()
        .map(|u| {
            let signing = u
                .sign_in_key()
                .is_some_and(|key| d.mcp.signing_in.as_ref() == Some(&(u.client, key)));
            use_row(u, signing, app_icon, &t, cx)
        })
        .collect();

    let sessions = own.as_ref().filter(|o| o.status != "cli").map(|o| {
        let rows = mcp::SESSION_PROVIDERS
            .into_iter()
            .map(|agent| {
                let name = o.name.clone();
                let on = o.server.session_enabled(agent);
                let label = agent.identity().title;
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .child(div().text_size(px(fs_sm())).text_color(t.text).child(label))
                    .child(
                        switch(
                            format!("mcp-session-{}", agent.identity().id),
                            label,
                            on,
                            &t,
                        )
                        .small()
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.save_own(&name, |s| s.set_session_enabled(agent, !on), cx);
                        })),
                    )
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.text)
                    .child("Share with new local sessions"),
            )
            .child(div().grid().grid_cols(2).gap_x_4().gap_y_1().children(rows))
    });
    let protocol = own
        .as_ref()
        .filter(|o| o.status == "ready")
        .and_then(|o| o.protocol_summary.clone())
        .map(|summary| {
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(summary)
        });
    let share = own
        .clone()
        .filter(|o| {
            o.server.command.is_some()
                && card.uses.iter().any(|u| {
                    matches!(
                        u.client,
                        Client::Provider(agent)
                            if mcp::capabilities(agent).session_relay
                                == mcp::SessionRelayMode::CliFlags
                    )
                })
        })
        .map(|o| {
            let mut names: Vec<&str> = Vec::new();
            for u in card.uses.iter().filter(|u| {
                matches!(
                    u.client,
                    Client::Provider(agent)
                        if mcp::capabilities(agent).session_relay
                            == mcp::SessionRelayMode::CliFlags
                )
            }) {
                if !names.contains(&u.client.label()) {
                    names.push(u.client.label());
                }
            }
            let on = o.server.share;
            let share_name = o.name;
            let label = format!("{} use Patchwork's copy", names.join(" and "));
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .rounded(px(radius()))
                .border_1()
                .border_color(t.border)
                .px_3()
                .py_2p5()
                .child(label.clone())
                .child(switch("mcp-share", label, on, &t).on_click(cx.listener(
                    move |d, _, _, cx| d.save_own(&share_name, |s| s.share = !s.share, cx),
                )))
        });

    let env = (!card.env.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(card.env.iter().map(|e| {
                div()
                    .rounded(px(radius_sm()))
                    .bg(t.bg_hover)
                    .px_1p5()
                    .font_family(font_mono())
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .child(e.clone())
            }))
    });

    let filter = (card.tools.len() > 8).then(|| {
        d.field(
            TOOLS_FILTER,
            "Filter tools",
            &typed,
            "Filter tools",
            FieldKind {
                live: true,
                search: true,
                ..Default::default()
            },
            |d, text, cx| {
                d.mcp.tool_query = text;
                cx.notify();
            },
            window,
            cx,
        )
        .ml_auto()
        .w(px(208.))
        .flex_none()
    });
    let tools_section = (!card.tools.is_empty()).then(|| {
        let count = match &own {
            Some(_) => format!("{} of {} tools on", card.on_tools().len(), card.tools.len()),
            None => format!("{} tools", card.tools.len()),
        };
        let names: Vec<String> = tools.iter().map(|t| t.name.clone()).collect();
        let turn = |on: bool, server_name: String, names: Vec<String>| {
            move |d: &mut SettingsDialog,
                  _: &gpui::ClickEvent,
                  _: &mut Window,
                  cx: &mut Context<SettingsDialog>| {
                d.save_own(
                    &server_name,
                    |s| {
                        s.disabled_tools.retain(|n| !names.contains(n));
                        if !on {
                            s.disabled_tools.extend(names.iter().cloned());
                        }
                    },
                    cx,
                );
            }
        };
        let tiles = tools.iter().map(|tool| {
            let is_on = own.is_none() || !off.contains(&tool.name);
            let toggle = own.as_ref().map(|o| {
                let (server_name, tool_name) = (o.name.clone(), tool.name.clone());
                switch(
                    SharedString::from(format!("mcp-tool-{}", tool.name)),
                    tool.name.clone(),
                    is_on,
                    &t,
                )
                .small()
                .on_click(cx.listener(move |d, on: &bool, _, cx| {
                    let on = *on;
                    let tool_name = tool_name.clone();
                    d.save_own(
                        &server_name,
                        move |s| {
                            s.disabled_tools.retain(|n| *n != tool_name);
                            if !on {
                                s.disabled_tools.push(tool_name);
                            }
                        },
                        cx,
                    );
                }))
            });
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .overflow_hidden()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.border)
                .px_2p5()
                .py_1p5()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .font_family(font_mono())
                        .text_size(px(fs_sm()))
                        // Muted text rather than a faded tile, so an off tool's name stays
                        // readable.
                        .when(!is_on, |name| name.text_color(t.text_muted))
                        .child(tool.name.clone()),
                )
                .children(toggle)
                .into_any_element()
        });
        let tiles: Vec<AnyElement> = tiles.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().font_weight(FontWeight::BOLD).child(count))
                    .children(own.clone().map(|o| {
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                patchwork_ui::action_button("mcp-all-on")
                                    .label(if query.is_empty() {
                                        "All on"
                                    } else {
                                        "Shown on"
                                    })
                                    .on_click(cx.listener(turn(
                                        true,
                                        o.name.clone(),
                                        names.clone(),
                                    ))),
                            )
                            .child(
                                patchwork_ui::action_button("mcp-all-off")
                                    .label(if query.is_empty() {
                                        "All off"
                                    } else {
                                        "Shown off"
                                    })
                                    .on_click(cx.listener(turn(false, o.name, names.clone()))),
                            )
                    }))
                    .children(filter),
            )
            .child(div().grid().grid_cols(2).gap_1p5().children(tiles))
    });

    let resources_section = (!card.resources.is_empty() || !card.resource_templates.is_empty())
        .then(|| {
            let total = card.resources.len() + card.resource_templates.len();
            let heading = if total == 1 {
                "1 resource".to_string()
            } else {
                format!("{total} resources")
            };
            let rows = card
                .resources
                .iter()
                .map(|r| {
                    div()
                        .flex()
                        .min_w_0()
                        .items_baseline()
                        .justify_between()
                        .gap_3()
                        .py_1()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_family(font_mono())
                                .text_size(px(fs_sm()))
                                .text_color(t.text)
                                .child(r.uri.clone()),
                        )
                        .when(!r.name.is_empty() && r.name != r.uri, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_size(px(fs_xs()))
                                    .text_color(t.text_muted)
                                    .child(r.name.clone()),
                            )
                        })
                        .into_any_element()
                })
                .chain(card.resource_templates.iter().map(|rt| {
                    div()
                        .flex()
                        .min_w_0()
                        .items_baseline()
                        .justify_between()
                        .gap_3()
                        .py_1()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_family(font_mono())
                                .text_size(px(fs_sm()))
                                .text_color(t.text)
                                .child(rt.uri_template.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .child("template"),
                        )
                        .into_any_element()
                }))
                .collect::<Vec<AnyElement>>();
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(div().font_weight(FontWeight::BOLD).child(heading))
                .child(div().flex().flex_col().gap_0p5().children(rows))
        });

    let prompts_section = (!card.prompts.is_empty()).then(|| {
        let heading = if card.prompts.len() == 1 {
            "1 prompt".to_string()
        } else {
            format!("{} prompts", card.prompts.len())
        };
        let rows = card
            .prompts
            .iter()
            .map(|p| {
                let meta = if p.arguments.is_empty() {
                    p.description.clone()
                } else {
                    p.arguments.join(", ")
                };
                div()
                    .flex()
                    .min_w_0()
                    .items_baseline()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_family(font_mono())
                            .text_size(px(fs_sm()))
                            .text_color(t.text)
                            .child(p.name.clone()),
                    )
                    .when(!meta.is_empty(), |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .child(meta),
                        )
                    })
                    .into_any_element()
            })
            .collect::<Vec<AnyElement>>();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(div().font_weight(FontWeight::BOLD).child(heading))
            .child(div().flex().flex_col().gap_0p5().children(rows))
    });

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(header)
        .children(guide)
        // What went wrong with a row shows under the rows, spaced as they are.
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(uses)
                .children(d.mcp.error.clone().map(|e| alert("mcp-error", e).pt_0())),
        )
        .children(protocol)
        .children(share)
        .children(sessions)
        .children(env)
        .children(tools_section)
        .children(resources_section)
        .children(prompts_section)
        .into_any_element()
}

/// What to do with a server that refuses Patchwork's sign-in: sign in through a CLI that has it,
/// or, when none does, share Patchwork's servers with the CLIs so they get it. None for any other
/// server.
fn cli_guide(
    d: &SettingsDialog,
    card: &Card,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> Option<gpui::Stateful<gpui::Div>> {
    let refused = card
        .uses
        .iter()
        .any(|u| u.client == Client::Patchwork && u.status == "cli");
    if !refused {
        return None;
    }
    let mut clis: Vec<&str> = Vec::new();
    for u in card.uses.iter().filter(|u| u.cli.is_some()) {
        if !clis.contains(&u.client.label()) {
            clis.push(u.client.label());
        }
    }
    let shared = d.settings.share_with_clis;
    let text = if !clis.is_empty() {
        format!(
            "{} does not let Patchwork sign in. Sign in through {} below; chats with it use \
             the server from there.",
            card.name,
            clis.join(" or ")
        )
    } else if shared {
        format!(
            "{} does not let Patchwork sign in. Patchwork is adding it to installed CLIs, \
             where you can sign in.",
            card.name
        )
    } else {
        format!(
            "{} does not let Patchwork sign in. Share it with installed CLIs to sign \
             in through them.",
            card.name
        )
    };
    let share = (clis.is_empty() && !shared).then(|| {
        patchwork_ui::action_button("mcp-share-clis")
            .primary()
            .accessibility_label("Share Patchwork's MCP servers with installed CLIs")
            .label("Share with the CLIs")
            .on_click(cx.listener(|d, _, _, cx| d.update(|s| s.share_with_clis = true, cx)))
    });
    Some(
        div()
            .id("mcp-cli-guide")
            .role(gpui::Role::Note)
            .flex()
            .items_center()
            .gap_3()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(text),
            )
            .children(share),
    )
}
