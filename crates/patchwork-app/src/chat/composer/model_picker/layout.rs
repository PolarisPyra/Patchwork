//! The model menu's rows: the starred models, each agent's models, the effort, and starring the
//! chat's model.
//!
//! An agent's models sit in a submenu of their own when there are several agents. Older models,
//! Antigravity's orchestrator models and other vendors' models each sit in a further submenu.

use gpui::{App, Context, Window};
use patchwork_ui::Choice;
use patchwork_ui::icons::IconName;
use patchwork_domain::provider::AgentKind;
use patchwork_ui::logos::{agent_label, api_provider_name};
use patchwork_client::AppState;

use super::effort_name;
use super::rows::{ModelRow, picker_agents, provider_of, row_key};
use crate::chat::composer::Composer;
use crate::chat::composer::menus::Pick;

pub(in crate::chat::composer) type Selection = std::rc::Rc<dyn Fn(Pick, &mut App)>;
impl Composer {
    /// The model menu's rows for `agents`, with `current`'s agent, model and effort checked.
    pub(in crate::chat::composer) fn model_items(
        &self,
        agents: &[AgentKind],
        current: (AgentKind, Option<&str>, Option<&str>),
        selection: Option<&Selection>,
        cx: &Context<Self>,
    ) -> Vec<Choice> {
        let (agent, model, effort) = current;
        let agents = picker_agents(agents, agent);
        let pick = |pick: Pick| {
            let selection = selection.cloned();
            let composer = cx.entity().downgrade();
            move |_: &mut Window, cx: &mut App| {
                if let Some(select) = &selection {
                    select(pick.clone(), cx);
                    return;
                }
                let _ = composer.update(cx, |c, cx| {
                    c.commit(pick.clone(), cx);
                    cx.notify();
                });
            }
        };
        // `named` shows the agent beside the model; `grouped` leaves out the API provider, for a
        // row already in its provider's submenu.
        let model_row = |row: &ModelRow, named: bool, grouped: bool| {
            let mut item = Choice::new(
                row.item.label.clone(),
                pick(Pick::Model(row.kind, row.item.id.clone())),
            )
            .radio(row.kind == agent && row.item.id.as_deref() == model);
            let place = if named {
                Some(agent_label(row.kind).to_string())
            } else if row.kind == AgentKind::Api && !grouped {
                provider_of(&row.item)
            } else {
                None
            };
            let capacity = row
                .item
                .context_window
                .filter(|&n| n > 0)
                .map(|n| format!("{} context", patchwork_ui::text::format_tokens(n)));
            let detail = place
                .into_iter()
                .chain(capacity)
                .collect::<Vec<_>>()
                .join(" · ");
            if !detail.is_empty() {
                item = item.detail(detail);
            }
            item
        };
        let models_of = |kind: AgentKind| {
            let rows = self.rows_of(kind);
            let (current, older): (Vec<_>, Vec<_>) =
                rows.iter().partition(|row| !row.item.is_legacy);
            let mut groups: [(&str, IconName, Vec<Choice>); 2] = [
                ("Orchestrator", IconName::Robot, Vec::new()),
                ("Other models", IconName::Brain, Vec::new()),
            ];
            let grouped = (kind == AgentKind::Api)
                .then(|| by_provider(&current, &model_row))
                .flatten();
            let flat = if grouped.is_some() {
                &[][..]
            } else {
                &*current
            };
            let mut items = grouped.unwrap_or_default();
            for row in flat {
                let item = model_row(row, false, false);
                match family(kind, &row.item.label) {
                    Family::Own => items.push(item),
                    Family::Orchestrator => groups[0].2.push(item),
                    Family::Other => groups[1].2.push(item),
                }
            }
            for (label, icon, rows) in groups {
                if !rows.is_empty() {
                    let group = Choice::submenu(label, rows).icon(icon);
                    items.push(if items.is_empty() {
                        group
                    } else {
                        group.separated()
                    });
                }
            }
            if !older.is_empty() {
                let older = older
                    .iter()
                    .map(|row| model_row(row, false, false))
                    .collect();
                let older = Choice::submenu("Older models", older).icon(IconName::Clock);
                items.push(if items.is_empty() {
                    older
                } else {
                    older.separated()
                });
            }
            items
        };

        let mut items: Vec<Choice> = self
            .starred(&agents)
            .iter()
            .map(|row| model_row(row, agents.len() > 1, false))
            .collect();
        let recent = self.recent_models(&agents, cx);
        if !recent.is_empty() {
            let choices = recent
                .iter()
                .map(|row| model_row(row, true, false))
                .collect();
            items.push(Choice::submenu("Recently used", choices));
        }
        let starred = !items.is_empty();
        let mut groups: Vec<Choice> = if agents.len() > 1 {
            agents
                .iter()
                .map(|&kind| {
                    Choice::submenu(agent_label(kind), models_of(kind)).radio(kind == agent)
                })
                .collect()
        } else {
            models_of(agents[0])
        };
        if starred && let Some(first) = groups.first_mut() {
            first.separated = true;
        }
        items.append(&mut groups);

        let levels = agent.model_efforts(model, self.models_of(agent));
        let has_effort = !levels.is_empty();
        let runs_on = self.runs_on(agent, model).map(String::from);
        let settings = &AppState::get(cx).settings;
        let saved = settings
            .tokens
            .default_effort(agent, runs_on.as_deref())
            .map(String::from);
        let is_default = settings.default_agent() == agent
            && settings
                .tokens
                .default_models
                .get(&agent)
                .map(String::as_str)
                == model
            && (!has_effort || saved.as_deref() == effort);
        if has_effort {
            let mut efforts: Vec<Choice> = std::iter::once(None)
                .chain(levels.into_iter().map(Some))
                .map(|level| {
                    let checked = level.as_deref() == effort;
                    let row = Choice::new(
                        effort_name(level.as_deref()),
                        pick(Pick::Effort(level.clone())),
                    )
                    .radio(checked);
                    if level.is_some() && level == saved {
                        row.detail("Model default")
                    } else {
                        row
                    }
                })
                .collect();
            if let Some(model) = runs_on.clone() {
                let name = self
                    .models_of(agent)
                    .and_then(|list| list.iter().find(|m| m.id.as_deref() == Some(&model)))
                    .map_or_else(|| model.clone(), |m| m.label.clone());
                let keep = if effort.is_none() || saved.as_deref() == effort {
                    saved
                        .is_some()
                        .then(|| (format!("Clear {name} default"), None))
                } else {
                    Some((format!("Save as {name} default"), effort.map(String::from)))
                };
                if let Some((label, level)) = keep {
                    let composer = cx.entity().downgrade();
                    efforts.push(
                        Choice::new(label, move |_, cx| {
                            let _ = composer.update(cx, |c, cx| {
                                c.save_default_effort(agent, &model, level.clone(), cx);
                            });
                        })
                        .separated(),
                    );
                }
            }
            items.push(
                Choice::submenu("Effort", efforts)
                    .icon(IconName::Gauge)
                    .detail(effort_name(effort))
                    .separated(),
            );
        }

        let chosen = self
            .models_of(agent)
            .and_then(|models| models.iter().find(|m| m.id.as_deref() == model))
            .map(|item| row_key(agent, item));
        let lone = !has_effort && chosen.is_none();
        if let Some(key) = chosen {
            let is_starred = self.favorites.contains(&key);
            let composer = cx.entity().downgrade();
            let star = Choice::new(
                if is_starred {
                    "Remove from favorites"
                } else {
                    "Add to favorites"
                },
                move |_, cx| {
                    let _ = composer.update(cx, |c, cx| c.toggle_favorite(&key, cx));
                },
            )
            .icon(if is_starred {
                IconName::StarFill
            } else {
                IconName::Star
            });
            let star = if has_effort { star } else { star.separated() };
            items.push(star);
        }

        let default_row = if is_default {
            (model.is_some() || saved.is_some()).then(|| {
                let composer = cx.entity().downgrade();
                let runs_on = runs_on.clone();
                Choice::new("Clear default", move |_, cx| {
                    let _ = composer.update(cx, |c, cx| {
                        c.save_default(agent, None, false, runs_on.clone().map(|m| (m, None)), cx);
                    });
                })
                .icon(IconName::PushPinSlash)
            })
        } else {
            let composer = cx.entity().downgrade();
            let model = model.map(String::from);
            let kept = runs_on
                .clone()
                .filter(|_| has_effort)
                .map(|m| (m, effort.map(String::from)));
            Some(
                Choice::new("Make default", move |_, cx| {
                    let _ = composer.update(cx, |c, cx| {
                        c.save_default(agent, model.clone(), true, kept.clone(), cx);
                    });
                })
                .icon(IconName::PushPin),
            )
        };
        if let Some(row) = default_row {
            items.push(if lone { row.separated() } else { row });
        }
        items
    }
}

