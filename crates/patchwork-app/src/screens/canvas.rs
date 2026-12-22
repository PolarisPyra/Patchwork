//! The canvas beside the chat and what opens in it.

use patchwork_client::GitModel;
use gpui::{App, WeakEntity, Window, prelude::*};
use patchwork_services::core::chats::Message;
use patchwork_services::core::source_control::FileChange;
use std::rc::Rc;
use std::sync::Arc;

use crate::canvas::{Canvas, CanvasEvent, CanvasHost, CanvasTab};
use crate::window::Workspace;

/// The canvas's view of the workspace: the open chat's messages and the project's changes.
struct Host(WeakEntity<Workspace>);

impl CanvasHost for Host {
    fn open_change(&self, root: &str, path: &str, window: &mut Window, cx: &mut App) {
        let git = GitModel::read(cx);
        if git.git_root.as_deref() == Some(root) && git.changes.iter().any(|c| c.path == path) {
            let _ = self
                .0
                .update(cx, |workspace, cx| workspace.open_change(path, window, cx));
        }
    }

    fn message(&self, id: &str, cx: &App) -> Option<Arc<Message>> {
        let workspace = self.0.upgrade()?;
        let chat = workspace.read(cx).chat.as_ref()?;
        chat.messages.iter().find(|m| m.id == id).cloned()
    }

    fn change(&self, path: &str, cx: &App) -> Option<FileChange> {
        GitModel::read(cx)
            .changes
            .iter()
            .find(|c| c.path == path)
            .cloned()
    }

    fn chat_id(&self, cx: &App) -> Option<String> {
        let workspace = self.0.upgrade()?;
        workspace.read(cx).chat.as_ref().map(|chat| chat.id.clone())
    }
}

impl Workspace {
    /// Opens a changed file's diff, or the file itself when it has no changes.
    pub fn open_change(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A file in conflict opens on its code, where its conflicts are settled.
        let change = GitModel::read(cx).changes.iter().find(|c| c.path == path);
        let tab = if change.is_some_and(|c| c.status != "conflicted") {
            CanvasTab::Diff
        } else {
            CanvasTab::Code
        };
        let Some(project) = self.project(cx) else {
            return;
        };
        // The file is in the folder Source Control shows, which may be the task's worktree.
        let root = GitModel::read(cx)
            .git_root
            .clone()
            .unwrap_or_else(|| project.path.clone());
        self.open_canvas_at(path, root, None, tab, window, cx);
    }

    /// Opens a changed file's diff showing one part of it: what is staged, or what is not.
    pub fn open_change_side(
        &mut self,
        path: &str,
        side: patchwork_services::core::source_control::DiffSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_change(path, window, cx);
        // The canvas reads its diff once this update ends.
        if let Some(canvas) = &self.canvas {
            canvas.update(cx, |canvas, _| canvas.side = side);
        }
    }

    /// Opens a file's diff from commit `since`, where a task's branch left the branch it goes
    /// back into, to the file as it is now.
    pub fn open_change_since(
        &mut self,
        path: &str,
        since: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = GitModel::read(cx).git_root.clone() else {
            return;
        };
        self.open_canvas_at(path, root, None, CanvasTab::Diff, window, cx);
        // The canvas reads its diff once this update ends.
        if let Some(canvas) = &self.canvas {
            canvas.update(cx, |canvas, _| canvas.since = Some(since));
        }
    }

    /// Opens what `revision` changed in `path` on the Diff tab.
    pub fn open_commit_file(
        &mut self,
        path: &str,
        revision: patchwork_services::core::source_control::FileRevision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = match GitModel::read(cx).git_root.clone() {
            Some(root) => root,
            None => match self.project(cx) {
                Some(project) => project.path.clone(),
                None => return,
            },
        };
        self.open_canvas_at(path, root, None, CanvasTab::Diff, window, cx);
        if let Some(canvas) = &self.canvas {
            canvas.update(cx, |canvas, cx| canvas.show_revision(revision, cx));
        }
    }

    /// Opens `path` in the file panel, on `tab`, with the reply it came from.
    pub fn open_canvas(
        &mut self,
        path: &str,
        message: Option<Message>,
        tab: CanvasTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A reply's files are in the folder its task worked in, which may be its worktree, and a
        // chat without a project works in its scratch folder.
        let root = match self.project(cx) {
            Some(project) => message
                .as_ref()
                .and_then(|_| self.chat_folder())
                .unwrap_or_else(|| project.path.clone()),
            None => match self.scratch_folder() {
                Some(folder) => folder,
                None => return,
            },
        };
        self.open_canvas_at(path, root, message, tab, window, cx);
    }

