//! The orchestrator page in the window, and what it asks of the workspace.

use gpui::{Focusable as _, Entity, Window, prelude::*};
use crate::taskboard::{Orchestrator, OrchestratorEvent};

use crate::window::Workspace;
use patchwork_client::AppState;

impl Workspace {
    /// Makes the orchestrator page, and handles what it asks of the window.
    pub(crate) fn new_orchestrator(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Orchestrator> {
        let orchestrator = cx.new(|cx| Orchestrator::new(window, cx));
        cx.subscribe_in(
            &orchestrator,
            window,
            |this, page, event: &OrchestratorEvent, window, cx| match event {
                OrchestratorEvent::OpenChat(id) => this.open_chat(id, cx),
                OrchestratorEvent::PeekChat(id) => this.peek_chat(id, cx),
                OrchestratorEvent::OpenSettings(page) => {
                    this.open_settings(Some(page), window, cx);
                }
                OrchestratorEvent::StartTask {
                    project,
                    task,
                    pick,
                    text,
                } => this.start_board_task(page, project, (task, pick), text, window, cx),
            },
        )
        .detach();
        orchestrator
    }

    fn start_board_task(
        &mut self,
        page: &Entity<Orchestrator>,
        project: &str,
        (task, pick): (&str, &patchwork_client::local::core::chats::AgentPick),
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project_id = (!project.is_empty()).then(|| project.to_string());
        let settings = &AppState::get(cx).settings;
        let mut new = self
            .composer
            .read(cx)
            .new_chat(project_id.clone(), settings)
            .picked(pick, settings);
        new.model.clone_from(&pick.model);
        new.effort.clone_from(&pick.effort);
        let chat = match self.core.chats().create_linked(new, |c| {
            self.core
                .ticket_start(project, task, std::slice::from_ref(&c.id))
        }) {
            Ok(chat) => chat,
            Err(e) => {
                AppState::set_error(cx, Some(e.to_string()));
                return;
            }
        };
        self.remember_project(project_id, cx);
        self.reload(cx);
        self.keep_chat_draft(&chat.id, text);
        self.reveal_chat(&chat.id, cx);
        window.focus(&self.composer.read(cx).editor.read(cx).focus_handle(cx), cx);
        if self.core.asks_granular(chat.project_id.as_deref()) {
            self.ask_granular(chat.id, window, cx);
        }
        page.update(cx, Orchestrator::reload_tickets);
    }
}
