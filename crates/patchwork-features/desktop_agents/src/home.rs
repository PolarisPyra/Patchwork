//! An agent's home: the agent as last saved, its fields, what is open, and what the page does.

// Rust guideline compliant 2026-10-09

use patchwork_client::AppState;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use gpui::{Entity, FocusHandle, Focusable, PathPromptOptions, Subscription, Window, prelude::*};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::agents::{
    BlockedTools, Agent, AgentUsage, KnowledgeFile, STARTING_POINTS,
};
use patchwork_model::permissions::PermissionKind;
use gpui::component::input::{InputEvent, InputState};
use crate::host::{AgentEvent, AgentHost};
use super::sections::Drill;

/// The tabs of the details beside the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Details,
    Library,
    Computer,
}

impl Tab {
    pub const ALL: [(Tab, &'static str); 3] = [
        (Tab::Details, "Details"),
        (Tab::Library, "Library"),
        (Tab::Computer, "Computer"),
    ];

    /// Where `self` sits in [`Tab::ALL`], the order the tab bar draws.
    pub fn index(self) -> usize {
        Tab::ALL
            .iter()
            .position(|(tab, _)| *tab == self)
            .unwrap_or_default()
    }

    /// The tab drawn at `index` in the tab bar.
    pub fn from_index(index: usize) -> Option<Tab> {
        Tab::ALL.get(index).map(|(tab, _)| *tab)
    }
}

/// How much of the page is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The whole page, in place of a chat.
    Page,
    /// Only the details, beside the agent's chat, which shows or hides them.
    BesideChat,
}

/// An agent's home, drawn whole in place of a chat or as details beside the agent's chat.
pub struct AgentPage {
    pub(super) host: Rc<dyn AgentHost>,
    pub(super) core: Arc<Core>,
    pub agent: Agent,
    pub(super) tab: Tab,
    pub(super) name: Entity<InputState>,
    /// The linked project picked for the next run; None until one is picked.
    pub(super) run_in: Option<String>,
    pub(super) knowledge: Vec<KnowledgeFile>,
    /// The agent's runs, listed as its conversations; None until read.
    pub(super) usage: Option<AgentUsage>,
    /// A run is being started.
    pub starting: bool,
    /// The details are shown beside the conversation.
    pub(super) details_open: bool,
    /// Whether the page is drawn whole, or only its details beside the agent's chat.
    pub layout: Layout,
    /// The page open in place of the tab, if any.
    pub(super) drill: Option<Drill>,
    /// What the agent is told, read when the Inspector opens; None until read.
    pub(super) brief: Option<Result<String, String>>,
    /// The starting points were closed without picking one.
    pub(super) start_closed: bool,
    /// The MCP servers the agent could block, read when the Computer tab opens.
    pub(super) servers: Vec<String>,
    pub(super) focus: FocusHandle,
    /// Enter in the name field, and the field losing focus, which saves the name.
    _name_events: [Subscription; 2],
}

impl std::fmt::Debug for AgentPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentPage")
            .field("agent", &self.agent.id)
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

