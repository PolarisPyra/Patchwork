//! The chat's Quilt split panes: the dock under the chat with the terminals, the logs and the
//! screen, the details beside it, the sizes the user leaves them at, and the keys that open,
//! close and switch the dock.

use patchwork_client::AppState;
use std::sync::Arc;

use std::time::Duration;

use quilt::split::{ResizableState, Split, ResizeHandleRenderer};
use gpui::{Axis, AnyElement};
use gpui::{App, Entity, Pixels, Task, Window, prelude::*, px};
use patchwork_services::core::Core;
use patchwork_services::core::settings::Settings;
use patchwork_services::platform::ssh::is_remote;

use super::chat::ChatPanel;
use super::details::DetailsPanel;
use crate::window::Workspace;
use crate::dock::{Dock, DockEvent, DockTab, keep_height, kept_height};

/// Where the width of the details beside the chat is kept.
const DETAILS_WIDTH_KEY: &str = "patchwork-details-width";
/// The narrowest the details start at, before the user has resized them.
const DETAILS_DEFAULT_MIN: f32 = 420.;
/// The narrowest the chat is drawn beside the details; a wider kept width gives way to it.
pub(super) const CHAT_MIN: f32 = 360.;
/// The narrowest the details are drawn, even when that leaves the chat less than [`CHAT_MIN`].
pub(super) const DETAILS_LEAST: f32 = 280.;
/// How long the sizes hold still before they are kept.
const KEEP_SIZES_AFTER: Duration = Duration::from_millis(500);

/// The chat's dock area and what the workspace keeps about it.
pub(crate) struct ChatDock {
    visibility: (bool, bool),
    chat: Entity<ChatPanel>,
    pub(super) details: Entity<DetailsPanel>,
    bottom: Entity<ResizableState>,
    right: Entity<ResizableState>,
    kept: (Pixels, Pixels),
    keep: Option<Task<()>>,
}

fn edge(state: &Entity<ResizableState>) -> ResizeHandleRenderer {
    let state = state.clone();
    std::rc::Rc::new(move |axis, _, cx| {
        Some(patchwork_ui::divider(
            axis,
            state.read(cx).highlighted(),
            cx,
        ))
    })
}

impl ChatDock {
    pub(super) fn layout(&self, dock: &Entity<Dock>, cx: &App) -> AnyElement {
        let panel = dock.read(cx);
        if panel.visible && panel.zoomed {
            return dock.clone().into_any_element();
        }
        let body = Split {
            state: self.bottom.clone(),
            axis: Axis::Vertical,
            leading: false,
            initial: self.kept.0,
            limits: px(96.)..Pixels::MAX,
            flexible_min: px(120.),
            handle: edge(&self.bottom),
            fixed: panel.visible.then(|| dock.clone().into_any_element()),
            flexible: self.chat.clone().into_any_element(),
        };
        Split {
            state: self.right.clone(),
            axis: Axis::Horizontal,
            leading: false,
            initial: self.kept.1,
            limits: px(DETAILS_LEAST)..Pixels::MAX,
            flexible_min: px(CHAT_MIN),
            handle: edge(&self.right),
            fixed: (!self.details.read(cx).is_empty())
                .then(|| self.details.clone().into_any_element()),
            flexible: body.into_any_element(),
        }
        .into_any_element()
    }
    /// The area with the chat in its center, the details beside it and `dock`'s views under it,
    /// both docks closed at the sizes the user left them.
    pub(crate) fn new(
        core: &Core,
        dock: &Entity<Dock>,
        chat: ChatPanel,
        sidebar_width: f32,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let bottom = cx.new(|_| ResizableState::default());
        let right = cx.new(|_| ResizableState::default());
        for state in [&bottom, &right] {
            cx.observe(state, |this, _, cx| {
                this.keep_dock_sizes_later(cx);
                cx.notify();
            })
            .detach();
        }
        cx.observe(dock, |this, dock, cx| {
            let panel = dock.read(cx);
            if this.chat_dock.visibility != (panel.visible, panel.zoomed) {
                this.chat_dock.visibility = (panel.visible, panel.zoomed);
                cx.notify();
            }
        })
        .detach();
        Self {
            bottom,
            right,
            visibility: (false, false),
            chat: cx.new(|_| chat),
            details: cx.new(DetailsPanel::new),
            kept: (
                px(kept_height(core)),
                details_width(core, sidebar_width, window),
            ),
            keep: None,
        }
    }
}

/// The details' width as the user left it, else 46% of the room beside the sidebar, at least
/// [`DETAILS_DEFAULT_MIN`].
fn details_width(core: &Core, sidebar_width: f32, window: &Window) -> Pixels {
    let inner_w = f32::from(quilt::window::window_inner_size(window).width);
    let body = (inner_w - patchwork_ui::ACTIVITY_BAR_W - sidebar_width).max(0.);
    px(kept_width(core.state(DETAILS_WIDTH_KEY).as_deref())
        .unwrap_or_else(|| (body * 0.46).max(DETAILS_DEFAULT_MIN)))
}

/// A kept width, when one usable was kept.
fn kept_width(kept: Option<&str>) -> Option<f32> {
    kept.and_then(|w| w.parse::<f32>().ok())
        .filter(|w| w.is_finite() && *w > 0.)
}

