mod commands;
mod control;
mod discord;
mod files;
mod handoff;
mod hub;
mod inbound;
mod matrix;
mod mattermost;
mod net;
mod notify;
mod outbound;
mod platform;
mod qq;
mod signal;
mod slack;
mod telegram;
mod types;
mod watch;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::core::Core;
use crate::core::chats::Message;
use crate::core::events::ChatEventEnvelope;
use crate::core::gateway::{Platform, Status};

pub use types::{Button, Incoming};

impl Core {
    pub(crate) fn has_gateway(&self) -> bool {
        self.gateway_installed.load(Ordering::Relaxed)
    }

    pub(crate) fn chat_apps_observe(&self, event: &ChatEventEnvelope) {
        if self.has_gateway() {
            hub::HUB.observe(event);
        }
    }

    pub(crate) fn mirror_to_chat_apps(
        &self,
        chat_id: String,
        message: &Message,
        from: Option<(Platform, &str)>,
    ) {
        if self.has_gateway() {
            hub::HUB.mirror(chat_id, message, from);
        }
    }

    pub fn restart_gateway(self: &Arc<Self>) {
        if self.has_gateway() {
            self.restart_connections();
        }
    }

    #[must_use]
    pub fn gateway_status(&self) -> Vec<(Platform, Status)> {
        if self.has_gateway() {
            control::status()
        } else {
            Vec::new()
        }
    }

    /// Monotonic version pair covering persisted gateway bindings/dispatchers and live hub
    /// connection, visiting, and usage state.
    #[must_use]
    pub fn chat_apps_version(&self) -> (u64, u64) {
        (self.store().chat_apps_state_version(), hub::HUB.version())
    }

    #[must_use]
    pub fn new_pairing_code(&self) -> (String, u64) {
        if self.has_gateway() {
            control::make_pairing_code()
        } else {
            (String::new(), 0)
        }
    }
}

pub fn install(core: &Arc<Core>) {
    core.gateway_installed.store(true, Ordering::Relaxed);
    hub::HUB.bump_version();
    if core.store().owns_data() {
        let starting = Arc::clone(core);
        std::thread::spawn(move || starting.restart_gateway());
    }
}