impl Focusable for AgentPage {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AgentPage {
    /// The page for `agent`, drawn as `layout` says, in the window `host` reads from.
    pub fn new(
        host: Rc<dyn AgentHost>,
        core: Arc<Core>,
        agent: Agent,
        layout: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        // Enter moves the cursor out, which saves the name.
        let name_events =
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    window.focus(&this.focus, cx);
                }
            });
        let focus = name.read(cx).focus_handle(cx);
        let name_blur = cx.on_focus_out(&focus, window, |this, _, _, cx| this.save_name(cx));
        let mut page = Self {
            host,
            core,
            agent,
            tab: Tab::Details,
            name,
            run_in: None,
            knowledge: Vec::new(),
            usage: None,
            starting: false,
            details_open: false,
            layout,
            drill: None,
            brief: None,
            start_closed: false,
            servers: Vec::new(),
            focus: cx.focus_handle(),
            _name_events: [name_events, name_blur],
        };
        page.load_knowledge(cx);
        page.load_usage(cx);
        // Made while the window's workspace is being drawn, which the composer belongs to.
        if layout == Layout::Page {
            cx.defer_in(window, |this, window, cx| this.focus_composer(window, cx));
        }
        page
    }

    /// Shows the error in the window's error banner.
    fn fail(&self, error: &impl ToString, cx: &mut Context<Self>) {
        let error = error.to_string();
        AppState::set_error(cx, Some(error));
    }

    pub(super) fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.drill = None;
        match tab {
            Tab::Details => self.load_usage(cx),
            Tab::Library => self.load_knowledge(cx),
            Tab::Computer => self.load_servers(cx),
        }
        cx.notify();
    }

    /// Saves `agent` off the UI thread, and shows it as saved, or the error and the agent as it was.
    fn save(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.save_agent(agent),
            move |this, saved, cx| {
                match saved {
                    Ok(agent) => this.show_saved(agent, cx),
                    Err(e) => {
                        this.fail(&e, cx);
                        // A name turned down goes back to the saved one.
                        this.show_saved(this.agent.clone(), cx);
                    }
                }
                this.refresh_sidebar(cx);
            },
        );
    }

    /// Shows `agent` as saved: its name in the name field, and a project it no longer works in
    /// no longer picked.
    pub fn show_saved(&mut self, agent: Agent, cx: &mut Context<Self>) {
        if agent.id != self.agent.id {
            return;
        }
        if let Some(run_in) = &self.run_in
            && !agent.projects.contains(run_in)
        {
            self.run_in = None;
        }
        self.agent = agent;
        cx.notify();
    }

    /// Saves the name when it changed.
    fn save_name(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        if name == self.agent.name {
            return;
        }
        let agent = Agent {
            name,
            ..self.agent.clone()
        };
        self.save(agent, cx);
    }

    /// Shows the name as a field, with the cursor in it.
    pub(super) fn edit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.agent.name.clone();
        self.name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        let focus = self.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Drops the typed name and shows the saved one.
    pub(super) fn cancel_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.agent.name.clone();
        self.name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        window.focus(&self.focus, cx);
    }

    pub(super) fn toggle_project(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut agent = self.agent.clone();
        if agent.projects.iter().any(|p| p == id) {
            agent.projects.retain(|p| p != id);
        } else {
            agent.projects.push(id.to_string());
        }
        self.save(agent, cx);
    }

    /// Blocks the agent's runs from a kind of call, or lets them make it again.
    pub(super) fn toggle_kind(&mut self, kind: PermissionKind, cx: &mut Context<Self>) {
        let mut blocked = self.agent.blocked.clone();
        if blocked.kinds.contains(&kind) {
            blocked.kinds.retain(|k| *k != kind);
        } else {
            blocked.kinds.push(kind);
        }
        self.save_blocked(blocked, cx);
    }

    /// Blocks the agent's runs from MCP server `name`, or lets them use it again.
    pub(super) fn toggle_server(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut blocked = self.agent.blocked.clone();
        if blocked.servers.iter().any(|s| s == name) {
            blocked.servers.retain(|s| s != name);
        } else {
            blocked.servers.push(name.to_string());
        }
        self.save_blocked(blocked, cx);
    }

    /// Saves the blocked tools off the UI thread, and shows the agent as saved.
    fn save_blocked(&mut self, blocked: BlockedTools, cx: &mut Context<Self>) {
        let (core, id) = (Arc::clone(&self.core), self.agent.id.clone());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.set_agent_blocked(&id, blocked),
            move |this, saved, cx| match saved {
                Ok(agent) => this.show_saved(agent, cx),
                Err(e) => this.fail(&e, cx),
            },
        );
    }

    /// Reads the MCP servers the agent could block, off the UI thread.
    fn load_servers(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.mcp_server_names(),
            move |this, names, cx| {
                this.servers = names;
                cx.notify();
            },
        );
    }

    pub(super) fn set_run_in(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.run_in = project;
        cx.notify();
    }

    /// The agent's linked projects that still exist, as id and name.
    pub(super) fn linked_projects(&self) -> Vec<(String, String)> {
        let projects = self.core.settings().projects;
        self.agent
            .projects
            .iter()
            .filter_map(|id| projects.iter().find(|p| &p.id == id))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect()
    }

    /// Where the next run works: the project picked, else the first linked one. None when no
    /// project is linked, and the run works in the agent's folder.
    #[must_use]
    pub fn run_place(&self) -> Option<String> {
        let linked = self.linked_projects();
        self.run_in
            .clone()
            .filter(|id| linked.iter().any(|(l, _)| l == id))
            .or_else(|| linked.into_iter().next().map(|(id, _)| id))
    }

    /// Shows whether a run is being started.
    pub fn set_starting(&mut self, starting: bool, cx: &mut Context<Self>) {
        self.starting = starting;
        cx.notify();
    }

    /// Asks for files and gives the agent a copy of each.
    pub(super) fn add_files(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let id = self.agent.id.clone();
        patchwork_design_theme::tasks::pick_paths(
            cx,
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: None,
            },
            move |_, paths, cx| {
                patchwork_design_theme::tasks::off_thread(
                    cx,
                    move || {
                        let errors: Vec<String> = paths
                            .iter()
                            .filter_map(|path: &PathBuf| core.add_knowledge(&id, path).err())
                            .map(|e| e.to_string())
                            .collect();
                        (errors, core.knowledge_files(&id))
                    },
                    move |this, added, cx| {
                        let (errors, files) = added;
                        this.knowledge = files;
                        if !errors.is_empty() {
                            this.fail(&errors.join("\n"), cx);
                        }
                        cx.notify();
                    },
                );
            },
        );
    }

    pub(super) fn remove_file(&mut self, name: &str, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let (id, name) = (self.agent.id.clone(), name.to_string());
        let task = cx.background_spawn(async move {
            let removed = core.remove_knowledge(&id, &name);
            (removed, core.knowledge_files(&id))
        });
        cx.spawn(async move |this, cx| {
            let (removed, files) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.knowledge = files;
                if let Err(e) = removed {
                    this.fail(&e, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_knowledge(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let id = self.agent.id.clone();
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.knowledge_files(&id),
            move |this, files, cx| {
                this.knowledge = files;
                cx.notify();
            },
        );
    }

    pub fn load_usage(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        let id = self.agent.id.clone();
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.agent_usage(&id),
            move |this, usage, cx| {
                this.usage = Some(usage);
                cx.notify();
            },
        );
    }

    pub(super) fn open_run(&self, chat_id: &str, cx: &mut Context<Self>) {
        cx.emit(AgentEvent::OpenChat {
            id: chat_id.to_string(),
            find: false,
        });
    }

    /// Puts the cursor in the message field.
    pub(super) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.host.composer_editor(cx) {
            window.focus(&editor.read(cx).focus_handle(cx), cx);
        }
    }

    /// Shows or hides the details beside the conversation.
    pub(super) fn toggle_details(&mut self, cx: &mut Context<Self>) {
        if self.layout == Layout::BesideChat {
            cx.emit(AgentEvent::ToggleDetails);
            return;
        }
        self.details_open = !self.details_open;
        cx.notify();
    }

    /// Whether the starting points are offered: while the agent has no instructions and they
    /// were not closed.
    pub(super) fn offers_start(&self) -> bool {
        !self.start_closed && self.agent.instructions.trim().is_empty()
    }

    /// Starts the agent in starting point `index`: its instructions, then the message field. The
    /// last one, Something else, goes straight to the message field.
    pub(super) fn pick_start(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(point) = STARTING_POINTS.get(index) else {
            return;
        };
        if point.instructions.is_empty() {
            self.close_start(window, cx);
            return;
        }
        self.start_closed = true;
        let agent = Agent {
            instructions: point.instructions.to_string(),
            ..self.agent.clone()
        };
        self.save(agent, cx);
        self.focus_composer(window, cx);
    }

    /// Closes the starting points without picking one.
    pub(super) fn close_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_closed = true;
        self.focus_composer(window, cx);
        cx.notify();
    }

    /// Has the sidebar show the agent's name as saved.
    fn refresh_sidebar(&self, cx: &mut Context<Self>) {
        AppState::update(cx, AppState::reload_agents);
    }
}
