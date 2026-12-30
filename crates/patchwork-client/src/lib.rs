//! What Patchwork's screens read, and the operations they call to change it.
//!
//! The crate draws nothing. It holds the app's data, kept current from a Patchwork, so the
//! desktop's screens and the phone's read the same thing and draw it in their own way.
//!
//! - [`Session`] is the client store every app has: a [`ConnectionState`], a [`ChatsStore`], a
//!   [`MessagesStore`] and an [`ApprovalsStore`], kept current through a [`RemoteTransport`] in
//!   `patchwork-protocol`'s types. The phone reaches its Patchwork with a [`RemoteTransport`].
//! - With the `local` feature, [`local::AppState`] extends it for the desktop, over a `Core` in
//!   the same process: a `SettingsStore`, a `ProjectsStore`, a
//!   `ChatAppsStore` and a `GitModel`, with [`local::core`] as the screens' only way to the
//!   core.

mod app_update;
mod cache;
mod composer;
mod diagnostics;
mod ops;
mod session;
mod stores;
pub mod transport;

#[cfg(feature = "local")]
pub mod local;

pub use app_update::{AppRelease, ChannelBuild, channel_build, is_newer, verified_release};
pub use cache::{Cache, CacheError, Cached};
pub use composer::SendIntent;
pub use diagnostics::ConnectionLog;
pub use ops::{AttachmentLoadError, INLINE_THUMBNAIL_MAX_DIMENSION, LoadedAttachment};
pub use patchwork_protocol::devices::DeviceAbout;
pub use patchwork_protocol::{Capabilities, CapabilityVersion, Compatibility, Features};
pub use session::Session;
pub use stores::{
    ApprovalsStore, ChatsStore, ConnectionState, DevicesStore, Draft, HandoffState, HandoffsStore,
    MessagesStore, Pairing, PendingApproval, RemoteProjectsStore, UsageStore,
};
pub use transport::{ClientError, RemoteTransport};

#[cfg(feature = "local")]
pub use local::{AppState, ChatAppsStore, GitModel, ProjectsStore, ReplyFiles, SettingsStore};

/// Sets up the desktop's store over `core`; call once at startup, before any window opens.
#[cfg(feature = "local")]
pub fn init_local(core: std::sync::Arc<patchwork_services::core::Core>, cx: &mut gpui::App) {
    local::init(core, cx);
}
