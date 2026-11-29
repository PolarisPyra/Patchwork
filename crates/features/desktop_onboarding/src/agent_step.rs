//! Setup's first step: which agent CLIs are installed and signed in, which to
//! connect, and which one new tasks start with.

// Rust guideline compliant 2026-10-09

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::spinner::Spinner;
use gpui::component::tag::Tag;
use patchwork_views_logos::{agent_label, agent_logo};
use std::sync::Arc;

use gpui::{AnyElement, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_model::provider::AgentKind;

use super::{AGENT_KINDS, Onboarding, Probe};
use super::rows::{choice_row, heading, key_id, picked, row_end, tick};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_md, fs_sm, radius, Theme};
use patchwork_design_icons::icon;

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
        patchwork_design_tasks::off_thread(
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
        patchwork_design_tasks::off_thread(
            cx,
            move || core.install_cli(kind),
            move |this, installed, cx| {
                this.installing.remove(&kind);
                match installed {
                    Ok(()) => {
                        this.installed.insert(kind);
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

/// Every badge is as wide as the longest usual one, so they line up from row to row.
fn status_badge(probe: Option<&Probe>, t: &Theme) -> AnyElement {
    let wide = |b: Tag| b.min_w(px(112.)).justify_center().gap_1();
    let Some(probe) = probe.filter(|p| !p.checking) else {
        return wide(Tag::secondary().small().child(""))
            .child(
                Spinner::new()
                    .icon(gpui::component::IconName::LoaderCircle)
                    .with_size(gpui::px(12.))
                    .color(t.text_muted),
            )
            .child("Checking…")
            .into_any_element();
    };
    let b = match &probe.status {
        None => wide(Tag::secondary().small().child("Check failed")),
        Some(s) if !s.installed => wide(Tag::secondary().small().child("Not installed")),
        Some(s) if !s.signed_in => wide(Tag::secondary().small().child("Not signed in"))
            .bg(t.danger_soft)
            .text_color(t.danger),
        Some(s) => wide(
            Tag::secondary().small().child(
                s.version
                    .as_ref()
                    .map_or_else(|| "Ready".to_string(), |v| format!("Ready · {v}")),
            ),
        )
        .bg(t.success_soft())
        .text_color(t.success),
    };
    b.into_any_element()
}

pub fn agent_step(this: &Onboarding, t: &Theme, cx: &mut Context<Onboarding>) -> AnyElement {
    let checking = this.checking();
    let accent = t.accent_text;
    let recheck = Button::new("setup-recheck")
        .text()
        .disabled(checking)
        .accessibility_label("Check again")
        .when(checking, |b| b.opacity(0.5))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(fs_md()))
                .text_color(accent)
                .child(if checking {
                    Spinner::new()
                        .icon(gpui::component::IconName::LoaderCircle)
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
        let detail = probe
            .and_then(|p| p.status.as_ref())
            .map(|s| s.detail.clone())
            .unwrap_or_default();
        let missing = probe
            .filter(|p| !p.checking)
            .and_then(|p| p.status.as_ref())
            .is_some_and(|s| !s.installed);
        // The badges and ticks stay in one column from row to row: the download button goes
        // before the badge, and a row with no tick keeps its space.
        let mut end = Vec::new();
        if missing {
            end.push(download_button(this, kind, t, cx));
        }
        end.push(status_badge(probe, t));
        end.push(if ready {
            tick(checked, t)
        } else {
            div().size(px(18.)).flex_none().into_any_element()
        });
        let row = choice_row(
            key_id("setup-agent", kind),
            agent_label(kind),
            detail,
            agent_logo(kind, None, 26.),
            checked,
            ready,
            t,
        )
        .child(row_end(end));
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
    Button::new(key_id("setup-download", kind))
        .small()
        .disabled(installing)
        .accessibility_label(if installing {
            format!("Installing {name}")
        } else {
            format!("Download {name}")
        })
        .when(installing, |b| {
            b.role(Role::Status)
                .child(
                    Spinner::new()
                        .icon(gpui::component::IconName::LoaderCircle)
                        .with_size(gpui::px(12.))
                        .color(t.text_muted),
                )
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
