//! What assistive technology sees of a Loom tree: roles, labels, actions and focus order.

mod focus;
mod semantics;

pub use focus::{FocusRing, focus_order, is_focusable};
pub use semantics::{Action, Role, SemanticNode, semantics};
