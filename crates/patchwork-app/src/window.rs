//! The workspace's state: the open chat, the views around it, and the window's regions.

use patchwork_client::GitModel;
use patchwork_client::AppState;

use std::sync::Arc;
use std::time::Duration;
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{Task, AnyElement, Entity, Focusable, Subscription, WeakEntity, Window, div, prelude::*};
use quilt::split::ResizableState;
use patchwork_services::core::Core;
use patchwork_services::core::chats::Chat;
use patchwork_services::core::vault::{Method, Status};
use patchwork_services::core::projects::ProjectChanged;
use crate::canvas::Canvas;
use crate::chat::{ChatUi, ChatView};
use crate::taskboard::{Orchestrator, OrchestratorBackdrop};
use crate::source_control::ChangesView;
use crate::row_menu::OpenMenu;
use crate::nav::{Page, Place, View};
use crate::panels::dock as place;

pub use crate::sidebar::SIDEBAR_WIDTH;

#[derive(Debug, Clone, Copy)]
pub(crate) struct FocusRestore {
    pub(crate) view: Option<View>,
    pub(crate) dock_tab: Option<crate::dock::DockTab>,
}

/// How long UI `app_state` writes wait to coalesce adjacent navigation and layout updates into a
/// single SQLite transaction.
const STATE_WRITE_COALESCE: Duration = Duration::from_millis(100);

/// Single-flight queue for persisting `active_project_id` off the UI thread.
#[derive(Default)]
pub(crate) struct ActiveProjectSave {
    pub(crate) seq: u64,
    pub(crate) saving: bool,
    pub(crate) queued: Option<(u64, Option<String>)>,
}

/// Coalescing, single-flight queue for persisting UI navigation and layout keys in `app_state`
/// off the UI thread.
pub(crate) struct StateWriteQueue {
    pending: std::collections::HashMap<&'static str, String>,
    coalesce: Option<Task<()>>,
    writing: bool,
    write_lock: Arc<std::sync::Mutex<()>>,
}

impl Default for StateWriteQueue {
    fn default() -> Self {
        Self {
            pending: std::collections::HashMap::new(),
            coalesce: None,
            writing: false,
            write_lock: Arc::new(std::sync::Mutex::new(())),
        }
    }
}

/// Pending UI `app_state` writes captured during app shutdown for a synchronous final flush.
pub(crate) struct StateFlush {
    core: Arc<Core>,
    write_lock: Arc<std::sync::Mutex<()>>,
    entries: Vec<(&'static str, String)>,
    wait_inflight: bool,
}

impl StateFlush {
    pub(crate) fn is_empty(&self) -> bool {
        !self.wait_inflight && self.entries.is_empty()
    }

