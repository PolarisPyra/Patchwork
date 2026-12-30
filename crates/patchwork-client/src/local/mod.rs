//! The desktop's extension of the client store, over a `Core` in the same process.
//!
//! It holds the settings, the chats as the task list reads them, the projects, the
//! chat apps and the open project's git. Built only with the `local` feature, so the
//! phone never links the core.
//!
//! [`core`] is the one way the desktop's screens reach the core's operations and types; no
//! screen crate depends on the core itself.

mod chat_apps;
mod chats;
mod errors;
mod git;
mod projects;
mod settings;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use patchwork_domain::provider::{AgentKind, ModelOption};

use gpui::{App, AppContext as _, BorrowAppContext as _, Context, Global, Subscription};
use patchwork_services::core::Core;
use patchwork_domain::chats::Chat;

pub use chat_apps::ChatAppsStore;
pub use git::{GitModel, ReplyFiles};
pub use projects::ProjectsStore;
pub use settings::SettingsStore;

/// The core's operations and types, as the desktop's screens call them.
pub mod core {
    pub use patchwork_services::core::*;
}

pub mod server {
    pub use patchwork_services::server::*;
}

/// The state every desktop screen reads, kept as a GPUI global.
///
/// The screens draw from this and never keep their own copies. Each store is read again from the
/// core when it changes, and the screens that observe [`AppState`] draw again. Read it with
/// [`AppState::get`], and change it with [`AppState::update`].
#[derive(Clone)]
pub struct AppState {
    pub(crate) core: Arc<Core>,
    /// The app's settings, as last saved.
    pub settings: SettingsStore,
    /// Every chat, each with only the messages the task list reads.
    pub chats: Arc<Vec<Arc<Chat>>>,
    /// The projects' folders.
    pub projects: ProjectsStore,
    /// The chat apps on each chat, and where each connection stands.
    pub chat_apps: ChatAppsStore,
    /// The last error an action hit, shown above the status bar until dismissed.
    pub error: Option<String>,
    /// Counts the agent CLIs installed or updated since launch, so views reading a CLI read it again.
    pub clis: u64,
    /// Counts the API provider saves and removals since launch, so model pickers list them again.
    pub api_providers: u64,
    /// Counts the changes that a view could show, which is what [`AppState::observe`] follows.
    pub(crate) revision: u64,
    /// Last observed `core.folders_version()`, so streaming reloads skip unchanged folder reads.
    pub(crate) folders_version: u64,
    /// Last observed `core.chat_apps_version()`, so streaming reloads skip unchanged gateway reads.
    pub(crate) chat_apps_version: (u64, u64),
    /// Optimistic `active_project_id` while a background settings write is in flight, so
    /// intervening `reload_settings` calls do not revert it to the stale persisted value.
    pub(crate) pending_active_project: Option<(u64, Option<String>)>,
}

impl Global for AppState {}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("chats", &self.chats.len())
            .field("folders", &self.projects.len())
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// Reads everything from `core`.
    #[must_use]
    pub fn new(core: Arc<Core>) -> Self {
        let folders_version = core.folders_version();
        let chat_apps_version = core.chat_apps_version();
        Self {
            settings: SettingsStore::read(&core),
            chats: Arc::new(core.list_chats()),
            projects: ProjectsStore::read(&core),
            chat_apps: ChatAppsStore::read(&core),
            error: None,
            clis: 0,
            api_providers: 0,
            revision: 0,
            folders_version,
            chat_apps_version,
            pending_active_project: None,
            core,
        }
    }

    /// The app's state.
    ///
    /// # Panics
    ///
    /// When the app has not set it yet, which it does before it opens a window.
    #[must_use]
    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Changes the state with `change`, then draws again every view that observes it.
    pub fn update(cx: &mut App, change: impl FnOnce(&mut Self)) {
        cx.update_global::<Self, _>(|state, _| {
            change(state);
            state.revision += 1;
        });
    }

    /// Runs `changed` on the view each time the state changes in a way a view could show.
    ///
    /// `cx.observe_global` also runs for each step of an agent's work in any chat (see
    /// [`AppState::reload_chats`]), so a view that only draws the state follows this instead.
    pub fn observe<V: 'static>(
        cx: &mut Context<V>,
        mut changed: impl FnMut(&mut V, &mut Context<V>) + 'static,
    ) -> Subscription {
        let mut seen = Self::get(cx).revision;
        cx.observe_global::<Self>(move |view, cx| {
            let now = Self::get(cx).revision;
            if std::mem::replace(&mut seen, now) != now {
                changed(view, cx);
            }
        })
    }

    /// The core the state is read from.
    #[must_use]
    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// Monotonic counter incremented whenever visible state changes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

#[derive(Debug, Default)]
pub struct ModelRefresh(pub Vec<(AgentKind, Vec<ModelOption>)>);

impl Global for ModelRefresh {}

/// How often connected CLI agents refresh their model lists while Patchwork is in use.
const MODEL_REFRESH_EVERY: Duration = Duration::from_secs(60 * 60);
/// How long without window input before periodic model refreshes pause even while focused.
const MODEL_REFRESH_IDLE_MS: u64 = MODEL_REFRESH_EVERY.as_secs() * 1000;
/// How often a due model refresh re-checks whether the user has returned from being away or idle.
const MODEL_REFRESH_IDLE_POLL: Duration = Duration::from_secs(60);

/// Sets up the desktop's store over `core`; call once at startup, before any window opens.
pub fn init(core: Arc<Core>, cx: &mut App) {
    let refresh_core = Arc::clone(&core);
    cx.set_global(AppState::new(core));
    GitModel::init(cx);
    cx.set_global(ModelRefresh::default());
    cx.spawn(async move |cx| {
        let mut startup = true;
        let mut last_models = HashMap::new();
        loop {
            if !startup {
                cx.background_executor().timer(MODEL_REFRESH_EVERY).await;
                while refresh_core.away() || refresh_core.idle_ms() >= MODEL_REFRESH_IDLE_MS {
                    cx.background_executor()
                        .timer(MODEL_REFRESH_IDLE_POLL)
                        .await;
                }
            }
            let agents = cx.update(|cx| AppState::get(cx).settings.agents.clone());
            let probes = agents
                .into_iter()
                .filter(|kind| {
                    kind.identity().cli.is_some() && (!startup || *kind == AgentKind::Claude)
                })
                .map(|kind| {
                    cx.background_spawn(async move {
                        if kind == AgentKind::Claude {
                            core::provider::claude::cli::refresh_catalog();
                        }
                        (kind, core::provider::refresh_models(kind))
                    })
                })
                .collect::<Vec<_>>();
            let mut changed = Vec::new();
            for probe in probes {
                let (kind, models) = probe.await;
                if models.len() > 1 && last_models.get(&kind) != Some(&models) {
                    last_models.insert(kind, models.clone());
                    changed.push((kind, models));
                }
            }
            if !changed.is_empty() {
                cx.update(|cx| cx.update_global::<ModelRefresh, _>(|batch, _| batch.0 = changed));
            }
            startup = false;
        }
    })
    .detach();
}
