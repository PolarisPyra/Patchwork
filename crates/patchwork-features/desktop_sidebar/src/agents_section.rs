//! The sidebar's Agents section: each agent, which opens its page and is renamed or deleted from its
//! menu, with its latest runs under it until its caret folds them away.

// Rust guideline compliant 2026-11-29

use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::{AnyElement, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::agents::Agent;
use patchwork_model::chats::Chat;
use patchwork_client::AppState;
use patchwork_services::platform::now_ms;
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{radius_sm, theme};

use crate::chat_row::{chat_app_presence, chat_row, phone_mark, presence_word};
use crate::frame::{empty_row, fold_caret, group_icon, section_label};
use crate::{Row, Sidebar};

/// The most runs listed under an agent; its page lists them all.
const RUNS_SHOWN: usize = 5;

/// The Agents heading, then each agent and its latest runs, in the order they are drawn. `runs` are
/// the agents' runs that are not archived, and `rows` gets each run for Shift+click.
pub(crate) fn agents_section(
    w: &Sidebar,
    runs: &[&Chat],
    first: bool,
    rows: &mut Vec<Row>,
    selected: Option<&str>,
    cx: &mut Context<Sidebar>,
) -> Vec<AnyElement> {
    let t = *theme(cx);
    let agent_shown = w.host.agent_shown(cx);
    let new_agent = patchwork_design_theme::button("new-agent")
        .ghost()
        .small()
        .icon(IconName::Plus)
        .tooltip("New agent")
        .accessibility_label("New agent")
        .on_click(cx.listener(|this, _, _, cx| this.new_agent(cx)))
        .into_any_element();
    let mut out = vec![section_label("Agents", first, Some(new_agent), &t).into_any_element()];
    // An archived agent is listed on the Archived page instead.
    let all_agents = AppState::get(cx).agents.clone();
    let agents: Vec<&Agent> = all_agents
        .iter()
        .filter(|b| b.archived_at.is_none())
        .collect();
    // The heading's + adds an agent, so the empty list is only a line.
    if agents.is_empty() {
        out.push(empty_row("No agents yet", &t).into_any_element());
    }
    let mut runs_by_agent: std::collections::HashMap<&str, Vec<&Chat>> =
        std::collections::HashMap::new();
    for th in runs.iter().copied() {
        if let Some(id) = th.agent_id.as_deref() {
            runs_by_agent.entry(id).or_default().push(th);
        }
    }
    for agent in agents {
        let mut mine: Vec<&Chat> = runs_by_agent
            .get(agent.id.as_str())
            .cloned()
            .unwrap_or_default();
        mine.sort_by_key(|th| std::cmp::Reverse(th.created_at));
        let shown = agent_shown.as_ref() == Some(&agent.id);
        let (fill, hover) = if shown {
            (t.bg_accent_soft, t.tree_selected)
        } else {
            (gpui::transparent_black(), t.tree_hover)
        };
        let (id, delete, archive) = (agent.id.clone(), agent.id.clone(), agent.id.clone());
        let group = SharedString::from(format!("agent-row:{}", agent.id));
        let target = Row::Agent(agent.id.clone());
        let name = w.rename_field(&target, cx).unwrap_or_else(|| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(agent.name.clone())
                .into_any_element()
        });
        let chat_app = agent.chat_app.map(|platform| {
            let in_use = mine.iter().any(|th| {
                AppState::get(cx)
                    .chat_apps
                    .get(&th.id)
                    .is_some_and(|apps| apps.in_use(now_ms()))
            });
            let presence = chat_app_presence(platform, in_use, cx);
            let label = format!("{}: {}", platform.label(), presence_word(presence));
            phone_mark("chat-app", label, presence, &t)
        });
        let listed: Vec<&Chat> = mine.into_iter().take(RUNS_SHOWN).collect();
        let fold_key = format!("agent:{}", agent.id);
        let open = !w.collapsed.contains(&fold_key);
        let fold = (!listed.is_empty()).then(|| {
            patchwork_design_theme::button(SharedString::from(format!("fold-agent:{}", agent.id)))
                .ghost()
                .accessibility_label(if open {
                    format!("Hide the runs of {}", agent.name)
                } else {
                    format!("Show the runs of {}", agent.name)
                })
                .flex_none()
                .size_5()
                .p_0()
                .rounded(px(radius_sm()))
                .child(fold_caret(open, &t))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_collapsed(&fold_key, cx);
                }))
        });
        let row =
            div()
                .id(SharedString::from(format!("agent:{}", agent.id)))
                .group(group.clone())
                .relative()
                .role(Role::TreeItem)
                .aria_level(1)
                .aria_label(agent.name.clone())
                .aria_selected(shown)
                .aria_expanded(open)
                .tab_index(0)
                .h(px(patchwork_design_theme::roomy(28.)))
                .flex_none()
                .flex()
                .items_center()
                // The same edges as a project's row.
                .ml(px(-4.))
                .mr(px(-4.))
                .mb_0p5()
                .pl_1()
                .pr(px(3.))
                .rounded(px(radius_sm()))
                .text_color(t.text)
                .bg(fill)
                .hover(move |s| s.bg(hover))
                .cursor_pointer()
                .child(group_icon(IconName::ChatCircle, &t))
                .child(name)
                // The archive button takes the chat app's place while the row is hovered, as a
                // chat's row trades its time for it.
                .child(
                    div()
                        .relative()
                        .w_5()
                        .h_5()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .group_hover(group.clone(), gpui::Styled::invisible)
                                .children(chat_app),
                        )
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    patchwork_design_theme::button(SharedString::from(format!(
                                        "archive-agent:{}",
                                        agent.id
                                    )))
                                    .ghost()
                                    .accessibility_label(format!("Archive {}", agent.name))
                                    .tooltip("Archive")
                                    .flex_none()
                                    .size_5()
                                    .p_0()
                                    .rounded(px(radius_sm()))
                                    .text_color(t.text_muted)
                                    .opacity(0.)
                                    .group_hover(group, |s| s.opacity(1.))
                                    .focus(|s| s.opacity(1.))
                                    .child(icon(IconName::Archive, 15.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.set_agent_archived(&archive, true, cx);
                                    })),
                                ),
                        ),
                )
                .children(fold)
                .on_click(cx.listener(move |this, _, _, cx| this.open_agent(&id, cx)))
                .on_action(cx.listener(
                    move |this, _: &patchwork_design_theme::actions::DeleteChat, _, cx| {
                        this.delete_agent(&delete, cx);
                    },
                ));
        out.push(w.with_menu(row, target, false, cx).into_any_element());
        if open {
            for th in listed {
                rows.push(Row::Chat(th.id.clone()));
                out.push(chat_row(w, th, 1, selected, cx).into_any_element());
            }
        }
    }
    out
}
