//! The card's dropdowns: the rows each offers.

// Rust guideline compliant 2026-11-23

use patchwork_design_theme::logos::{AGENT_KINDS, agent_label};
use gpui::{SharedString, WeakEntity, Window, prelude::*, px};
use patchwork_client::local::core::chats::Granular;
use patchwork_model::provider::ModelOption;

use super::card::{GranularDialog, Part, Slot, agent_of, edit, pick_of, set_agent};
use patchwork_design_theme::text::effort_label;
use gpui::component::menu::{PopupMenu, PopupMenuItem};

/// A menu row that makes `change` to the card's settings.
fn choice(
    dialog: &WeakEntity<GranularDialog>,
    label: impl Into<SharedString>,
    checked: bool,
    change: impl Fn(&mut Granular) + 'static,
) -> PopupMenuItem {
    let dialog = dialog.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, _, cx| {
            let _ = dialog.update(cx, |d, cx| {
                change(&mut d.value);
                d.error = None;
                cx.notify();
            });
        })
}

impl GranularDialog {
    /// The rows of the dropdown for one part of a slot.
    fn items(&self, slot: Slot, part: Part, this: &WeakEntity<Self>) -> Vec<PopupMenuItem> {
        let value = &self.value;
        let pick = pick_of(value, slot);
        if part == Part::Agent {
            let current = pick.map(|p| p.agent);
            let none = (slot == Slot::Executor).then(|| {
                choice(this, "None", current.is_none(), move |v| {
                    set_agent(v, slot, None);
                })
            });
            let agents = AGENT_KINDS
                .into_iter()
                .filter(|kind| self.settings.agents.contains(kind))
                .map(|kind| {
                    let to = self.default_pick(Some(kind));
                    choice(this, agent_label(kind), current == Some(kind), move |v| {
                        set_agent(v, slot, Some(to.clone()));
                    })
                });
            return none.into_iter().chain(agents).collect();
        }
        let Some(agent) = agent_of(value, slot) else {
            return Vec::new();
        };
        let models = self.models_of(agent);
        let model = pick.and_then(|p| p.model.clone());
        if part == Part::Effort {
            let current = pick.and_then(|p| p.effort.clone());
            let default = choice(this, "Default", current.is_none(), move |v| {
                edit(v, slot, |p| p.effort = None);
            });
            let levels = agent
                .model_efforts(model.as_deref(), models)
                .into_iter()
                .map(|level| {
                    let checked = current.as_deref() == Some(level.as_str());
                    choice(this, effort_label(&level), checked, move |v| {
                        edit(v, slot, |p| p.effort = Some(level.clone()));
                    })
                });
            return std::iter::once(default).chain(levels).collect();
        }
        // A model keeps the effort only when it takes that level.
        let to_model = |id: Option<String>| {
            let takes = agent.model_efforts(id.as_deref(), models);
            move |v: &mut Granular| {
                edit(v, slot, |p| {
                    p.model.clone_from(&id);
                    p.effort = p.effort.take().filter(|e| takes.contains(e));
                });
            }
        };
        let default = choice(this, "Default", model.is_none(), to_model(None));
        let listed = models
            .unwrap_or_default()
            .iter()
            .filter(|m| !m.is_legacy || m.id == model)
            .filter_map(|m: &ModelOption| {
                let id = m.id.clone()?;
                let checked = model.as_deref() == Some(id.as_str());
                Some(choice(this, m.label.clone(), checked, to_model(Some(id))))
            });
        std::iter::once(default).chain(listed).collect()
    }

    /// The builder of the dropdown for one part of a slot, which reads its rows as it opens.
    pub(super) fn menu(
        this: WeakEntity<Self>,
        slot: Slot,
        part: Part,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        move |menu, _, cx| {
            let menu = menu.min_w(px(160.)).max_h(px(420.)).scrollable(true);
            let Some(dialog) = this.upgrade() else {
                return menu;
            };
            dialog
                .read(cx)
                .items(slot, part, &this)
                .into_iter()
                .fold(menu, PopupMenu::item)
        }
    }
}
