//! The projects a Patchwork has, in its sidebar order.

use patchwork_domain::projects::ProjectSort;
use patchwork_protocol::app::ProjectInfo;

/// Every project, in the Patchwork's sidebar order.
#[derive(Debug, Clone, Default)]
pub struct RemoteProjectsStore {
    /// The projects, in sidebar order.
    pub list: Vec<ProjectInfo>,
    /// Whether the list has come from the Patchwork at least once, so an empty one means it has
    /// no projects rather than that they have not arrived yet.
    pub loaded: bool,
    pub sort: ProjectSort,
}

impl RemoteProjectsStore {
    /// Project `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&ProjectInfo> {
        self.list.iter().find(|p| p.id == id)
    }
}