/// The panel, closed, at the height the user left it.
pub(crate) fn new_panel(
    core: Arc<Core>,
    settings: &Settings,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<Dock> {
    let panel = cx.new(|cx| Dock::new(core, settings, cx));
    cx.subscribe_in(
        &panel,
        window,
        |this, panel, e: &DockEvent, window, cx| match e {
            DockEvent::AddSelection => {
                if this.composer_shown()
                    && let Some(output) = panel.update(cx, |dock, _| dock.selected_output())
                {
                    this.composer.update(cx, |composer, cx| {
                        composer.add_terminal_output(output, window, cx);
                    });
                }
            }
            DockEvent::Close => this.close_panel(window, cx),
            DockEvent::StateChanged => {
                this.status_region.update(cx, |_, cx| cx.notify());
            }
            DockEvent::SettingsChanged => {
                AppState::update(cx, AppState::reload_settings);
                cx.notify();
            }
        },
    )
    .detach();
    panel
}

impl Workspace {
    /// Hands the panel the settings and the folder new terminals start in: the open task's
    /// worktree, or else the open project's folder.
    pub(crate) fn sync_panel(&mut self, cx: &mut Context<Self>) {
        let host = self.machine_host(cx);
        let cwd = self
            .project(cx)
            .filter(|p| p.host() == host.as_deref())
            .map(|p| self.local_chat_folder().unwrap_or_else(|| p.path.clone()));
        let settings = AppState::get(cx).settings.shared();
        let can_reply = self.composer_shown();
        self.dock.update(cx, |p, cx| {
            p.can_reply = can_reply;
            p.sync(&settings, host, cwd, cx);
        });
    }

    pub(crate) fn open_panel(&mut self, tab: DockTab, cx: &mut Context<Self>) {
        self.sync_panel(cx);
        self.dock.update(cx, |p, cx| p.show(tab, cx));
        cx.notify();
    }

    /// Runs the command `launch` starts in a new terminal tab called `name`, and shows it.
    pub(crate) fn show_in_terminal(
        &mut self,
        launch: patchwork_services::core::terminal::Launch,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.sync_panel(cx);
        self.dock.update(cx, |p, cx| {
            p.open_terminal_tab(cx);
            p.run_named(launch, Some(name), cx);
        });
        cx.notify();
    }

    pub(crate) fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panel_open(cx) {
            return;
        }
        let had_focus = self.dock.read(cx).contains_focus(window, cx);
        self.dock.update(cx, Dock::hide);
        if had_focus {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The terminal key opens the terminal, focuses it if the panel shows something else, and
    /// closes the panel from inside it. It opens on a shell in the open task's worktree or the
    /// open project's folder, starting one there when none exists.
    pub(crate) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.dock.read(cx);
        if panel.visible && panel.tab == DockTab::Terminal && panel.terminal_focused(window) {
            return self.close_panel(window, cx);
        }
        self.open_panel(DockTab::Terminal, cx);
        self.dock.update(cx, |p, cx| p.focus_terminal(window, cx));
    }

    /// The open task's worktree when it is on this computer.
    fn local_chat_folder(&self) -> Option<String> {
        self.chat_folder().filter(|f| !is_remote(f))
    }

    pub(crate) fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_panel(cx);
        self.dock.update(cx, |p, cx| {
            p.new_terminal(cx);
            p.focus_terminal(window, cx);
        });
        cx.notify();
    }

    /// Opens a new terminal in the folder `cwd` on the project's machine.
    pub fn new_terminal_in(&mut self, cwd: String, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_panel(cx);
        self.dock.update(cx, |p, cx| {
            p.new_terminal_in(cwd, cx);
            p.focus_terminal(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel_open(cx) {
            self.close_panel(window, cx);
        } else {
            let tab = self.dock.read(cx).tab;
            self.open_panel(tab, cx);
        }
    }

    pub(crate) fn toggle_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dock = self.dock.read(cx);
        if dock.visible && dock.tab == DockTab::Output {
            self.close_panel(window, cx);
        } else {
            self.open_panel(DockTab::Output, cx);
        }
    }

    pub(crate) fn toggle_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(saved) = self.focus_restore.take() {
            self.view = saved.view;
            if let Some(tab) = saved.dock_tab {
                self.open_panel(tab, cx);
            }
            cx.notify();
            return;
        }
        let saved_view = self.view;
        let saved_dock = self.panel_open(cx).then(|| self.dock.read(cx).tab);
        self.focus_restore = Some(crate::window::FocusRestore {
            view: saved_view,
            dock_tab: saved_dock,
        });
        self.view = None;
        if saved_dock.is_some() {
            self.close_panel(window, cx);
        }
        self.composer.update(cx, |c, cx| c.focus(window, cx));
        cx.notify();
    }

    /// Whether the panel under the chat shows.
    pub(crate) fn panel_open(&self, cx: &App) -> bool {
        self.dock.read(cx).visible
    }

    /// Keeps the docks' sizes once they hold still, as a drag of an edge changes them on every
    /// move.
    fn keep_dock_sizes_later(&mut self, cx: &mut Context<Self>) {
        self.chat_dock.keep = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(KEEP_SIZES_AFTER).await;
            let _ = this.update(cx, Self::keep_dock_sizes);
        }));
    }

    fn keep_dock_sizes(&mut self, cx: &mut Context<Self>) {
        let (kept_height, kept_width) = self.chat_dock.kept;
        let height = self.chat_dock.bottom.read(cx).preferred(kept_height);
        let width = self.chat_dock.right.read(cx).preferred(kept_width);
        if height != kept_height {
            keep_height(&self.core, f32::from(height));
        }
        if width != kept_width {
            let width = f32::from(width).round().to_string();
            if let Err(e) = self.core.set_state(DETAILS_WIDTH_KEY, &width) {
                log::warn!(error:% = e; "could not keep the details' width: {{error}}");
            }
        }
        self.chat_dock.kept = (height, width);
    }
}
