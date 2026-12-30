//! The app's settings in the desktop store.

use std::ops::Deref;
use std::sync::Arc;

use patchwork_services::core::Core;
use patchwork_services::core::settings::Settings;

use super::AppState;

/// The app's settings, as last saved.
#[derive(Debug, Clone)]
pub struct SettingsStore(Arc<Settings>);

impl SettingsStore {
    pub(super) fn read(core: &Core) -> Self {
        Self(Arc::new(core.settings()))
    }

    /// The settings, shared.
    #[must_use]
    pub fn shared(&self) -> Arc<Settings> {
        Arc::clone(&self.0)
    }

    /// The settings, to change in place before they are saved.
    pub fn make_mut(&mut self) -> &mut Settings {
        Arc::make_mut(&mut self.0)
    }
}

impl Deref for SettingsStore {
    type Target = Settings;

    fn deref(&self) -> &Settings {
        &self.0
    }
}

impl AppState {
    /// Reads the settings again, after a change to them.
    pub fn reload_settings(&mut self) {
        self.settings = SettingsStore::read(&self.core);
        if let Some((_, ref pending)) = self.pending_active_project {
            self.settings
                .make_mut()
                .window
                .active_project_id
                .clone_from(pending);
        }
    }

    /// Applies `id` optimistically while a background save with sequence `seq` is in flight.
    pub fn set_pending_active_project(&mut self, seq: u64, id: Option<String>) {
        self.pending_active_project = Some((seq, id.clone()));
        self.settings.make_mut().window.active_project_id = id;
    }

    /// Clears the pending active project if `seq` is still the latest save and reloads from core.
    pub fn finish_pending_active_project(&mut self, seq: u64) {
        if self
            .pending_active_project
            .as_ref()
            .is_some_and(|(s, _)| *s == seq)
        {
            self.pending_active_project = None;
        }
        self.reload_settings();
    }
}
