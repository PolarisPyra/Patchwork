//! The chat's gpui-kit dock area: the dock under the chat with the terminals, the logs and the
//! screen, the details beside it, the sizes the user leaves them at, and the keys that open,
//! close and switch the dock.

use patchwork_client::AppState;
use std::sync::Arc;

use std::time::Duration;

use gpui::component::dock::{
    self as kit, DockArea, DockLayout, DockPlacement, DockSkin, DockToggleEvent, PanelId,
    panel_handle,
};
use gpui::{App, Entity, Pixels, Task, Window, prelude::*, px};
use patchwork_services::core::Core;
use patchwork_services::core::settings::Settings;
use patchwork_services::platform::ssh::is_remote;

use super::chat::ChatPanel;
use super::details::DetailsPanel;
use crate::window::Workspace;
use crate::dock::{Dock, DockEvent, DockPanel, DockTab, keep_height, kept_height};

/// Where the width of the details beside the chat is kept.
const DETAILS_WIDTH_KEY: &str = "patchwork-details-width";
/// The narrowest the details start at, before the user has resized them.
const DETAILS_DEFAULT_MIN: f32 = 420.;
/// The narrowest the chat is drawn beside the details; a wider kept width gives way to it.
const CHAT_MIN: f32 = 360.;
/// The narrowest the details are drawn, even when that leaves the chat less than [`CHAT_MIN`].
const DETAILS_LEAST: f32 = 280.;
/// How long the sizes hold still before they are kept.
const KEEP_SIZES_AFTER: Duration = Duration::from_millis(500);

/// The chat's dock area and what the workspace keeps about it.
pub(crate) struct ChatDock {
    /// gpui-kit's dock area: the chat in the center, the details in the right dock and the
    /// dock's views in the bottom dock.
    pub(crate) area: Entity<DockArea>,
    pub(crate) details: Entity<DetailsPanel>,
    panels: [Entity<DockPanel>; 2],
    /// The [`Dock`] was shown, hidden or switched since the area last followed it.
    stale: bool,
    /// The bottom dock's height and the right dock's width as last kept.
    kept: (Pixels, Pixels),
    /// The narrower width the details are drawn at while the window is too narrow for the kept
    /// one beside the chat. It is never kept, so the kept width comes back as the window widens.
    fitted: Option<Pixels>,
    keep: Option<Task<()>>,
}

impl ChatDock {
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
        let (area, skin) = DockSkin::dock_area("patchwork.chat", Some(1), window, cx);
        // The dock opens from the status bar and its keys, so a closed one takes no room.
        skin.set_collapsed_tab_bar_visible(false, cx);
        let chat = cx.new(|_| chat);
        let details = cx.new(DetailsPanel::new);
        let panels = DockPanel::for_each_view(dock, cx);
        let kept = (
            px(kept_height(core)),
            details_width(core, sidebar_width, window),
        );
        area.update(cx, |area, cx| {
            area.set_center(
                DockLayout::tabs().panel_view(panel_handle(chat), cx),
                window,
                cx,
            );
            area.set_dock(
                DockPlacement::Right,
                DockLayout::tabs().panel_view(panel_handle(details.clone()), cx),
                window,
                cx,
            );
            let views = panels.iter().fold(DockLayout::tabs(), |tabs, p| {
                tabs.panel_view(panel_handle(p.clone()), cx)
            });
            area.set_dock(DockPlacement::Bottom, views.active_index(0), window, cx);
            area.set_dock_size(DockPlacement::Bottom, kept.0, window, cx);
            area.set_dock_size(DockPlacement::Right, kept.1, window, cx);
            area.toggle_dock(DockPlacement::Bottom, window, cx);
            area.toggle_dock(DockPlacement::Right, window, cx);
            // The details close when there is nothing to show, not by a drag of their edge.
            area.set_dock_collapsible(DockPlacement::Right, false, window, cx);
            // A drag of their edge leaves the chat its room too.
            let least = area.center_min_size();
            area.set_center_min_size(gpui::size(px(CHAT_MIN), least.height), cx);
        });
        cx.subscribe_in(&area, window, |this, _, e: &kit::DockEvent, _, cx| {
            if matches!(e, kit::DockEvent::LayoutChanged) {
                this.keep_dock_sizes_later(cx);
            }
        })
        .detach();
        // The dock's own collapse button closes the panel as its keys do.
        cx.subscribe_in(&area, window, |this, _, e: &DockToggleEvent, window, cx| {
            if e.placement() != DockPlacement::Bottom {
                return;
            }
            if e.is_open() {
                let tab = this.dock.read(cx).tab;
                this.dock.update(cx, |d, cx| d.show(tab, cx));
            } else {
                this.dock.update(cx, Dock::hide);
                if window.focused(cx).is_none() {
                    window.focus(&this.focus, cx);
                }
            }
            cx.notify();
        })
        .detach();
        Self {
            area,
            details,
            panels,
            stale: false,
            kept,
            fitted: None,
            keep: None,
        }
    }
}