impl Composer {
    fn save_default(
        &mut self,
        agent: AgentKind,
        model: Option<String>,
        make: bool,
        effort: Option<(String, Option<String>)>,
        cx: &mut Context<Self>,
    ) {
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        let saved = core.update_settings(|s| {
            if make {
                s.agents.retain(|k| *k != agent);
                s.agents.insert(0, agent);
            }
            match model {
                Some(model) => {
                    s.tokens.default_models.insert(agent, model);
                }
                None => {
                    s.tokens.default_models.remove(&agent);
                }
            }
            if let Some((model, effort)) = effort {
                s.tokens.set_default_effort(agent, &model, effort);
            }
        });
        if let Err(e) = saved {
            AppState::set_error(cx, Some(e.to_string()));
        }
        AppState::update(cx, AppState::reload_settings);
        cx.notify();
    }

    fn save_default_effort(
        &mut self,
        agent: AgentKind,
        model: &str,
        effort: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        if let Err(e) = core.update_settings(|s| s.tokens.set_default_effort(agent, model, effort))
        {
            AppState::set_error(cx, Some(e.to_string()));
        }
        AppState::update(cx, AppState::reload_settings);
        cx.notify();
    }
}

/// API models in a submenu for each provider, in the order the providers are saved, or none when
/// they all come from one provider and the plain list reads better. Rows with no provider, such
/// as the agent's "Default", stay as plain rows above the submenus.
fn by_provider(
    rows: &[&ModelRow],
    model_row: &impl Fn(&ModelRow, bool, bool) -> Choice,
) -> Option<Vec<Choice>> {
    let mut plain: Vec<Choice> = Vec::new();
    let mut groups: Vec<(String, Vec<Choice>)> = Vec::new();
    for row in rows {
        let Some((provider, _)) = row.item.id.as_deref().and_then(|id| id.split_once('/')) else {
            plain.push(model_row(row, false, false));
            continue;
        };
        let item = model_row(row, false, true);
        match groups.iter_mut().find(|(p, _)| p == provider) {
            Some((_, items)) => items.push(item),
            None => groups.push((provider.to_string(), vec![item])),
        }
    }
    if groups.len() < 2 {
        return None;
    }
    let had_plain = !plain.is_empty();
    plain.extend(
        groups
            .into_iter()
            .enumerate()
            .map(|(i, (provider, items))| {
                let name = api_provider_name(&format!("{provider}/")).unwrap_or(provider);
                let group = Choice::submenu(name, items);
                if i == 0 && had_plain {
                    group.separated()
                } else {
                    group
                }
            }),
    );
    Some(plain)
}

/// Which group of its agent's menu a model sits in.
enum Family {
    /// The agent's own models, listed at the top.
    Own,
    /// Antigravity's orchestrator models, in a submenu of their own.
    Orchestrator,
    /// Models from other vendors that the agent also serves, in a submenu of their own.
    Other,
}

/// The group the model labelled `label` sits in among `kind`'s models. Only Antigravity mixes
/// in orchestrator and other vendors' models; every other agent's models are its own.
fn family(kind: AgentKind, label: &str) -> Family {
    if kind != AgentKind::Antigravity {
        Family::Own
    } else if label.starts_with("Orchestrator") {
        Family::Orchestrator
    } else if label.starts_with("Gemini") || label == "Default" {
        Family::Own
    } else {
        Family::Other
    }
}
