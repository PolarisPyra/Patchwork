//! The paired computer supplies the catalog. This phone owns its selections.
use std::sync::Arc;
use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::{Theme, text::effort_label};
use crate::shared::{
    agent_kind, agent_name,
    prefs::{ChatDefaults, MobilePrefs},
};
use crate::shell::{Menu, MenuItem};
use crate::ui::Ui as _;
use super::kit::{group, link, note};

pub(super) fn active(cx: &App) -> Option<String> {
    let agents = &Session::get(cx).agents;
    MobilePrefs::get(cx)
        .chats
        .agent
        .clone()
        .filter(|id| agents.list.iter().any(|entry| entry.id == *id))
        .or_else(|| agents.fallback().map(str::to_owned))
}

fn save(cx: &mut App, change: impl FnOnce(&mut ChatDefaults)) {
    let mut prefs = MobilePrefs::get(cx);
    change(Arc::make_mut(&mut prefs.chats));
    MobilePrefs::set(prefs, cx);
}

fn select(id: &str, cx: &mut App) {
    save(cx, |defaults| defaults.agent = Some(id.to_owned()));
    Session::load_models(id.to_owned(), cx);
}

pub(super) fn agent_row(cx: &App, t: &Theme) -> Element {
    let selected = active(cx).as_deref().map(agent_name);
    link(
        "sparkle",
        "Default agent",
        selected.as_deref(),
        t.text_muted,
        t,
    )
    .tap(|shell, cx| {
        let items: Vec<_> = Session::get(cx)
            .agents
            .list
            .iter()
            .map(|entry| {
                let id = entry.id.clone();
                MenuItem::new(entry.name.clone(), move |_, cx| select(&id, cx))
            })
            .collect();
        if items.is_empty() {
            Session::load_agents(cx);
            shell.toast("No providers available", None, cx);
        } else {
            shell.show_menu(
                Menu {
                    title: Some("Default agent".into()),
                    items,
                },
                cx,
            );
        }
    })
}

pub(super) fn providers(cx: &App, t: &Theme) -> Vec<Element> {
    let selected = active(cx);
    let mut rows = Vec::new();
    for entry in &Session::get(cx).agents.list {
        let id = entry.id.clone();
        let status = if selected.as_ref() == Some(&id) {
            "Default"
        } else if entry.signed_in == Some(false) {
            "Signed out"
        } else {
            entry.version.as_deref().unwrap_or("")
        };
        rows.push(
            link(
                "sparkle",
                &entry.name,
                (!status.is_empty()).then_some(status),
                t.text_muted,
                t,
            )
            .with_key(id.clone())
            .tap(move |shell, cx| {
                let pick = id.clone();
                let refresh = id.clone();
                shell.show_menu(
                    Menu {
                        title: Some(agent_name(&id)),
                        items: vec![
                            MenuItem::new("Use for new chats", move |_, cx| select(&pick, cx)),
                            MenuItem::new("Refresh models", move |_, cx| {
                                Session::refresh_models(refresh.clone(), cx);
                            }),
                        ],
                    },
                    cx,
                );
            }),
        );
    }
    if rows.is_empty() {
        rows.push(note("No providers available", t.text_muted));
    }
    rows.push(
        link(
            "arrows-clockwise",
            "Refresh providers",
            None,
            t.text_muted,
            t,
        )
        .tap(|_, cx| Session::load_agents(cx)),
    );
    vec![group("Providers", rows, t)]
}

pub(super) fn models(cx: &App, t: &Theme) -> Vec<Element> {
    let mut rows = vec![agent_row(cx, t)];
    if let Some(agent) = active(cx) {
        let prefs = MobilePrefs::get(cx);
        let model = prefs.chats.models.get(&agent).cloned();
        let agents = &Session::get(cx).agents;
        let catalog = agents.models(&agent).unwrap_or_default();
        let current = catalog.iter().find(|entry| entry.id == model);
        let label = current
            .map(|entry| entry.label.as_str())
            .or(model.as_deref())
            .unwrap_or("Auto");
        let provider = agent.clone();
        rows.push(
            link("cube", "Default model", Some(label), t.text_muted, t).tap(move |shell, cx| {
                let mut items = Vec::new();
                let id = provider.clone();
                items.push(MenuItem::new("Auto", move |_, cx| {
                    save(cx, |defaults| {
                        defaults.agent = Some(id.clone());
                        defaults.models.remove(&id);
                    });
                }));
                for entry in Session::get(cx)
                    .agents
                    .models(&provider)
                    .unwrap_or_default()
                {
                    let Some(model) = entry.id.clone() else {
                        continue;
                    };
                    let id = provider.clone();
                    items.push(MenuItem::new(entry.label.clone(), move |_, cx| {
                        save(cx, |defaults| {
                            defaults.agent = Some(id.clone());
                            defaults.models.insert(id.clone(), model.clone());
                        });
                    }));
                }
                if items.len() == 1 {
                    Session::refresh_models(provider.clone(), cx);
                    shell.toast("Refreshing models", None, cx);
                }
                shell.show_menu(
                    Menu {
                        title: Some("Default model".into()),
                        items,
                    },
                    cx,
                );
            }),
        );
        let levels = current
            .and_then(|entry| entry.efforts.clone())
            .unwrap_or_else(|| {
                agent_kind(&agent)
                    .map(|kind| {
                        kind.efforts()
                            .iter()
                            .map(|level| (*level).to_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            });
        if !levels.is_empty() {
            let level = prefs
                .chats
                .effort(&agent, model.as_deref())
                .as_deref()
                .map_or_else(|| "Auto".into(), effort_label);
            rows.push(
                link("brain", "Default effort", Some(&level), t.text_muted, t).tap(
                    move |shell, cx| {
                        let items = std::iter::once(None)
                            .chain(levels.iter().cloned().map(Some))
                            .map(|level| {
                                let id = agent.clone();
                                let model = model.clone().unwrap_or_default();
                                MenuItem::new(
                                    level.as_deref().map_or_else(|| "Auto".into(), effort_label),
                                    move |_, cx| {
                                        save(cx, |defaults| {
                                            defaults.agent = Some(id.clone());
                                            defaults.set_effort(
                                                id.clone(),
                                                model.clone(),
                                                level.clone(),
                                            );
                                        });
                                    },
                                )
                            })
                            .collect();
                        shell.show_menu(
                            Menu {
                                title: Some("Default effort".into()),
                                items,
                            },
                            cx,
                        );
                    },
                ),
            );
        }
    }
    vec![group("New chats", rows, t)]
}
