//! The operations screens call, one file per feature, each an `impl` block on [`Session`].
//!
//! [`Session`]: crate::Session

mod agents;
mod approvals;
mod cache;
mod chats;
mod desktop_update;
mod devices;
mod drafts;
pub(crate) use drafts::{DraftSync, PendingSend};
mod handoffs;
mod messages;
pub use messages::{AttachmentLoadError, INLINE_THUMBNAIL_MAX_DIMENSION, LoadedAttachment};
mod projects;
mod server;
mod turns;
mod usage;
