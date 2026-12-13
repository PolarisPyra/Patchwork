//! Setup's first step: which agent CLIs are installed and signed in, which to
//! connect, and which one new tasks start with.

use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use patchwork_ui::icons::Spinner;
use patchwork_ui::logos::{agent_label, agent_logo};
use std::sync::Arc;

use gpui::{AnyElement, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::AppState;
use patchwork_domain::provider::AgentKind;

use super::{AGENT_KINDS, Onboarding, Probe};
use super::rows::{choice_row, heading, key_id, picked};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_md, fs_sm, radius, Theme};
use patchwork_ui::icons::icon;

impl Onboarding {
    /// Detects every agent at once; run again, it shows a CLI installed during setup.
    pub(super) fn check(&mut self, cx: &mut Context<Self>) {
        for kind in AGENT_KINDS {
            self.detect(kind, cx);
        }
    }

    /// Detects one agent.
    fn detect(&mut self, kind: AgentKind, cx: &mut Context<Self>) {
        self.probes.entry(kind).or_default().checking = true;
        patchwork_ui::tasks::off_thread(
            cx,
            move || patchwork_client::local::core::provider::detect_agent(kind),
            move |this, status, cx| {
                this.probes.insert(
                    kind,
                    Probe {
                        checking: false,
                        status: Some(status),
                    },
                );
                this.sync_agents();
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Downloads `kind`'s CLI, then detects it again. A CLI that installs is connected once it is
    /// ready.
    fn install(&mut self, kind: AgentKind, cx: &mut Context<Self>) {
        self.installing.insert(kind);
        self.install_errors.remove(&kind);
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.install_cli(kind),
            move |this, installed, cx| {
                this.installing.remove(&kind);
                match installed {
                    Ok(()) => {
                        AppState::update(cx, |s| s.clis += 1);
                        if let Some(agents) = this.agents.as_mut()
                            && !agents.contains(&kind)
                        {
                            agents.push(kind);
                        }
                        this.detect(kind, cx);
                    }
                    Err(e) => {
                        log::warn!(
                            agent:? = kind, error:% = e;
                            "could not install {{agent}}: {{error}}"
                        );
                        this.install_errors.insert(kind, e.to_string());
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn checking(&self) -> bool {
        AGENT_KINDS
            .iter()
            .any(|k| self.probes.get(k).is_none_or(|p| p.checking))
    }

    /// Only ready agents can be picked. Starts from the saved agents (or every ready agent the
    /// first time), then keeps the user's choices while they stay ready.
    pub(super) fn sync_agents(&mut self) {
        if self.checking() {
            return;
        }
        let ready: Vec<AgentKind> = AGENT_KINDS
            .into_iter()
            .filter(|k| self.probes.get(k).is_some_and(Probe::ready))
            .collect();
        let saved: Vec<AgentKind> = self
            .settings
            .agents
            .iter()
            .copied()
            .filter(|k| ready.contains(k))
            .collect();
        let base = match self.agents.take() {
            Some(current) => current,
            None if !saved.is_empty() => saved,
            None => ready.clone(),
        };
        self.agents = Some(ready.into_iter().filter(|k| base.contains(k)).collect());
    }

    pub(super) fn toggle_agent(&mut self, kind: AgentKind, cx: &mut Context<Self>) {
        let mut set = self.agents.take().unwrap_or_default();
        if set.contains(&kind) {
            set.retain(|k| *k != kind);
        } else {
            set.push(kind);
        }
        self.agents = Some(
            AGENT_KINDS
                .into_iter()
                .filter(|k| set.contains(k))
                .collect(),
        );
        cx.notify();
    }

    pub(super) fn default_agent(&self) -> Option<AgentKind> {
        let agents = self.agents.as_ref()?;
        match self.default_kind {
            Some(kind) if agents.contains(&kind) => Some(kind),
            _ => agents.first().copied(),
        }
    }

    /// The connected agents with the default first.
    pub(super) fn ordered_agents(&self) -> Vec<AgentKind> {
        let default = self.default_agent();
        default
            .into_iter()
            .chain(
                self.agents
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|k| Some(*k) != default),
            )
            .collect()
    }
}

fn sign_in_command(kind: AgentKind) -> Option<&'static str> {
    match kind {
        AgentKind::Claude => Some("claude"),
        AgentKind::Codex => Some("codex login"),
        AgentKind::Antigravity => Some("agy acp --login"),
        AgentKind::OpenCode => Some("opencode auth login"),
        AgentKind::Api | AgentKind::Kimi | AgentKind::Auggie | AgentKind::Qwen => None,
    }
}

fn agent_status(kind: AgentKind, probe: Option<&Probe>, t: &Theme) -> AnyElement {
    let label = match probe {
        None | Some(Probe { checking: true, .. }) => "Checking…".to_owned(),
        Some(probe) => match &probe.status {
            None => "Check failed".to_owned(),
            Some(s) if !s.installed => "Not installed".to_owned(),
            Some(s) if !s.signed_in => "Not signed in".to_owned(),
            Some(s) => s
                .version
                .as_ref()
                .map_or_else(|| "Ready".to_owned(), |v| format!("Ready · {v}")),
        },
    };
    div()
        .id(key_id("setup-status", kind))
        .role(Role::Status)
        .text_color(t.text_muted)
        .text_size(px(fs_sm()))
        .child(label)
        .into_any_element()
}

pub fn agent_step(this: &Onboarding, t: &Theme, cx: &mut Context<Onboarding>) -> AnyElement {
    let checking = this.checking();
    let accent = t.accent_text;
    let recheck = patchwork_ui::button("setup-recheck")
        .text()
        .disabled(checking)
        .accessibility_label("Check again")
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(fs_md()))
                .text_color(accent)
                .child(if checking {
                    Spinner::new()
                        .with_size(gpui::px(14.))
                        .color(accent)
                        .into_any_element()
                } else {
                    icon(IconName::ArrowsClockwise, 14.).into_any_element()
                })
                .child("Check again"),
        )
        .when(!checking, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.check(cx)))
        });
    let selected = this.agents.clone().unwrap_or_default();
    let rows = AGENT_KINDS.into_iter().map(|kind| {
        let probe = this.probes.get(&kind);
        let ready = probe.is_some_and(Probe::ready);
        let checked = selected.contains(&kind);
        let mut detail = probe
            .and_then(|p| p.status.as_ref())
            .map(|s| s.detail.clone())
            .unwrap_or_default();
        let missing = probe
            .filter(|p| !p.checking)
            .and_then(|p| p.status.as_ref())
            .is_some_and(|s| !s.installed);
        let mut end = Vec::new();
        if missing {
            end.push(download_button(this, kind, t, cx));
        } else if probe.is_some_and(|p| {
            !p.checking
                && p.status
                    .as_ref()
                    .is_some_and(|s| s.installed && !s.signed_in)
        }) && let Some(command) = sign_in_command(kind)
        {
            let detail_hint = detail;
            detail = format!("Run `{command}` in a terminal, sign in, then select Check again.");
            end.push(
                patchwork_ui::action_button(key_id("setup-copy-login", kind))
                    .ghost()
                    .label("Copy command")
                    .tooltip(detail_hint)
                    .accessibility_label(format!("Copy {} sign-in command", agent_label(kind)))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(command.to_owned()));
                    })
                    .into_any_element(),
            );
        }
        end.push(agent_status(kind, probe, t));
        let row = choice_row(
            key_id("setup-agent", kind),
            agent_label(kind),
            detail,
            agent_logo(kind, None, 26.),
            end,
            checked,
            ready,
            t,
        );
        let row = if ready {
            row.on_click(cx.listener(move |this, _, _, cx| this.toggle_agent(kind, cx)))
        } else {
            row
        };
        div().flex().flex_col().gap_1p5().child(row).children(
            this.install_errors
                .get(&kind)
                .map(|e| install_error(kind, e, t)),
        )
    });
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(heading("Available coding agents"))
                .child(recheck),
        )
        .child(
            div()
                .id("setup-agents")
                .role(Role::Group)
                .aria_label("Coding agents")
                .flex()
                .flex_col()
                .gap_2()
                .children(rows),
        )
        .when(!selected.is_empty(), |s| {
            s.child(default_agent(this, &selected, t, cx))
        })
        .into_any_element()
}

