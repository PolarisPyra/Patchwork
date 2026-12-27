//! The rows for the agent CLIs and the API providers.
//!
//! A row reads left to right as logo, name with its status under it, then three fixed lanes: the
//! one action the row needs now (Download, Update, Sign in or Details), a "More" menu with the rest,
//! and the switch. The lanes keep their width when empty, so the columns line up down the list.

use std::rc::Rc;
use patchwork_ui::switch;

use quilt::button::ButtonVariants as _;
use patchwork_ui::Clipboard;
use quilt::menu::{DropdownMenu as _, PopupMenuItem};
use quilt::Tag;
use quilt::Disableable as _;
use quilt::Sizable as _;
use gpui::{Anchor, AnyElement, Div, FontWeight, Role, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::provider::{AgentKind, UpdateMethod, api};
use patchwork_ui::icons::{IconName, Spinner};
use patchwork_ui::{Theme, fs, fs_sm, theme};
use patchwork_domain::provider::api::{ApiProvider, ProviderView};
use patchwork_ui::logos::{agent_label, agent_logo, provider_logo};

use super::AntigravityAuth;
use super::catalog::{PromptOf, UpdateStep, cli_kinds};
use super::cli;
use crate::settings::SettingsDialog;
use crate::settings::controls::{accent_tag};

/// How wide a row's action lane is: room for a spinner with "Installing…", so the lane, and the
/// menu and switch after it, sit at the same place in every row.
const ACTION_W: f32 = 120.;
/// How wide a row's "More" lane is: one small icon button.
const MENU_W: f32 = 32.;
/// The narrowest a CLI's name and version may get, so "OpenCode CLI" never wraps.
const TITLE_MIN_W: f32 = 120.;

/// Something a row's "More" menu does to the dialog.
type RowAct = Rc<dyn Fn(&mut SettingsDialog, &mut Window, &mut Context<SettingsDialog>)>;

/// One entry in a row's "More" menu.
struct MenuEntry {
    label: SharedString,
    act: RowAct,
}

impl MenuEntry {
    fn new(
        label: impl Into<SharedString>,
        act: impl Fn(&mut SettingsDialog, &mut Window, &mut Context<SettingsDialog>) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            act: Rc::new(act),
        }
    }
}

/// The mark on the agent new chats start with, which is picked under General.
fn default_badge(t: &Theme) -> Tag {
    accent_tag("Default", t)
}

/// `.badge`, green when `ok`, red when `bad`.
pub(super) fn status_badge(text: impl Into<SharedString>, ok: bool, bad: bool, t: &Theme) -> Tag {
    let b = Tag::secondary().child(text.into());
    if ok {
        b.bg(t.success_soft()).text_color(t.success)
    } else if bad {
        b.bg(t.danger_soft).text_color(t.danger)
    } else {
        b
    }
}

/// A fixed-width lane at a row's trailing edge; it keeps its width when empty.
fn lane(w: f32) -> Div {
    div().flex_none().w(px(fs(w))).flex().justify_end()
}

/// The line under a CLI's name: whether it is installed (`None` while that is being checked),
/// and what is set for it.
fn cli_status(installed: Option<bool>, custom_path: bool, prompted: bool) -> String {
    let mut parts = vec![match installed {
        None => "Checking…",
        Some(true) => "Installed",
        Some(false) => "Not installed",
    }];
    if custom_path {
        parts.push("Custom path");
    }
    if prompted {
        parts.push("System prompt set");
    }
    parts.join(" · ")
}

/// The label of the menu entry that opens or closes a row's system prompt.
fn prompt_label(prompting: bool) -> &'static str {
    if prompting {
        "Close system prompt"
    } else {
        "Edit system prompt"
    }
}

