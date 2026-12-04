//! A server's row, with its client's logo.

// Rust guideline compliant 2026-11-29

use patchwork_design_theme::logos::agent_logo;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::{AnyElement, FontWeight, SharedString, div, img, prelude::*, px};
use patchwork_model::provider::AgentKind;
use patchwork_client::local::core::mcp::{self, ToolInfo, clis};
use crate::settings::SettingsDialog;
use crate::settings::controls::letter_badge;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, fs_xs, radius_lg, radius_sm, Theme};
use patchwork_design_theme::icons::icon;
use super::servers::{Card, Client, dot};

/// A client's logo: the app icon for Patchwork, the agent's mark for a CLI.
pub(super) fn logo(client: Client, size: f32, app_icon: &SharedString) -> AnyElement {
    match client {
        Client::Patchwork => img(app_icon.clone())
            .size(px(size))
            .flex_none()
            .into_any_element(),
        Client::Claude => agent_logo(AgentKind::Claude, None, size),
        Client::Codex => agent_logo(AgentKind::Codex, None, size),
    }
}

/// A logo on a white disc, as the rows and the detail show who runs a server.
/// A one-colour logo is drawn black there: the disc stays white in OLED mode, so
/// the theme's text colour would paint it white on white.
pub(super) fn logo_disc(
    client: Client,
    size: f32,
    logo_size: f32,
    app_icon: &SharedString,
    t: &Theme,
) -> gpui::Div {
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(t.border)
        .bg(t.paper())
        .child(
            div()
                .text_color(t.paper_text())
                .child(logo(client, logo_size, app_icon)),
        )
}

