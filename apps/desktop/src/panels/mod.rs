//! The window's frame and the panels in it: the toolbar, the activity bar and the sidebar, then
//! `panels.home` (the orchestrator page) or the Quilts page, or an agent's page, or
//! `panels.chat` with `panels.details` beside the chat and `panels.dock` under it, and the status
//! bar, the error notification and the dialogs over them all.

// Rust guideline compliant 2026-10-09

mod chat;
pub(crate) use chat::ChatPanel;
pub(crate) use dock::ChatDock;
mod details;
pub(crate) mod dock;
mod home;
mod keys;

use gpui::{
    MouseButton, MouseMoveEvent, MouseUpEvent, StyleRefinement, Window, deferred, div, prelude::*,
    px, relative,
};
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::notification::Notification;
use gpui::component::{Sizable as _, WindowExt as _};
use patchwork_client::AppState;
use patchwork_design_text::display_title;
use patchwork_design_theme::{STATUSBAR_H, font_ui, fs_md, theme};

use crate::nav::Page;
use crate::window::{SIDEBAR_MAX, SIDEBAR_MIN, Workspace};

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_workspace(window, cx)
    }
}

impl Workspace {
    fn render_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if !AppState::get(cx).settings.onboarded {
            return self.onboarding_view(window, cx);
        }
        self.follow_project_look(window, cx);
        self.sync_title(window, cx);
        self.queue_update_notice(window, cx);
        self.sync_mobile(cx);
        self.remember_place(cx);
        let t = *theme(cx);
        let orchestrating = self.page == Page::Orchestrator;
        let quilts = self.quilts_shown(window, cx);
        // The panel beside a chat closes with its browser once another chat is open, so a page
        // no one sees is not drawn.
        let chat = self.chat.as_ref().map(|t| &t.id);
        if self
            .quilt_beside
            .as_ref()
            .is_some_and(|(of, _)| Some(of) != chat)
        {
            self.quilt_beside = None;
            self.cool_browser_unless_shown(cx);
        }
        let chats = self.page == Page::Chats;
        let sidebar = self.sidebar_view().map(|_| {
            // A narrow window gives the sidebar at most half the room beside the activity bar,
            // so the chat keeps the rest; the width set by dragging comes back as it widens.
            let room =
                f32::from(window.viewport_size().width) - patchwork_design_theme::ACTIVITY_BAR_W;
            let width = px(self.sidebar_width.min((room / 2.).max(160.)));
            self.sidebar
                .clone()
                .cached(StyleRefinement::default().flex_none().w(width))
        });
        let agent_page = if chats {
            self.agent_page_view(window, cx)
        } else {
            None
        };
        // The chat's dock area, with its details and dock, shows only while no agent's page
        // takes the chat's place.
        let chat_shown = chats && self.agent_shown.is_none() && agent_page.is_none();
        if chat_shown {
            self.sync_details(window, cx);
            self.sync_dock_area(window, cx);
        }
        let quilt_chat = self.quilt_chat_card(&t, cx);
        let root = div()
            .id("workspace")
            .track_focus(&self.focus)
            .key_context("Workspace");
        keys::window_keys(root, cx)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_app)
            .font_family(font_ui())
            .text_size(px(fs_md()))
            .line_height(relative(1.5))
            .text_color(t.text)
            .on_mouse_move(cx.listener(Self::on_resize))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.end_resize(cx)),
            )
            .child(self.toolbar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.activity_bar(cx))
                    .children(sidebar)
                    .children(orchestrating.then(|| self.home_panel(cx)))
                    .children(quilts.map(|page| self.quilts_panel(page, quilt_chat, cx)))
                    .children(agent_page)
                    .children(chat_shown.then(|| self.chat_panel())),
            )
            .children({
                let interrupted = self.dialogs.read(cx).interrupted.clone();
                interrupted
                    .read(cx)
                    .is_open()
                    .then(|| deferred(interrupted).with_priority(1))
            })
            .child(
                self.status_region.clone().cached(
                    StyleRefinement::default()
                        .flex_none()
                        .w_full()
                        .h(px(STATUSBAR_H)),
                ),
            )
            .child(self.dialogs.clone())
            .into_any_element()
    }

    /// Sets the window's title to what fills it. The orchestrator page belongs to no chat, so
    /// the open one stays out of its title, and an agent's page takes the place of the chat, so
    /// its name does too.
    fn sync_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self
            .agent_shown
            .as_ref()
            .and_then(|id| AppState::get(cx).agents.iter().find(|b| &b.id == id));
        let title = match (&self.chat, agent) {
            _ if self.page == Page::Orchestrator => {
                format!("{} - Orchestrator mode", patchwork_views_actions::APP_TITLE)
            }
            _ if self.page == Page::Quilts => {
                format!("{} - Quilts", patchwork_views_actions::APP_TITLE)
            }
            (_, Some(agent)) => format!("{} - {}", patchwork_views_actions::APP_TITLE, agent.name),
            (Some(chat), None) => {
                format!(
                    "{} - {}",
                    patchwork_views_actions::APP_TITLE,
                    display_title(&chat.title)
                )
            }
            (None, None) => patchwork_views_actions::APP_TITLE.into(),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

/// The id the error notification goes by, so a newer error replaces it.
struct ErrorToast;

impl Workspace {
    /// Shows the last error an action hit as a notification until it is dismissed, and takes it
    /// down once the error is cleared. Closing the notification clears the error it showed.
    pub(crate) fn sync_error(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let error = AppState::get(cx).error.clone();
        if error == self.shown_error {
            return;
        }
        self.shown_error.clone_from(&error);
        let Some(error) = error else {
            window.remove_notification::<ErrorToast>(cx);
            return;
        };
        let shown = error.clone();
        let workspace = cx.entity().downgrade();
        let mut note = Notification::error(error.clone())
            .id::<ErrorToast>()
            .autohide(false)
            // A newer error may have replaced this one; closing the old one keeps it.
            .on_close(move |_, cx| {
                if AppState::get(cx).error.as_deref() == Some(shown.as_str()) {
                    AppState::set_error(cx, None);
                }
            });
        // An agent that would not start is worth a bug report, so its logs are a click away;
        // they say how long its command was and what Windows answered.
        if error.starts_with("Failed to start agent") {
            note = note.action(move |_, _, _| {
                let workspace = workspace.clone();
                Button::new("save-logs")
                    .label("Save logs")
                    .small()
                    .ghost()
                    .on_click(move |_, _, cx| {
                        let _ = workspace.update(cx, Workspace::save_logs);
                    })
            });
        }
        window.push_notification(note, cx);
    }

    /// Asks where to save a zip of the logs, as Settings' Export logs does, and writes it there.
    /// The error stays until it is dismissed; a failure to save takes its place.
    fn save_logs(&mut self, cx: &mut Context<Self>) {
        let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S");
        let home = patchwork_platform::files::paths::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&home, Some(&format!("patchwork-logs-{stamp}.zip")));
        let core = std::sync::Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let saved = cx
                .background_spawn(async move { core.export_logs(&path) })
                .await;
            if let Err(e) = saved {
                let _ = this.update(cx, |_, cx| {
                    AppState::set_error(cx, Some(format!("Could not save the logs: {e}")));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Lets go of the sidebar's edge. The dock area drags its own edges.
    fn end_resize(&mut self, cx: &mut Context<Self>) {
        if self.resizing.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn on_resize(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A release the window never heard, as over the title bar or outside the window, still
        // ends the drag: the next move comes without the button held.
        if event.pressed_button != Some(MouseButton::Left) {
            return self.end_resize(cx);
        }
        if let Some((start_x, start_width)) = self.resizing {
            let width = start_width + f32::from(event.position.x) - start_x;
            self.sidebar_width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
            cx.notify();
        }
    }
}