/// A row's "More" lane: a quiet "⋯" button whose menu holds `entries`, or an empty lane when
/// there are none.
fn more_menu(
    id: String,
    name: &str,
    entries: Vec<MenuEntry>,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let slot = lane(MENU_W).justify_center();
    if entries.is_empty() {
        return slot.into_any_element();
    }
    let dialog = cx.entity().downgrade();
    let label = format!("More for {name}");
    slot.child(
        patchwork_ui::button(SharedString::from(id))
            .ghost()
            .small()
            .icon(IconName::DotsThree)
            .accessibility_label(label)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for entry in &entries {
                    let (dialog, act) = (dialog.clone(), Rc::clone(&entry.act));
                    menu = menu.item(PopupMenuItem::new(entry.label.clone()).on_click(
                        move |_, window, cx| {
                            let _ = dialog.update(cx, |d, cx| act(d, window, cx));
                        },
                    ));
                }
                menu.min_w(px(180.))
            }),
    )
    .into_any_element()
}

impl SettingsDialog {
    /// One row per CLI: whether it is installed, where it is, and whether Patchwork connects to it.
    pub(super) fn cli_rows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = *theme(cx);
        let mut rows = Vec::new();
        for kind in cli_kinds() {
            let label = agent_label(kind);
            let status = self.providers.status.get(&kind);
            let checking = status.is_none();
            let installed = status.is_some_and(|s| s.as_ref().is_some_and(|s| s.installed));
            let signed_in = status.is_some_and(|s| s.as_ref().is_some_and(|s| s.signed_in));
            let agy = kind == AgentKind::Antigravity && installed && !checking;
            let agy_auth_busy = kind == AgentKind::Antigravity
                && matches!(
                    self.providers.antigravity_auth,
                    Some(
                        AntigravityAuth::Starting
                            | AntigravityAuth::Verifying { .. }
                            | AntigravityAuth::SigningOut
                    )
                );
            let on = self.settings.agents.contains(&kind);
            // The first connected agent is the one new chats start with; General picks it.
            let is_default = self.settings.agents.first() == Some(&kind);
            let path = self.settings.agent_paths.get(&kind).cloned();
            let prompted = self
                .settings
                .system_prompts
                .get(&kind)
                .is_some_and(|p| !p.is_empty());
            let prompting = self
                .providers
                .prompt
                .as_ref()
                .is_some_and(|p| p.of == PromptOf::Cli(kind));
            let installing = self.providers.installing.contains(&kind);
            let update = self.providers.updates.get(&kind).filter(|_| installed);
            let downloadable = !installed && !checking && path.is_none();
            let details = installed && cli::has_details(kind);
            // Only installed agents can be switched on; any agent can be switched off.
            let locked = !on && !installed;
            let key = format!("{kind:?}").to_lowercase();

            let mut errors: Vec<(String, SharedString)> = Vec::new();
            if let Some(UpdateStep::Failed(e)) = update.map(|u| &u.step) {
                errors.push((format!("update-error-{key}"), e.clone().into()));
            }
            if downloadable && let Some(e) = self.providers.install_errors.get(&kind) {
                errors.push((format!("install-error-{key}"), e.clone().into()));
            }
            let title = div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(label),
                        )
                        .when(is_default, |d| d.child(default_badge(&t))),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("status-{key}")))
                        .role(Role::Status)
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(cli_status(
                            (!checking).then_some(installed),
                            path.is_some(),
                            prompted,
                        )),
                )
                .children(errors.into_iter().map(|(id, e)| {
                    div()
                        .id(SharedString::from(id))
                        .role(Role::Alert)
                        .text_size(px(fs_sm()))
                        .text_color(t.danger)
                        .child(e)
                }));

            // The one action the row needs now; the rest go in its menu.
            let action: Option<AnyElement> = if let Some(u) = update {
                let release = &u.release;
                let running = matches!(u.step, UpdateStep::Running);
                Some(match &release.method {
                    UpdateMethod::Run => {
                        patchwork_ui::action_button(SharedString::from(format!("update-{key}")))
                            .w_full()
                            .disabled(running)
                            .accessibility_label(format!(
                                "Update {label} from {} to {}",
                                release.installed, release.latest
                            ))
                            .when(running, |b| {
                                b.role(Role::Status)
                                    .child(
                                        Spinner::new().with_size(gpui::px(16.)).color(t.text_muted),
                                    )
                                    .child("Updating…")
                            })
                            .when(!running, |b| {
                                b.child("Update").on_click(
                                    cx.listener(move |d, _, _, cx| d.update_cli(kind, cx)),
                                )
                            })
                            .into_any_element()
                    }
                    UpdateMethod::Manual(command) => {
                        Clipboard::new(SharedString::from(format!("update-{key}")))
                            .small()
                            .label("Copy update")
                            .accessibility_label(format!(
                                "Copy the command that updates {label}: {command}"
                            ))
                            .value(command.clone())
                            .into_any_element()
                    }
                })
            } else if downloadable {
                Some(
                    patchwork_ui::action_button(SharedString::from(format!("install-{key}")))
                        .w_full()
                        .disabled(installing)
                        .accessibility_label(if installing {
                            format!("Installing {label}")
                        } else {
                            format!("Download {label}")
                        })
                        .when(installing, |b| {
                            b.role(Role::Status)
                                .child(Spinner::new().with_size(gpui::px(16.)).color(t.text_muted))
                                .child("Installing…")
                        })
                        .when(!installing, |b| {
                            b.child("Download")
                                .on_click(cx.listener(move |d, _, _, cx| d.install(kind, cx)))
                        })
                        .into_any_element(),
                )
            } else if agy && !signed_in {
                Some(
                    patchwork_ui::action_button("agy-sign-in")
                        .primary()
                        .w_full()
                        .disabled(agy_auth_busy)
                        .accessibility_label("Sign in to Antigravity")
                        .child(if agy_auth_busy {
                            "Signing in…"
                        } else {
                            "Sign in"
                        })
                        .when(!agy_auth_busy, |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.start_antigravity_login(cx)))
                        })
                        .into_any_element(),
                )
            } else if details {
                Some(
                    patchwork_ui::action_button(SharedString::from(format!("details-{key}")))
                        .w_full()
                        .accessibility_label(format!("{label} details"))
                        .child("Details")
                        .on_click(cx.listener(move |d, _, _, cx| d.open_details(kind, cx)))
                        .into_any_element(),
                )
            } else {
                None
            };
            // Details moves to the menu when Update or Sign in holds the action lane.
            let lane_taken = update.is_some() || (agy && !signed_in);

            let mut entries = Vec::new();
            if details && lane_taken {
                entries.push(MenuEntry::new("Details", move |d, _, cx| {
                    d.open_details(kind, cx);
                }));
            }
            // An agent that may not be given a system prompt offers none to write.
            if kind.takes_persona() && (installed || prompting) {
                entries.push(MenuEntry::new(
                    prompt_label(prompting),
                    move |d, window, cx| {
                        let saved = d
                            .settings
                            .system_prompts
                            .get(&kind)
                            .cloned()
                            .unwrap_or_default();
                        d.toggle_prompt(PromptOf::Cli(kind), saved, window, cx);
                    },
                ));
            }
            if path.is_some() {
                entries.push(MenuEntry::new("Auto-detect path", move |d, _, cx| {
                    d.set_agent_path(kind, None, cx);
                }));
            } else if !checking && !installed {
                entries.push(MenuEntry::new("Locate…", move |d, _, cx| {
                    d.locate(kind, cx);
                }));
            }
            if agy && signed_in && !agy_auth_busy {
                entries.push(MenuEntry::new("Sign out", |d, _, cx| {
                    d.sign_out_antigravity(cx);
                }));
            }

            let row = div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .items_center()
                .gap_x_3()
                .gap_y_1p5()
                .px_4()
                .py_2p5()
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(fs(TITLE_MIN_W)))
                        .items_center()
                        .gap_3()
                        .child(agent_logo(kind, None, 20.))
                        .child(title),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_3()
                        .child(lane(ACTION_W).children(action))
                        .child(more_menu(format!("more-{key}"), label, entries, cx))
                        .child(
                            switch(format!("connect-{key}"), format!("Connect {label}"), on, &t)
                                .when(locked, |s| s.opacity(0.5).cursor_default())
                                .when(!locked, |s| {
                                    s.on_click(cx.listener(move |d, _, _, cx| {
                                        d.update(
                                            |s| {
                                                let on = !s.agents.contains(&kind);
                                                s.set_agent_connected(kind, on);
                                            },
                                            cx,
                                        );
                                        d.load_vision_models(cx);
                                    }))
                                }),
                        ),
                );
            rows.push(row.into_any_element());
            if kind == AgentKind::Antigravity
                && let Some(panel) = self.antigravity_auth_panel(window, cx)
            {
                rows.push(panel.into_any_element());
            }
            if prompting {
                rows.push(self.prompt_editor(window, cx).into_any_element());
            }
        }
        rows
    }

    /// Whether the provider can move up and down among the providers listed with it.
    pub(super) fn movable(&self, p: &ApiProvider) -> (bool, bool) {
        let mut group = self
            .providers
            .providers
            .iter()
            .filter(|v| v.provider.local == p.local);
        let first = group.next().is_some_and(|v| v.provider.id == p.id);
        let last = group.next_back().is_none_or(|v| v.provider.id == p.id);
        (!first, !last)
    }

    /// Moves a provider one place up or down, then reloads the list.
    fn move_provider(&mut self, id: String, up: bool, cx: &mut Context<Self>) {
        self.providers.error = None;
        self.run(
            move || api::move_provider(&id, up),
            |d, moved, cx| match moved {
                Ok(()) => d.reload_providers(cx),
                Err(e) => d.providers.error = Some(e.to_string()),
            },
            cx,
        );
    }

    /// A saved cloud provider: its name, a menu to edit it or its system prompt, the switch to use it
    /// (`ApiProviderRow`).
    pub(super) fn api_row(
        &mut self,
        view: &ProviderView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = *theme(cx);
        let p = &view.provider;
        let prompting = self
            .providers
            .prompt
            .as_ref()
            .is_some_and(|x| x.of == PromptOf::Api(p.id.clone()));
        let row = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_3()
            .px_4()
            .py_2p5()
            .child(provider_logo(&p.preset, p.logo.as_deref(), 20.))
            .child(provider_title(view))
            .children(provider_actions(
                view,
                "api-",
                prompting,
                self.movable(p),
                &t,
                cx,
            ));
        let mut rows = vec![row.into_any_element()];
        if prompting {
            rows.push(self.prompt_editor(window, cx).into_any_element());
        }
        rows
    }
}