/// Downloads a CLI that is not installed. While it runs, it is disabled and shows a spinner.
fn download_button(
    this: &Onboarding,
    kind: AgentKind,
    t: &Theme,
    cx: &mut Context<Onboarding>,
) -> AnyElement {
    let installing = this.installing.contains(&kind);
    let name = agent_label(kind);
    patchwork_ui::action_button(key_id("setup-download", kind))
        .disabled(installing)
        .accessibility_label(if installing {
            format!("Installing {name}")
        } else {
            format!("Download {name}")
        })
        .when(installing, |b| {
            b.role(Role::Status)
                .child(Spinner::new().with_size(gpui::px(16.)).color(t.text_muted))
                .child("Installing…")
        })
        .when(!installing, |b| {
            b.child("Download")
                .on_click(cx.listener(move |this, _, _, cx| this.install(kind, cx)))
        })
        .into_any_element()
}

/// Why `kind`'s last download failed.
fn install_error(kind: AgentKind, error: &str, t: &Theme) -> impl IntoElement {
    div()
        .id(key_id("setup-download-error", kind))
        .role(Role::Alert)
        .px_4()
        .text_size(px(fs_sm()))
        .text_color(t.danger)
        .child(SharedString::from(error.to_string()))
}

/// Picks which connected agent new tasks start with.
fn default_agent(
    this: &Onboarding,
    selected: &[AgentKind],
    t: &Theme,
    cx: &mut Context<Onboarding>,
) -> impl IntoElement {
    let value = this.default_agent();
    let hover = t.bg_hover;
    let fg = t.text;
    let tiles = selected.iter().map(|&kind| {
        let checked = Some(kind) == value;
        let tile = div()
            .id(key_id("setup-default", kind))
            .role(Role::RadioButton)
            .aria_label(agent_label(kind))
            .aria_toggled(checked.into())
            .when_some(
                this.default_tiles.get(&kind),
                gpui::InteractiveElement::track_focus,
            )
            .when(checked, |d| d.tab_index(0))
            .cursor_pointer()
            .flex_1()
            .min_w(px(150.))
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .rounded(px(radius()))
            .border_1()
            .p_4()
            .text_size(px(fs_sm()))
            .child(
                div()
                    .size_10()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(radius()))
                    .bg(t.bg_selected_muted)
                    .child(agent_logo(kind, None, 22.)),
            )
            .child(agent_label(kind))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.default_kind = Some(kind);
                cx.notify();
            }));
        if checked {
            picked(tile, t)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
        } else {
            tile.border_color(t.border)
                .text_color(t.text_muted)
                .hover(move |s| s.bg(hover).text_color(fg))
        }
    });
    let order = selected.to_vec();
    div()
        .mt_2()
        .flex()
        .flex_col()
        .gap_4()
        .child(heading("Default agent"))
        .child(
            div()
                .id("setup-default-agents")
                .role(Role::RadioGroup)
                .aria_label("Default agent")
                .flex()
                .flex_wrap()
                .gap_2()
                // Arrow keys pick the next or previous agent, as in any radio group.
                .on_key_down(
                    cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                        let step: isize = match e.keystroke.key.as_str() {
                            "left" | "up" => -1,
                            "right" | "down" => 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        let at = this
                            .default_agent()
                            .and_then(|k| order.iter().position(|o| *o == k))
                            .unwrap_or(0) as isize;
                        let len = order.len() as isize;
                        let next = order[((at + step + len) % len) as usize];
                        this.default_kind = Some(next);
                        if let Some(focus) = this.default_tiles.get(&next) {
                            window.focus(focus, cx);
                        }
                        cx.notify();
                    }),
                )
                .children(tiles),
        )
}