    pub(crate) fn run(self) {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.entries.is_empty() {
            return;
        }
        let pairs: Vec<(&str, &str)> = self
            .entries
            .iter()
            .map(|(key, value)| (*key, value.as_str()))
            .collect();
        if let Err(e) = self.core.set_states(&pairs) {
            log::warn!(error:% = e; "could not save app state on quit: {{error}}");
        }
    }
}

pub struct Workspace {
    /// The open chat and the chat's view state; the workspace derefs to it.
    pub ui: ChatUi,
    pub view: Option<View>,
    pub page: Page,
    /// The activity bar icon playing its motion, drawn as a view of its own.
    pub(crate) bar_motion: Entity<crate::bars::BarMotion>,
    pub(crate) orchestrator: Entity<Orchestrator>,
    /// The orchestrator page's backdrop, drawn under it as a view of its own.
    pub(crate) orchestrator_backdrop: Entity<OrchestratorBackdrop>,
    /// What filling the window was last saved as, to open again at the next launch.
    pub(crate) saved_place: Option<patchwork_services::core::chats::LastPlace>,
    /// What was shown before and after what is shown now, newest last, for going back and
    /// forward.
    pub(crate) history_back: Vec<Place>,
    pub(crate) history_forward: Vec<Place>,
    pub(crate) _prompt_keys: gpui::Subscription,
    pub changes_view: Entity<ChangesView>,
    /// The Devices view, made the first time it is shown.
    pub devices_view: Option<Entity<crate::machines::DevicesView>>,
    /// Where git's state arrives from the project watcher's chat.
    pub(crate) project_events: mpsc::UnboundedSender<ProjectChanged>,
    /// A read of git asked for while handling the current event. Reads asked for together
    /// (opening a chat, restoring the place, showing the window) coalesce and run once at the end.
    pub(crate) git_read_queued: Option<crate::screens::projects::GitReadRequest>,
    /// Where changes to files outside the project arrive from their watcher.
    pub(crate) outside_events: mpsc::UnboundedSender<Vec<String>>,
    pub(crate) outside_watch: crate::screens::outside::OutsideWatch,
    /// The file panel right of the chat.
    pub canvas: Option<Entity<Canvas>>,
    /// The split the chat is drawn in, with the details beside it and the dock under it.
    pub(crate) chat_dock: crate::panels::ChatDock,
    /// The terminal and Output panel under the chat, which keeps whether it shows and its height.
    pub(crate) dock: Entity<crate::dock::Dock>,
    /// The sidebar and the chat, each drawn as its own view so a scroll in one leaves the other's frame.
    pub(crate) sidebar: Entity<crate::sidebar::Sidebar>,
    pub(crate) chat_view: Entity<ChatView>,
    /// The highlights over working labels, so a sweep redraws neither the sidebar nor the chat.
    pub(crate) shimmers: Entity<quilt::ShimmerOverlay>,
    /// The status bar, so its spinner redraws only the bar as it turns, not the whole workspace.
    pub(crate) status_region: Entity<Region>,
    /// The toolbar and the activity bar, so a frame of the page beside them reuses both.
    pub(crate) toolbar_region: Entity<Region>,
    pub(crate) activity_region: Entity<Region>,
    /// The sidebar's width beside the page, which the edge between them drags.
    pub(crate) sidebar_split: Entity<ResizableState>,
    /// The wait for the clock or the sun to change the theme.
    pub(crate) theme_switch: Option<Task<()>>,
    /// The project whose look the app is drawn in.
    pub(crate) themed_project: Option<String>,
    /// Single-flight queue for persisting `active_project_id` off the UI thread.
    pub(crate) active_project_save: ActiveProjectSave,
    /// Coalescing queue for persisting UI navigation and layout keys in `app_state` off the UI
    /// thread.
    pub(crate) state_writes: StateWriteQueue,
    pub usage: Option<Entity<crate::usage::Usage>>,
    pub account_switcher: Option<Entity<crate::sidebar::AccountSwitcher>>,
    /// The dialogs and menus over the window, while open.
    pub(crate) dialogs: Entity<crate::dialogs::Dialogs>,
    /// First-run setup, shown instead of everything else until the settings say it is done.
    pub(crate) onboarding: Option<Entity<crate::onboarding::Onboarding>>,
    /// The open right-click menu of a row, a tab or a pane, while the kit shows it.
    pub context_menu: Option<OpenMenu>,
    /// The window's title as last set: the app's name, then the open chat's title after a dash.
    pub(crate) title: String,
    /// The error the error notification shows, so it is pushed once and taken down when cleared.
    pub(crate) shown_error: Option<String>,
    pub(crate) fork_lineage_chat: Option<String>,
    pub(crate) fork_lineage: patchwork_services::core::chats::ForkLineage,
    pub(crate) focus_restore: Option<FocusRestore>,
}

impl Workspace {
    pub fn new(core: Arc<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = AppState::get(cx).settings.shared();
        let workspace = cx.entity().downgrade();
        let composer = Self::new_composer(workspace.clone(), window, cx);
        let changes_view = Self::new_changes_view(window, cx);
        // The panel above the composer answers its keys before the composer's bindings do.
        let weak = cx.entity().downgrade();
        let prompt_keys = cx.intercept_keystrokes(move |ev, window, cx| {
            let _ = weak.update(cx, |w, cx| w.on_prompt_key(&ev.keystroke, window, cx));
        });
        let project_events = Self::listen_for_project_changes(cx);
        let outside_events = Self::listen_for_outside_changes(cx);
        let entity = cx.entity();
        let sidebar = Self::new_sidebar(&composer, window, cx);
        let home_focus = cx.focus_handle();
        let chat_view = cx.new(|cx| ChatView::new(&entity, home_focus.clone(), cx));
        let backdrop_region = cx.new(|cx| {
            Region::new(
                &entity,
                |w, _, cx| crate::chat::backdrop::backdrop_layer(w, cx),
                cx,
            )
        });
        let orchestrator = Self::new_orchestrator(window, cx);
        let orchestrator_backdrop = cx.new(|cx| OrchestratorBackdrop::new(&orchestrator, cx));
        // The views drawn over the workspace observe it, so they draw again with it.
        AppState::observe(cx, |_, cx| cx.notify()).detach();
        cx.observe_global_in::<AppState>(window, Self::sync_error)
            .detach();
        cx.observe(&GitModel::entity(cx), |_, _, cx| cx.notify())
            .detach();
        let dock = place::new_panel(Arc::clone(&core), &settings, window, cx);
        let status_region = cx.new(|cx| {
            Region::new(
                &entity,
                |w, window, cx| w.status_bar(window, cx).into_any_element(),
                cx,
            )
        });
        let themed_project = settings.window.active_project_id.clone();
        let credentials = cx.new(|_| crate::dialogs::credential::CredentialDialog::default());
        cx.subscribe_in(
            &credentials,
            window,
            |this, _, _: &crate::dialogs::credential::Answered, window, cx| {
                window.focus(&this.focus, cx);
            },
        )
        .detach();
        cx.observe(&credentials, |_, _, cx| cx.notify()).detach();
        let dialogs = cx.new(|_| crate::dialogs::Dialogs::new(credentials));
        let bar_motion = cx.new(|_| crate::bars::BarMotion::default());
        // Both bars light the button of an open dialog or menu, which the workspace doesn't follow.
        let toolbar_region = cx.new(|cx| {
            Region::new(
                &entity,
                |w, window, cx| w.toolbar(window, cx).into_any_element(),
                cx,
            )
            .watching(&dialogs, cx)
        });
        let activity_region = cx.new(|cx| {
            Region::new(
                &entity,
                |w, _, cx| w.activity_bar(cx).into_any_element(),
                cx,
            )
            .watching(&dialogs, cx)
            .watching(&bar_motion, cx)
        });
        let strip = cx.new(|cx| Region::new(&entity, crate::chat::tabs::panel_strip, cx));
        let composer_layer =
            cx.new(|cx| crate::panels::ComposerLayer::new(&entity, chat_view.entity_id(), cx));
        let chat_panel = crate::panels::ChatPanel::new(
            entity.downgrade(),
            crate::panels::ChatLayers {
                backdrop: backdrop_region.into(),
                strip: strip.into(),
                chat: chat_view.clone().into(),
                composer: composer_layer,
            },
            home_focus.clone(),
            cx,
        );
        let chat_dock =
            crate::panels::ChatDock::new(&core, &dock, chat_panel, SIDEBAR_WIDTH, window, cx);
        let ui = ChatUi::new(core, composer, home_focus, cx);
        let mut this = Self {
            ui,
            view: Some(View::Tasks),
            page: Page::Orchestrator,
            bar_motion,
            orchestrator,
            orchestrator_backdrop,
            saved_place: None,
            history_back: Vec::new(),
            history_forward: Vec::new(),
            _prompt_keys: prompt_keys,
            changes_view,
            devices_view: None,
            project_events,
            git_read_queued: None,
            outside_events,
            outside_watch: crate::screens::outside::OutsideWatch::default(),
            canvas: None,
            chat_dock,
            dock,
            sidebar,
            chat_view,
            shimmers: cx.new(|cx| quilt::ShimmerOverlay::new(window, cx)),
            status_region,
            toolbar_region,
            activity_region,
            sidebar_split: cx.new(|_| ResizableState::default()),
            theme_switch: None,
            themed_project,
            active_project_save: ActiveProjectSave::default(),
            state_writes: StateWriteQueue::default(),
            usage: None,
            account_switcher: None,
            dialogs,
            onboarding: None,
            title: patchwork_ui::actions::app_title().into(),
            context_menu: None,
            shown_error: None,
            fork_lineage_chat: None,
            fork_lineage: patchwork_services::core::chats::ForkLineage::default(),
            focus_restore: None,
        };
        this.restore_layouts();
        this.restore_chat_drafts();
        let last = this
            .core
            .last_chat_id()
            .filter(|id| AppState::get(cx).chats.iter().any(|t| &t.id == id));
        if let Some(id) = last {
            this.open_chat(&id, cx);
        }
        this.restore_place(cx);
        // Getting the window ready is not a step to go back from.
        this.history_back.clear();
        this.watch_rail_focus(window, cx);
        this.watch_themes(window, cx);
        this.await_theme_switch(window, cx);
        this.watch_window(window, cx);
        this.load_git(cx);
        this.watch_cli_updates(cx);
        // The composer starts focused, so typing and the app's keys work before any click.
        let composer = this.composer.read(cx).editor.focus_handle(cx);
        window.focus(&composer, cx);
        // A vault with a password opens nothing saved until it is entered, and one without a
        // keychain to keep its key needs a password set.
        if AppState::get(cx).settings.onboarded
            && matches!(
                patchwork_services::core::vault::status(),
                Status::Waiting | Status::Unset | Status::Open(Method::File)
            )
        {
            this.open_settings(Some("security"), window, cx);
        }
        this
    }

