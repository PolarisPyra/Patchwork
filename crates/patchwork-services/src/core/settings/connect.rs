//! Connecting the agent CLIs the user signed in to, so none is left out of the pickers.

use std::sync::Arc;

use crate::core::Core;
use crate::core::provider::{AgentKind, DISPLAY_ORDER, agent_binary};

impl Core {
    /// Connects, in the background, every agent CLI that is installed and has a saved login and
    /// that the user never switched off.
    ///
    /// Setup connects only the agents signed in while it runs, so this is what connects one the
    /// user signs in to later. It starts no CLI: it looks each up and checks for its login file.
    pub(crate) fn connect_ready_agents(self: &Arc<Self>) {
        let core = Arc::clone(self);
        std::thread::spawn(move || core.connect_ready_now());
    }

    fn connect_ready_now(&self) {
        if self.store.with_settings(|s| !s.onboarded) || !self.store.owns_data() {
            return;
        }
        let ready: Vec<AgentKind> = DISPLAY_ORDER
            .into_iter()
            .filter(|kind| kind.identity().cli.is_some())
            .filter(|kind| agent_binary(*kind).is_ok() && login_saved(*kind))
            .collect();
        if ready.is_empty()
            || !self.store.with_settings(|s| {
                ready
                    .iter()
                    .any(|kind| !s.agents.contains(kind) && !s.disconnected_agents.contains(kind))
            })
        {
            return;
        }
        match self.update_settings(|s| s.connect_ready(&ready)) {
            Ok(true) => {
                let agents = self.store.with_settings(|s| format!("{:?}", s.agents));
                log::info!(agents:% = agents; "connected the signed-in agents: {{agents}}");
                self.reload_window_settings();
            }
            Ok(false) => {}
            Err(e) => log::warn!(error:% = e; "could not connect the signed-in agents: {{error}}"),
        }
    }
}

/// Whether `kind`'s CLI keeps a login on disk. A CLI whose login cannot be read from a file
/// counts as signed in once it is installed.
fn login_saved(kind: AgentKind) -> bool {
    match kind {
        AgentKind::Claude => {
            cfg!(target_os = "macos")
                || std::env::var_os("ANTHROPIC_API_KEY").is_some()
                || crate::providers::claude::home()
                    .is_some_and(|home| home.join(".credentials.json").is_file())
        }
        AgentKind::Codex => {
            crate::providers::codex::home().is_some_and(|home| home.join("auth.json").is_file())
        }
        _ => true,
    }
}
