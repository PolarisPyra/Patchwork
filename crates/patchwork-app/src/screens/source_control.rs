//! Source Control in the window: its view of the open project and chat, and what it asks of the
//! workspace.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Entity, WeakEntity, Window, prelude::*};
use patchwork_services::core::chats::Chat;
use patchwork_services::core::orchestration::changes::turn_files::TurnFileState;
use patchwork_services::core::source_control::FileChange;
use crate::source_control::{ChangesView, SourceControlEvent, SourceControlHost};
use patchwork_client::GitModel;
use patchwork_client::AppState;

use crate::window::Workspace;

/// Source Control's view of the workspace: the project's changes and the open chat.
struct Host(WeakEntity<Workspace>);

impl SourceControlHost for Host {
    fn changes<'a>(&self, cx: &'a App) -> &'a [FileChange] {
        &GitModel::read(cx).changes
    }

    fn open_chat<'a>(&self, cx: &'a App) -> Option<&'a Chat> {
        self.0.upgrade()?.read(cx).chat.as_ref()
    }

    fn git_root<'a>(&self, cx: &'a App) -> Option<&'a str> {
        GitModel::read(cx).git_root.as_deref()
    }

    fn has_project(&self, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|w| w.read(cx).project(cx).is_some())
    }

    fn change_focus(&self, cx: &App) -> Option<(String, String)> {
        GitModel::read(cx).change_focus.clone()
    }

    fn reply_files(&self, cx: &App) -> Vec<String> {
        let Some(workspace) = self.0.upgrade() else {
            return Vec::new();
        };
        let w = workspace.read(cx);
        let Some((chat, message)) = &GitModel::read(cx).change_focus else {
            return Vec::new();
        };
        AppState::get(cx)
            .chats
            .iter()
            .map(Arc::as_ref)
            .chain(w.chat.iter())
            .find(|t| &t.id == chat)
            .and_then(|t| t.messages.iter().find(|m| &m.id == message))
            .map(|m| m.files.clone())
            .unwrap_or_default()
    }

    fn turn_file_state(&self, path: &str, cx: &App) -> Option<TurnFileState> {
        let git = GitModel::read(cx);
        let (_, message) = git.change_focus.as_ref()?;
        let files = git.reply_files.get(message)?.turn_files.as_ref()?;
        files.iter().find(|f| f.path == path).map(|f| f.state)
    }
}

impl Workspace {
    /// Makes Source Control for the window, and handles what it asks of the workspace.
    pub(crate) fn new_changes_view(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ChangesView> {
        let host: Rc<dyn SourceControlHost> = Rc::new(Host(cx.entity().downgrade()));
        let view = cx.new(|cx| ChangesView::new(host, window, cx));
        cx.subscribe_in(&view, window, Self::on_source_control)
            .detach();
        view
    }

    /// Does what Source Control asks.
    fn on_source_control(
        &mut self,
        _: &Entity<ChangesView>,
        event: &SourceControlEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SourceControlEvent::LoadGit => self.load_git(cx),
            SourceControlEvent::StartTask { title, text } => {
                self.start_task(title, text.clone(), cx);
            }
            SourceControlEvent::SendTo { chat, prompt } => self.send_to(chat, prompt.clone(), cx),
            SourceControlEvent::OpenChat(id) => self.open_chat(id, cx),
            SourceControlEvent::OpenChange { path, side: None } => {
                self.open_change(path, window, cx);
            }
            SourceControlEvent::OpenChange {
                path,
                side: Some(side),
            } => self.open_change_side(path, *side, window, cx),
            SourceControlEvent::OpenChangeSince { path, since } => {
                self.open_change_since(path, since.clone(), window, cx);
            }
            SourceControlEvent::OpenCommitFile { path, revision } => {
                self.open_commit_file(path, revision.clone(), window, cx);
            }
            SourceControlEvent::ClearChangeFocus => {
                GitModel::update(cx, |git, _| git.change_focus = None);
            }
            SourceControlEvent::AttachFile(path) => {
                let path = path.clone();
                self.composer
                    .update(cx, |c, cx| c.attach_paths(&[path], cx));
            }
            SourceControlEvent::AddDiffToDraft { path, side } => {
                let (root, renamed_from) = {
                    let git = GitModel::read(cx);
                    let Some(root) = git.git_root.clone() else {
                        return;
                    };
                    let renamed_from = git
                        .changes
                        .iter()
                        .find(|c| c.path == *path)
                        .and_then(|c| c.renamed_from.clone());
                    (root, renamed_from)
                };
                let path = path.clone();
                let side = *side;
                let task = cx.background_spawn(async move {
                    patchwork_client::local::core::source_control::git_file_diff(
                        &root,
                        &path,
                        side,
                        renamed_from.as_deref(),
                    )
                    .map(|diff| (path, diff))
                });
                cx.spawn(async move |this, cx| {
                    if let Ok((path, diff)) = task.await
                        && !diff.trim().is_empty()
                    {
                        let snippet = format!("```diff\n# {path}\n{diff}\n```");
                        let _ = this.update(cx, |w, cx| {
                            w.composer
                                .update(cx, |c, cx| c.put_back(&snippet, Vec::new(), cx));
                        });
                    }
                })
                .detach();
            }
        }
    }
}