    /// Opens the file a link in a reply names, on its code. A relative path is in the folder the
    /// chat works in; an absolute one under that folder is taken as relative to it, and one
    /// outside it opens in its own folder.
    pub fn open_linked_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let folder = match self.project(cx) {
            Some(project) => self.chat_folder().unwrap_or_else(|| project.path.clone()),
            None => match self.scratch_folder() {
                Some(folder) => folder,
                None => return,
            },
        };
        let file = std::path::Path::new(path);
        let (root, path) = if file.is_absolute() {
            if let Ok(inside) = file.strip_prefix(&folder) {
                (folder, inside.to_string_lossy().into_owned())
            } else {
                let (Some(parent), Some(name)) = (file.parent(), file.file_name()) else {
                    return;
                };
                (
                    parent.to_string_lossy().into_owned(),
                    name.to_string_lossy().into_owned(),
                )
            }
        } else {
            (folder, path.trim_start_matches("./").to_string())
        };
        self.open_canvas_at(&path, root, None, CanvasTab::Code, window, cx);
    }

    /// Opens `path`, in the folder `root`, in the file panel on `tab`, with the reply it came
    /// from.
    pub fn open_canvas_at(
        &mut self,
        path: &str,
        root: String,
        message: Option<Message>,
        tab: CanvasTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.canvas_key(cx) else {
            return;
        };
        let host: Rc<dyn CanvasHost> = Rc::new(Host(cx.entity().downgrade()));
        let path = Some(path.to_string());
        let canvas = cx.new(|cx| Canvas::new(host, id, root, path, message, tab, window, cx));
        cx.subscribe(&canvas, Self::on_canvas).detach();
        self.canvas = Some(canvas);
        cx.notify();
    }

    /// Opens the canvas on its Browser tab, the open chat's browser, at `url` when one is given.
    /// A page already there is shown as it is, not loaded again.
    pub fn open_browser(
        &mut self,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.canvas_key(cx) else {
            return;
        };
        if let Some(canvas) = self
            .canvas
            .as_ref()
            .filter(|canvas| canvas.read(cx).project_id == id)
        {
            canvas.update(cx, |canvas, cx| canvas.show_browser(url, cx));
            cx.notify();
            return;
        }
        let root = match self.project(cx) {
            Some(project) => self.chat_folder().unwrap_or_else(|| project.path.clone()),
            None => self.scratch_folder().unwrap_or_default(),
        };
        let host: Rc<dyn CanvasHost> = Rc::new(Host(cx.entity().downgrade()));
        let canvas = cx.new(|cx| {
            let mut canvas =
                Canvas::new(host, id, root, None, None, CanvasTab::Browser, window, cx);
            canvas.browser_url = url;
            canvas
        });
        cx.subscribe(&canvas, Self::on_canvas).detach();
        self.canvas = Some(canvas);
        cx.notify();
    }

    /// Does what the canvas asks of the workspace.
    fn on_canvas(&mut self, _: gpui::Entity<Canvas>, event: &CanvasEvent, cx: &mut Context<Self>) {
        match event {
            CanvasEvent::Close => self.close_canvas(cx),
            CanvasEvent::LayoutChanged => {
                let mode = cx.default_global::<crate::canvas::Layout>().0;
                let value = if mode == crate::canvas::DiffMode::Split {
                    "split"
                } else {
                    "unified"
                };
                if let Err(error) = self.core.set_state(crate::canvas::LAYOUT_KEY, value) {
                    patchwork_client::AppState::set_error(
                        cx,
                        Some(format!("Couldn't save diff layout. {error}")),
                    );
                }
            }
            CanvasEvent::GitChanged => self.load_git(cx),
            CanvasEvent::Review { project, text } => self.send_review(project, text.clone(), cx),
            CanvasEvent::AddSnippet(snippet) => {
                let snippet = snippet.clone();
                self.composer
                    .update(cx, |c, cx| c.put_back(&snippet, Vec::new(), cx));
            }
            CanvasEvent::AddPage { text, picture } => {
                let (text, picture) = (text.clone(), picture.clone());
                self.composer.update(cx, |c, cx| {
                    c.put_back(&text, Vec::new(), cx);
                    if let Some(picture) = picture {
                        c.attach_paths(&[picture], cx);
                    }
                });
            }
        }
    }

    pub fn close_canvas(&mut self, cx: &mut Context<Self>) {
        self.canvas = None;
        cx.notify();
    }

    /// The review notes go to the open chat when it works in their project, else to a new task.
    pub fn send_review(&mut self, project: &str, text: String, cx: &mut Context<Self>) {
        let open = self
            .chat
            .as_ref()
            .filter(|t| t.project_id.as_deref() == Some(project))
            .map(|t| t.id.clone());
        match open {
            Some(id) => self.send_to(&id, text, cx),
            None => self.start_task("Review", text, cx),
        }
    }

    /// What shows in the dock beside the chat while its project is the open one: the file panel.
    pub(crate) fn canvas_area(&self, cx: &App) -> Option<gpui::AnyView> {
        let key = self.canvas_key(cx);
        self.canvas
            .as_ref()
            .filter(|canvas| Some(&canvas.read(cx).project_id) == key.as_ref())
            .map(|canvas| canvas.clone().into())
    }

    /// Whom the file panel belongs to: the open project, or the open chat when it has none.
    fn canvas_key(&self, cx: &App) -> Option<String> {
        if let Some(project) = self.project(cx) {
            return Some(project.id.clone());
        }
        let chat = self.chat.as_ref().filter(|c| c.project_id.is_none())?;
        Some(format!("chat:{}", chat.id))
    }

    /// The scratch folder the open chat works in when it has no project.
    fn scratch_folder(&self) -> Option<String> {
        let chat = self.chat.as_ref().filter(|c| c.project_id.is_none())?;
        Some(self.core.chat_dir(&chat.id).to_string_lossy().into_owned())
    }
}
