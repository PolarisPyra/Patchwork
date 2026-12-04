//! Loom's browser host. Each render becomes DOM mutation commands, serializable as JSON for a
//! small script on the page to carry out, and services become browser requests.

mod command;
mod dom;
mod host;

pub use command::{
    DomCommand, KIND_ATTRIBUTE, ROOT, attribute_for, commands_to_json, prop_for, tag_for,
};
pub use dom::{Dom, DomNode};
pub use host::{BrowserRequest, WebHost};
