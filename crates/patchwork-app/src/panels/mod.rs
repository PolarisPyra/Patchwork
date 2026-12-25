//! The window's frame and the panels in it: the toolbar, the activity bar and the sidebar, then
//! `panels.home` (the orchestrator page), or
//! `panels.chat` with `panels.details` beside the chat and `panels.dock` under it, and the status
//! bar, the error notification and the dialogs over them all.

mod chat;
pub(crate) use chat::{ChatLayers, ChatPanel, ComposerLayer};
pub(crate) use dock::ChatDock;
mod details;
pub(crate) mod dock;
mod home;
mod keys;

use std::sync::Arc;
use gpui::{AnyElement, StyleRefinement, Window, div, prelude::*, px, relative};
use quilt::button::ButtonVariants as _;
use quilt::Sizable as _;
use patchwork_client::AppState;
use patchwork_services::core::Core;
use patchwork_ui::text::display_title;
use patchwork_ui::{STATUSBAR_H, Toast, font_ui, fs_md, push_toast, remove_toast, theme};

use crate::nav::Page;
use crate::window::Workspace;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = patchwork_startup::frame_timer();
        patchwork_ui::frame_began(cx);
        let view = self.render_workspace(window, cx);
        if let Some(start) = start {
            patchwork_startup::frame_report(&format!(
                "workspace_render_us={}",
                start.elapsed().as_micros()
            ));
        }
        patchwork_startup::mark(patchwork_startup::Event::WorkspaceRender);
        view
    }
}

impl Workspace {
    fn render_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if !AppState::get(cx).settings.onboarded {
            #[cfg(target_os = "windows")]
            crate::win32_chrome::clear_layout(window);
            return self.onboarding_view(window, cx);
        }
        #[cfg(target_os = "windows")]
        crate::win32_chrome::set_workspace_overlay_active(
            window,
            self.dialogs.read(cx).covered(cx) || self.context_menu.is_some(),
        );
        self.follow_project_look(window, cx);
        self.sync_title(window);
        self.remember_place(cx);
        let t = *theme(cx);
        let radii = quilt::window::window_corner_radii(window);
        let orchestrating = self.page == Page::Orchestrator;
        let chats = self.page == Page::Chats;
        // The sidebar shares the room beside the activity bar with the page. The kit's group
        // keeps its width and draws the edge that drags it; a narrow window gives it at most
        // half the room, and the width set by dragging comes back as the window widens.
        let beside = (f32::from(quilt::window::window_inner_size(window).width)
            - patchwork_ui::ACTIVITY_BAR_W)
            .max(0.);
        let sidebar = self.sidebar_view().map(|_| {
            self.sidebar
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element()
        });
        let chat_shown = chats;
        if chat_shown {
            self.sync_details(cx);
        }
        let main_min = if chat_shown && !self.chat_dock.details.read(cx).is_empty() {
            dock::CHAT_MIN + dock::DETAILS_LEAST + 1.
        } else if chat_shown {
            dock::CHAT_MIN
        } else {
            0.
        };
        let page: Vec<AnyElement> = orchestrating
            .then(|| self.home_panel(cx).into_any_element())
            .into_iter()
            .chain(chat_shown.then(|| self.chat_panel(cx).into_any_element()))
            .collect();
        let root = div()
            .id("workspace")
            .track_focus(&self.focus)
            .key_context("Workspace");
        keys::window_keys(root, cx)
            .relative()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(t.bg_app)
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .font_family(font_ui())
            .text_size(px(fs_md()))
            .line_height(relative(1.5))
            .text_color(t.text)
            // Keep the toolbar uncached: GPUI's cached paint reuse does not replay
            // `window_control_hitboxes`, which wipes title bar hit testing on partial redraws.
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(px(patchwork_ui::TOOLBAR_H))
                    .child(self.toolbar_region.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        self.activity_region.clone().cached(
                            StyleRefinement::default()
                                .flex_none()
                                .w(px(patchwork_ui::ACTIVITY_BAR_W))
                                .h_full(),
                        ),
                    )
                    .child(div().flex_1().min_w_0().min_h_0().overflow_hidden().child(
                        crate::sidebar::sidebar_split(
                            &self.sidebar_split,
                            sidebar,
                            page,
                            beside,
                            main_min,
                            t.accent.opacity(0.4),
                        ),
                    )),
            )
            .child(self.shimmers.clone())
            .child(
                self.status_region.clone().cached(
                    StyleRefinement::default()
                        .flex_none()
                        .w_full()
                        .h(px(STATUSBAR_H)),
                ),
            )
            .child(self.dialogs.clone())
            .child(pointer_use(&self.core))
            .into_any_element()
    }

    /// Sets the window's title to what fills it. The orchestrator page belongs to no chat, so
    /// the open one stays out of its title.
    fn sync_title(&mut self, window: &mut Window) {
        let title = match &self.chat {
            _ if self.page == Page::Orchestrator => {
                format!("{} - Board", patchwork_ui::actions::app_title())
            }
            Some(chat) => {
                format!(
                    "{} - {}",
                    patchwork_ui::actions::app_title(),
                    display_title(&chat.title)
                )
            }
            None => patchwork_ui::actions::app_title().into(),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }
}

/// Tells the core when the window is scrolled or something in it is dragged. It draws nothing, and
/// sees the events before whatever answers them.
fn pointer_use(core: &Arc<Core>) -> impl IntoElement + use<> {
    let core = Arc::clone(core);
    gpui::canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let scrolled = Arc::clone(&core);
            window.on_mouse_event(move |_: &gpui::ScrollEvent, phase, _, _| {
                if phase.capture() {
                    scrolled.put_window_first();
                }
            });
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, _| {
                if phase.capture() && event.pressed_button.is_some() {
                    core.put_window_first();
                }
            });
        },
    )
    .absolute()
    .size_0()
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
            remove_toast::<ErrorToast>(window, cx);
            return;
        };
        let shown = error.clone();
        let workspace = cx.entity().downgrade();
        let mut toast = Toast::error(error.clone())
            .id::<ErrorToast>()
            .on_close(move |_, cx| {
                if AppState::get(cx).error.as_deref() == Some(shown.as_str()) {
                    AppState::set_error(cx, None);
                }
            });
        if error.starts_with("Failed to start agent") {
            let workspace = workspace.clone();
            toast = toast.action_below(move |_, _, _| {
                let workspace = workspace.clone();
                patchwork_ui::button("save-logs")
                    .label("Save logs")
                    .link()
                    .xsmall()
                    .on_click(move |_, _, cx| {
                        let _ = workspace.update(cx, Workspace::save_logs);
                    })
            });
        } else if error.starts_with("Voice mode:") {
            toast = toast.action_below(move |_, _, _| {
                let workspace = workspace.clone();
                patchwork_ui::button("voice-settings")
                    .label("Voice settings")
                    .link()
                    .xsmall()
                    .on_click(move |_, window, cx| {
                        let _ = workspace.update(cx, |w, cx| {
                            w.open_settings(Some("voice"), window, cx);
                        });
                    })
            });
        }
        push_toast(toast, window, cx);
    }

    /// Asks where to save a zip of the logs, as Settings' Export logs does, and writes it there.
    /// The error stays until it is dismissed; a failure to save takes its place.
    fn save_logs(&mut self, cx: &mut Context<Self>) {
        let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S");
        let home = patchwork_services::platform::files::paths::home_dir().unwrap_or_default();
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
                    AppState::set_error(
                        cx,
                        Some(format!("Couldn't save the logs. Try another folder. {e}")),
                    );
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