/// A saved provider's name. It is plain text: Edit in the row's "More" menu opens the form.
pub(super) fn provider_title(view: &ProviderView) -> Div {
    div()
        .min_w_0()
        .flex_1()
        .truncate()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .child(view.provider.name.clone())
}

/// A saved provider's "More" menu (Edit, its system prompt, and moving it up or down when it can,
/// as `movable` says) and the switch to use it.
pub(super) fn provider_actions(
    view: &ProviderView,
    ids: &str,
    prompting: bool,
    movable: (bool, bool),
    t: &Theme,
    cx: &mut Context<SettingsDialog>,
) -> [AnyElement; 2] {
    let p = &view.provider;
    let id = &p.id;
    let (edit, prompt_id, toggle) = (view.clone(), id.clone(), p.clone());
    let saved_prompt = p.system_prompt.clone();
    let mut entries = vec![
        MenuEntry::new("Edit", move |d, window, cx| {
            d.open_form(edit.provider.clone(), edit.has_key, window, cx);
        }),
        MenuEntry::new(prompt_label(prompting), move |d, window, cx| {
            d.toggle_prompt(
                PromptOf::Api(prompt_id.clone()),
                saved_prompt.clone(),
                window,
                cx,
            );
        }),
    ];
    for (label, up, can) in [
        ("Move up", true, movable.0),
        ("Move down", false, movable.1),
    ] {
        if can {
            let id = id.clone();
            entries.push(MenuEntry::new(label, move |d, _, cx| {
                d.move_provider(id.clone(), up, cx);
            }));
        }
    }
    let delete_id = id.clone();
    entries.push(MenuEntry::new("Delete", move |d, _, cx| {
        d.delete_provider(delete_id.clone(), cx);
    }));
    [
        more_menu(format!("more-{ids}{id}"), &p.name, entries, cx),
        switch(
            format!("use-{ids}{id}"),
            format!("Use {}", p.name),
            p.enabled,
            t,
        )
        .on_click(cx.listener(move |d, _, _, cx| {
            d.save_provider(
                ApiProvider {
                    enabled: !toggle.enabled,
                    ..toggle.clone()
                },
                cx,
            );
        }))
        .into_any_element(),
    ]
}
