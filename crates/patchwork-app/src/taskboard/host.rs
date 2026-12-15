//! What the orchestrator asks of the window that holds it.

use gpui::{App, EventEmitter, FocusHandle, WeakEntity, Window, div, prelude::*};
use patchwork_client::AppState;
use patchwork_client::local::core::chats::Chat;
use patchwork_client::local::core::projects::Project;
use patchwork_ui::Theme;
use crate::chat::{ChatHost, Outgoing, WorktreeParts};

use crate::taskboard::Orchestrator;

/// What the orchestrator asks of the window that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchestratorEvent {
    /// Open chat `0` as usual.
    OpenChat(String),
    /// Open chat `0` read-only, as a subagent shows.
    PeekChat(String),
    /// Open Settings at a page.
    OpenSettings(&'static str),
    StartTask {
        project: String,
        task: String,
        pick: patchwork_client::local::core::chats::AgentPick,
        text: String,
    },
}

impl EventEmitter<OrchestratorEvent> for Orchestrator {}

pub(super) struct PageHost(pub(super) WeakEntity<Orchestrator>);

impl ChatHost for PageHost {
    fn chat<'a>(&self, _: &'a App) -> Option<&'a Chat> {
        None
    }

    fn project<'a>(&self, cx: &'a App) -> Option<&'a Project> {
        let id = self.0.upgrade()?.read(cx).project_id(cx)?;
        AppState::get(cx)
            .settings
            .projects
            .iter()
            .find(|p| p.id == id)
    }

    fn folder_missing(&self, _: &App) -> bool {
        false
    }

    fn has_queued(&self, _: &App) -> bool {
        false
    }

    fn answering(&self, _: &App) -> bool {
        false
    }

    fn focus(&self, _: &App) -> Option<FocusHandle> {
        None
    }

    fn worktree(&self, _: &Theme, _: &mut App) -> WorktreeParts {
        WorktreeParts {
            strip: None,
            files: None,
            pick: div().into_any_element(),
            told: None,
        }
    }

    fn answer(&self, _: String, _: &mut App) {}

    fn send(&self, _: Outgoing, _: &mut Window, _: &mut App) {}

    fn picks_project(&self, _: &App) -> bool {
        false
    }
}
