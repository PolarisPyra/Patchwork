//! The custom-agent menu: no agent, then the project's agents, the active one checked, and a
//! menu of them to open one's file, in the app's context-menu look.

// Rust guideline compliant 2026-11-28

use gpui::{AppContext, Context};
use patchwork_client::AppState;
use patchwork_client::local::core::extensions::agents::Agent;
use patchwork_design_theme::Choice;
use patchwork_design_theme::icons::IconName;

use super::Composer;
use super::menus::{Pick, Roles};

impl Composer {
    /// The agent menu's rows, with the agent named `current` checked.
    pub(super) fn agent_items(&self, current: Option<&str>, cx: &Context<Self>) -> Vec<Choice> {
        let agents = match &self.roles {
            Roles::Loaded(agents) => agents.as_slice(),
            Roles::Loading => &[],
        };
        let pick = |role: Option<String>| {
            let composer = cx.entity().downgrade();
            move |_: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = composer.update(cx, |c, cx| {
                    c.commit(Pick::Role(role.clone()), cx);
                    cx.notify();
                });
            }
        };
        let mut items = vec![
            Choice::new("No agent", pick(None))
                .icon(IconName::Prohibit)
                .radio(current.is_none()),
        ];
        items.extend(agents.iter().enumerate().map(|(i, agent)| {
            let item = Choice::new(agent.name.clone(), pick(Some(agent.name.clone())))
                .icon(IconName::Robot)
                .radio(current == Some(agent.name.as_str()));
            if i == 0 { item.separated() } else { item }
        }));
        if !agents.is_empty() {
            let edits = agents
                .iter()
                .map(|agent| {
                    let agent = agent.clone();
                    Choice::new(agent.name.clone(), move |_, cx| open_agent(&agent, cx))
                        .icon(IconName::Robot)
                })
                .collect();
            items.push(
                Choice::submenu("Edit agent", edits)
                    .icon(IconName::PencilSimple)
                    .separated(),
            );
        }
        items
    }
}

/// Opens an agent's file in the editor.
fn open_agent(agent: &Agent, cx: &gpui::App) {
    let path = std::path::PathBuf::from(&agent.path);
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let (dir, name) = (
        dir.to_string_lossy().into_owned(),
        name.to_string_lossy().into_owned(),
    );
    cx.spawn(async move |cx| {
        let opened = cx
            .background_spawn(async move {
                patchwork_services::platform::open_in_editor(&dir, &name, None)
            })
            .await;
        if let Err(e) = opened {
            log::warn!(error:% = e; "could not open the agent: {{error}}");
            // Said where the person looks, not only in the log.
            cx.update(|cx| {
                AppState::set_error(cx, Some(format!("Couldn't open the agent's file. {e}")));
            });
        }
    })
    .detach();
}