/// The details' width as the user left it, else 46% of the room beside the sidebar, at least
/// [`DETAILS_DEFAULT_MIN`].
fn details_width(core: &Core, sidebar_width: f32, window: &Window) -> Pixels {
    let body =
        f32::from(window.viewport_size().width) - patchwork_ui::ACTIVITY_BAR_W - sidebar_width;
    px(kept_width(core.state(DETAILS_WIDTH_KEY).as_deref())
        .unwrap_or_else(|| (body * 0.46).max(DETAILS_DEFAULT_MIN)))
}

/// The widest the details are drawn in an area `room` wide: what leaves the chat [`CHAT_MIN`],
/// but never under [`DETAILS_LEAST`].
fn details_most(room: f32) -> f32 {
    (room - CHAT_MIN).max(DETAILS_LEAST)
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
        self.chat_dock.stale = true;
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
        self.chat_dock.stale = true;
        cx.notify();
    }

    pub(crate) fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panel_open(cx) {
            return;
        }
        let had_focus = self.dock.read(cx).contains_focus(window, cx);
        self.dock.update(cx, Dock::hide);
        self.chat_dock.stale = true;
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
        self.chat_dock.stale = true;
        cx.notify();
    }

    /// Opens a new terminal in the folder `cwd` on the project's machine.
    pub fn new_terminal_in(&mut self, cwd: String, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_panel(cx);
        self.dock.update(cx, |p, cx| {
            p.new_terminal_in(cwd, cx);
            p.focus_terminal(window, cx);
        });
        self.chat_dock.stale = true;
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

    /// Has the dock area show the [`Dock`] as it is now: its bottom dock open while the dock is
    /// shown, on the dock's tab.
    pub(super) fn sync_dock_area(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.chat_dock.stale) {
            return;
        }
        let (visible, tab) = {
            let dock = self.dock.read(cx);
            (dock.visible, dock.tab)
        };
        let panel = self
            .chat_dock
            .panels
            .iter()
            .find(|p| p.read(cx).tab() == tab)
            .map(|p| PanelId::from(p.entity_id()));
        self.chat_dock.area.update(cx, |area, cx| {
            if visible && let Some(panel) = panel {
                area.select_panel(panel, window, cx);
            }
            if area.is_dock_open(DockPlacement::Bottom) != visible {
                area.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
    }

    /// Opens or closes the details beside the chat. They may not be dragged shut, so they are
    /// let close only here.
    pub(super) fn show_details_dock(&self, open: bool, window: &mut Window, cx: &mut App) {
        self.chat_dock.area.update(cx, |area, cx| {
            if area.is_dock_open(DockPlacement::Right) == open {
                return;
            }
            area.set_dock_collapsible(DockPlacement::Right, true, window, cx);
            area.toggle_dock(DockPlacement::Right, window, cx);
            area.set_dock_collapsible(DockPlacement::Right, false, window, cx);
        });
    }

    /// Draws the details at their kept width when the chat keeps its room beside them, else as
    /// wide as leaves the chat that room. Run each frame, so a narrower window or a width kept
    /// on a wider screen never covers the chat.
    pub(super) fn fit_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.chat_dock.area.read(cx);
        let room = f32::from(area.bounds().size.width);
        let Some(current) = area.dock_size(DockPlacement::Right) else {
            return;
        };
        if room <= 0. {
            return;
        }
        let wish = self.chat_dock.kept.1;
        let target = wish.min(px(details_most(room)));
        // Shrink what is too wide, and give back what was shrunk once there is room again. A
        // width the user dragged to is theirs and is left alone.
        let shrink = current > target;
        let regrow = self.chat_dock.fitted == Some(current) && current != target;
        if !shrink && !regrow {
            return;
        }
        self.chat_dock.fitted = (target < wish).then_some(target);
        self.chat_dock.area.update(cx, |area, cx| {
            area.set_dock_size(DockPlacement::Right, target, window, cx);
        });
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
        let area = self.chat_dock.area.read(cx);
        let (Some(height), Some(width)) = (
            area.dock_size(DockPlacement::Bottom),
            area.dock_size(DockPlacement::Right),
        ) else {
            return;
        };
        let (kept_height, kept_width) = self.chat_dock.kept;
        if height != kept_height {
            keep_height(&self.core, f32::from(height));
        }
        // A width drawn only to fit the window is not the user's, so it is not kept.
        let width = if self.chat_dock.fitted == Some(width) {
            kept_width
        } else {
            self.chat_dock.fitted = None;
            width
        };
        if width != kept_width {
            let width = f32::from(width).round().to_string();
            if let Err(e) = self.core.set_state(DETAILS_WIDTH_KEY, &width) {
                log::warn!(error:% = e; "could not keep the details' width: {{error}}");
            }
        }
        self.chat_dock.kept = (height, width);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chat_keeps_its_room_beside_the_details() {
        // A width kept on a wide screen gives way in a narrower window.
        assert_eq!(details_most(1303.), 1303. - CHAT_MIN);
        // A window too narrow for both still shows the details at their least.
        assert_eq!(details_most(500.), DETAILS_LEAST);
    }
}