/// One server in the list: its name, status, command or matching tools, clients and tool count.
/// `(ix, rows)` is its place in a list of `rows` rows; `over` says the tools on are over the
/// budget, and `signing` is the sign-in waiting on the browser, if any.
pub(super) fn server_row(
    (ix, rows): (usize, usize),
    card: &Card,
    matches: &[&ToolInfo],
    (over, signing): (bool, Option<&(Client, String)>),
    app_icon: &SharedString,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let mut clients: Vec<Client> = Vec::new();
    // Only a client that runs it or has signed in to it shows its logo; one still waiting on a
    // sign-in, or that cannot sign in, shows none.
    let active =
        |u: &&super::Use| u.signed_in || matches!(u.status, "ready" | "starting" | "listing");
    for u in card.uses.iter().filter(active) {
        if !clients.contains(&u.client) {
            clients.push(u.client);
        }
    }
    let on = card.on_tools().len();
    let warn = over && card.own.as_ref().is_some_and(|o| o.status == "ready") && on > 0;
    let muted = t.text_muted;
    let sign_in_needed = card.sign_in_needed();
    let target = card.sign_in_target().filter(|_| sign_in_needed);
    let tally = if let Some(target) = target {
        sign_in_tally(card, target, signing, t, cx)
    } else {
        match card.status {
            "error" => error_tally(card, t, cx),
            "starting" | "listing" => div().text_color(muted).child("…"),
            "unapproved" => div().text_color(muted).child("Not approved"),
            "cli" => div().text_color(muted).child("Claude Code and Codex only"),
            "signin" if sign_in_needed => div().text_color(t.warning).child("Sign-in needed"),
            "signin" if card.tools.is_empty() => div().text_color(muted).child("Signed in"),
            _ => {
                let total = card.tools.len();
                let unit = if on < total {
                    format!("of {total} tools")
                } else if on == 1 {
                    "tool".into()
                } else {
                    "tools".into()
                };
                div()
                    .flex()
                    .justify_end()
                    .gap_1()
                    .child(
                        div()
                            // Accent, not warning: warning is the sign-in colour.
                            .when(warn, |d| d.text_color(t.accent_text))
                            .child(on.to_string()),
                    )
                    .child(div().text_color(muted).child(unit))
            }
        }
    };
    let id = card.id.clone();
    patchwork_design_theme::button(SharedString::from(format!("mcp-{}", card.id)))
        .ghost()
        .accessibility_label(card.name.clone())
        .w_full()
        .min_w_0()
        .h_auto()
        .px_3()
        .py_2()
        .rounded_none()
        // The list's box clips to a rectangle, so the end rows round their own outer corners
        // to its, for the fill a hovered row paints.
        .when(ix == 0, |b| b.rounded_t(px(radius_lg())))
        .when(ix + 1 == rows, |b| b.rounded_b(px(radius_lg())))
        .text_color(t.text)
        .when(card.status == "off" || card.status == "unapproved", |b| {
            b.opacity(0.55)
        })
        .child(
            div()
                .size_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2p5()
                .text_base()
                .child(letter_badge(&card.name, 24., t))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(card.name.clone()),
                                )
                                .child(div().flex_none().size(px(6.)).rounded_full().bg(
                                    if sign_in_needed {
                                        t.warning
                                    } else {
                                        dot(card.status, t)
                                    },
                                )),
                        )
                        .when(!matches.is_empty(), |col| {
                            col.child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .gap_1()
                                    .children(matches.iter().take(3).map(|tool| {
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .rounded(px(radius_sm()))
                                            .bg(t.bg_accent_soft)
                                            .px_1p5()
                                            .font_family(font_mono())
                                            .text_size(px(fs_xs()))
                                            .child(tool.name.clone())
                                    }))
                                    .when(matches.len() > 3, |d| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_size(px(fs_xs()))
                                                .text_color(muted)
                                                .child(format!("+{}", matches.len() - 3)),
                                        )
                                    }),
                            )
                        }),
                )
                .child(
                    div().flex().flex_none().items_center().gap_1().children(
                        clients
                            .into_iter()
                            .map(|c| logo_disc(c, 24., 14., app_icon, t)),
                    ),
                )
                .child(
                    div()
                        // Wider for a long status, which the name gives way to.
                        .min_w(px(112.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_end()
                        .text_size(px(fs_sm()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tally),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .child(icon(IconName::CaretRight, 13.)),
                ),
        )
        .on_click(cx.listener(move |d, _, _, cx| {
            // Back comes back to the list where it was left.
            d.remember_scroll();
            d.mcp.open_id = Some(id.clone());
            d.mcp.tool_query.clear();
            d.drop_fields("mcp-tools-filter");
            d.scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }))
        .into_any_element()
}

/// The list's way to sign in to a server waiting on one: Sign in, or, while the browser is open,
/// a note and Cancel. `target` is the client to sign in, with its key.
fn sign_in_tally(
    card: &Card,
    (client, key): (Client, String),
    signing: Option<&(Client, String)>,
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> gpui::Div {
    let name = card.name.clone();
    let waiting = signing == Some(&(client, key.clone()));
    let button = patchwork_design_theme::action_button(SharedString::from(format!(
        "mcp-row-signin-{}",
        card.id
    )));
    if !waiting {
        return div().child(
            button
                .primary()
                .accessibility_label(format!("Sign {} in to {name}", client.label()))
                .tooltip("Opens the server's sign-in page in your browser")
                .child("Sign in")
                .on_click(cx.listener(move |d, _, _, cx| {
                    // The row under it opens the server's page; this only signs in.
                    cx.stop_propagation();
                    d.mcp_sign_in(client, key.clone(), name.clone(), cx);
                })),
        );
    }
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id(SharedString::from(format!("mcp-row-waiting-{}", card.id)))
                .role(gpui::Role::Status)
                .font_weight(FontWeight::NORMAL)
                .text_color(t.text_muted)
                .child("Waiting for the browser…"),
        )
        .child(
            button
                .accessibility_label(format!("Cancel signing in to {name}"))
                .child("Cancel")
                .on_click(cx.listener(|d, _, _, cx| {
                    cx.stop_propagation();
                    d.mcp_cancel_sign_in(cx);
                })),
        )
}

/// A failed server's tally: Error, and Retry, whose tooltip says what went wrong.
fn error_tally(card: &Card, t: &Theme, cx: &mut Context<SettingsDialog>) -> gpui::Div {
    let failed = card.uses.iter().find(|u| u.status == "error");
    let reason = failed
        .and_then(|u| u.error.as_deref())
        .and_then(|e| e.lines().next())
        .unwrap_or("It could not start")
        .to_string();
    // Patchwork starts its own again; a CLI's is listed again.
    let own = failed.and_then(|u| u.own.as_ref()).map(|o| o.name.clone());
    let cli = failed
        .and_then(|u| u.cli.as_ref())
        .map(|(key, _)| key.clone());
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(div().text_color(t.danger).child("Error"))
        .when(own.is_some() || cli.is_some(), |d| {
            d.child(
                patchwork_design_theme::button(SharedString::from(format!(
                    "mcp-row-retry-{}",
                    card.id
                )))
                .ghost()
                .small()
                .icon(IconName::ArrowClockwise)
                .accessibility_label(format!("Retry {}", card.name))
                .tooltip(format!("Retry: {reason}"))
                .on_click(cx.listener(move |d, _, _, cx| {
                    cx.stop_propagation();
                    let (own, cli, projects) =
                        (own.clone(), cli.clone(), d.settings.projects.clone());
                    d.mcp_run(
                        move || {
                            if let Some(name) = own {
                                mcp::restart(&name);
                            } else if let Some(key) = cli {
                                clis::refresh(&key, &projects);
                            }
                            Ok(())
                        },
                        cx,
                    );
                })),
            )
        })
}
