//! The Patchwork's version and platform.

// Rust guideline compliant 2026-10-09

use gpui::App;
use patchwork_protocol::NoParams;
use patchwork_protocol::methods::GetServerInfo;

use crate::session::Session;

impl Session {
    /// Loads the Patchwork's version and platform.
    pub fn load_server_info(cx: &mut App) {
        Self::call::<GetServerInfo>(NoParams {}, cx, |session, info| session.server = Some(info));
    }
}