    /// The sender of the core's project changes, which this view applies as they arrive.
    fn listen_for_project_changes(cx: &mut Context<Self>) -> mpsc::UnboundedSender<ProjectChanged> {
        let (sender, mut received) = mpsc::unbounded::<ProjectChanged>();
        cx.spawn(async move |this, cx| {
            while let Some(changed) = received.next().await {
                let applied = this.update(cx, |this, cx| this.on_project_changed(changed, cx));
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
        sender
    }

    /// Starts what applies changes to files outside the project, and returns where to send them.
    fn listen_for_outside_changes(cx: &mut Context<Self>) -> mpsc::UnboundedSender<Vec<String>> {
        let (sender, mut received) = mpsc::unbounded::<Vec<String>>();
        cx.spawn(async move |this, cx| {
            while let Some(paths) = received.next().await {
                if this
                    .update(cx, |this, cx| this.on_outside_changed(&paths, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        sender
    }

    /// Follows the window: its focus, its appearance, and its coming back to the front.
    fn watch_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_bounds(window, |this, _, cx| {
            this.core.put_window_first();
            this.toolbar_region.update(cx, |_, cx| cx.notify());
        })
        .detach();
        // A branch merged or a worktree changed outside the app shows once the window is back,
        // and within a minute while it waits. Source Control reads git again too, for changes
        // the file watcher missed, such as on a network drive or past the system's watch limit.
        cx.observe_window_activation(window, |this, window, cx| {
            this.toolbar_region.update(cx, |_, cx| cx.notify());
            if window.is_window_active() {
                this.reload_worktree_marks(cx);
                this.read_git_on_focus(cx);
                if this.page == Page::Orchestrator {
                    this.orchestrator.update(cx, Orchestrator::refresh_board);
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let ok = this.update_in(cx, |this, window, cx| {
                    if window.is_window_active() {
                        this.reload_worktree_marks(cx);
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
        // A focused control that goes away, such as a shell's kill button, hands focus to the
        // nearest place around it still shown, so the app's keys keep working.
        cx.on_focus_lost(window, |this, window, cx| {
            let target = window
                .focus_lost_restore_target(cx)
                .unwrap_or_else(|| this.focus.clone());
            window.focus(&target, cx);
        })
        .detach();
        // A key hides the mouse pointer only while something has the focus to type in. With
        // nothing focused, Space opens and closes the sidebar and the pointer stays.
        let focus = self.focus.clone();
        // Following the system, the app changes palette when the system does.
        cx.observe_window_appearance(window, |_, window, cx| {
            patchwork_ui::follow(window.appearance(), cx);
        })
        .detach();
        cx.on_focus(&focus, window, |_, _, cx| {
            cx.set_cursor_hide_mode(gpui::CursorHideMode::Never);
        })
        .detach();
        cx.on_blur(&focus, window, |_, _, cx| {
            cx.set_cursor_hide_mode(gpui::CursorHideMode::default());
        })
        .detach();
    }

    /// What the sidebar shows, if it is open: the chats' view. The orchestrator page never has
    /// one.
    pub(crate) fn sidebar_view(&self) -> Option<View> {
        match self.page {
            Page::Chats => self.view.filter(|_| !self.peeking),
            Page::Orchestrator => None,
        }
    }
}

type Draw = fn(&mut Workspace, &mut Window, &mut Context<Workspace>) -> AnyElement;

/// One part of the workspace drawn as its own view: the chat's backdrop, the bars.
///
/// GPUI redraws a view that is notified and reuses the last frame of every other cached one.
/// A scroll notifies the view it happens in, so with the chat in its own region a scroll of the
/// transcript redraws the chat alone, and the sidebar keeps its frame. Every change to the
/// workspace notifies each region, since each draws from the workspace's state.
pub struct Region {
    workspace: WeakEntity<Workspace>,
    draw: Draw,
    changes: Vec<Subscription>,
}

impl Region {
    pub fn new(workspace: &Entity<Workspace>, draw: Draw, cx: &mut Context<Self>) -> Self {
        Self {
            workspace: workspace.downgrade(),
            draw,
            changes: vec![cx.observe(workspace, |_, _, cx| cx.notify())],
        }
    }

    /// Draws the region again with `entity` too, for state it reads outside the workspace.
    fn watching<T: 'static>(mut self, entity: &Entity<T>, cx: &mut Context<Self>) -> Self {
        self.changes
            .push(cx.observe(entity, |_, _, cx| cx.notify()));
        self
    }
}

impl Render for Region {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        let body = self.workspace.update(cx, |w, cx| draw(w, window, cx)).ok();
        div().size_full().flex().children(body)
    }
}

impl std::ops::Deref for Workspace {
    type Target = ChatUi;

    fn deref(&self) -> &ChatUi {
        &self.ui
    }
}

impl std::ops::DerefMut for Workspace {
    fn deref_mut(&mut self) -> &mut ChatUi {
        &mut self.ui
    }
}

impl Workspace {
    /// Queues an `app_state` write for `key` to be coalesced and committed off the UI thread.
    pub(crate) fn queue_state(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        self.state_writes.pending.insert(key, value);
        if self.state_writes.coalesce.is_none() && !self.state_writes.writing {
            self.state_writes.coalesce = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STATE_WRITE_COALESCE).await;
                let _ = this.update(cx, |this, cx| {
                    this.state_writes.coalesce = None;
                    this.pump_state_writes(cx);
                });
            }));
        }
    }

    /// Commits queued `app_state` entries in a single background SQLite transaction, keeping at
    /// most one batch in flight at a time so rapid updates preserve order.
    fn pump_state_writes(&mut self, cx: &mut Context<Self>) {
        if self.state_writes.writing || self.state_writes.pending.is_empty() {
            return;
        }
        self.state_writes.writing = true;
        let entries: Vec<(&'static str, String)> = self.state_writes.pending.drain().collect();
        let core = Arc::clone(&self.core);
        let write_lock = Arc::clone(&self.state_writes.write_lock);
        let task = cx.background_spawn(async move {
            let _guard = write_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let pairs: Vec<(&str, &str)> = entries
                .iter()
                .map(|(key, value)| (*key, value.as_str()))
                .collect();
            if let Err(e) = core.set_states(&pairs) {
                log::warn!(error:% = e; "could not save app state: {{error}}");
            }
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.state_writes.writing = false;
                if !this.state_writes.pending.is_empty() && this.state_writes.coalesce.is_none() {
                    this.state_writes.coalesce = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(STATE_WRITE_COALESCE).await;
                        let _ = this.update(cx, |this, cx| {
                            this.state_writes.coalesce = None;
                            this.pump_state_writes(cx);
                        });
                    }));
                }
            });
        })
        .detach();
    }

    /// Captures any queued UI `app_state` writes for a synchronous flush during app shutdown.
    pub(crate) fn take_quit_state_flush(&mut self) -> StateFlush {
        self.state_writes.coalesce = None;
        let wait_inflight = self.state_writes.writing;
        let entries = self.state_writes.pending.drain().collect();
        StateFlush {
            core: Arc::clone(&self.core),
            write_lock: Arc::clone(&self.state_writes.write_lock),
            entries,
            wait_inflight,
        }
    }

    pub(crate) fn is_chat_visible(&self, id: &str) -> bool {
        self.page == Page::Chats
            && (self.chat.as_ref().is_some_and(|t| t.id == id) || self.pane_chat(id).is_some())
    }

    pub(crate) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        let visible = page == Page::Orchestrator;
        self.orchestrator
            .update(cx, |page, cx| page.set_visible(visible, cx));
    }

    pub(crate) fn show_chats_page(&mut self, cx: &mut Context<Self>) {
        self.set_page(Page::Chats, cx);
        self.mark_visible_chats_read(cx);
    }

    pub(crate) fn reopen_settings(
        &mut self,
        section: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialogs_mut(cx, |d| d.settings = None);
        self.open_settings(section, window, cx);
    }

    pub(crate) fn ask_credentials(
        &mut self,
        request: patchwork_services::core::source_control::CredentialRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = self.dialogs.read(cx).credentials.clone();
        dialog.update(cx, |d, cx| d.ask(request, window, cx));
    }

    pub(crate) fn refresh_costs(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.settings_dialog(cx) {
            dialog.update(cx, crate::settings::SettingsDialog::refresh_costs);
        }
    }

    /// How the open chat's replies are cut into steps.
    pub(crate) fn step_view(&self, cx: &gpui::App) -> patchwork_ui::chat::turn_contents::StepView {
        let Some(chat) = self.chat.as_ref() else {
            return patchwork_ui::chat::turn_contents::StepView::default();
        };
        step_view_of(chat, cx)
    }

    /// The text of row `i` of chat `id`'s transcript as a selection copies it, wherever the
    /// chat is drawn, or none once it is not.
    pub(crate) fn row_text(&self, id: &str, i: usize, cx: &gpui::App) -> String {
        let open = self
            .chat
            .as_ref()
            .filter(|chat| chat.id == id)
            .map(|chat| (chat, &self.transcript));
        let Some((chat, transcript)) = open.or_else(|| self.pane_chat(id)) else {
            return String::new();
        };
        crate::chat::transcript::row_text::row_text(
            chat,
            transcript,
            step_view_of(chat, cx),
            AppState::get(cx).settings.copy_as_plain_text,
            i,
        )
    }
}

/// How `chat`'s replies are cut into steps.
fn step_view_of(chat: &Chat, cx: &gpui::App) -> patchwork_ui::chat::turn_contents::StepView {
    patchwork_ui::chat::turn_contents::StepView {
        notes: AppState::get(cx).chat_apps.dispatchers.contains(&chat.id),
        thoughts: false,
    }
}
