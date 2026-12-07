//! What an agent reports: reading its output, the events streamed to the UI and saved on the
//! chat, and the tokens it used.

pub(in crate::core::orchestration) mod ingest;
pub(in crate::core::orchestration) mod log;
pub(in crate::core::orchestration) mod stream;
pub(in crate::core::orchestration) mod usage;
