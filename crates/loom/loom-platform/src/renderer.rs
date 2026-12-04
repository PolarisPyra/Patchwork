use loom_core::{Context, Dispatch, Element, ElementId, Event, Tree};

use crate::host::{Host, HostError};

/// Drives a host: renders the app's root element into the tree, sends the host the operations,
/// and routes events to handlers.
#[derive(Debug, Default)]
pub struct Renderer {
    tree: Tree,
    cx: Context,
}

impl Renderer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    #[must_use]
    pub fn context(&self) -> &Context {
        &self.cx
    }

    pub fn context_mut(&mut self) -> &mut Context {
        &mut self.cx
    }

    /// Builds the root with `build`, reconciles it and has `host` apply the changes. Returns how
    /// many operations the host applied.
    ///
    /// # Errors
    ///
    /// Whatever [`Host::apply`] fails with.
    pub fn render<H: Host + ?Sized>(
        &mut self,
        host: &mut H,
        build: impl FnOnce(&mut Context) -> Element,
    ) -> Result<usize, HostError> {
        let root = build(&mut self.cx);
        let commit = self.tree.render(&root);
        let tree = &self.tree;
        self.cx.prune(|id| tree.contains(id));
        self.cx.take_dirty();
        host.apply(&commit.ops)?;
        Ok(commit.ops.len())
    }

    /// Sends `event` to `target` and returns how it travelled.
    pub fn dispatch(&mut self, target: ElementId, event: &Event) -> Dispatch {
        self.tree.dispatch(target, event, &mut self.cx)
    }

    /// Renders again when a handler changed state since the last render, returning whether it did.
    ///
    /// # Errors
    ///
    /// Whatever [`Host::apply`] fails with.
    pub fn render_if_dirty<H: Host + ?Sized>(
        &mut self,
        host: &mut H,
        build: impl FnOnce(&mut Context) -> Element,
    ) -> Result<bool, HostError> {
        if !self.cx.is_dirty() {
            return Ok(false);
        }
        self.render(host, build)?;
        Ok(true)
    }
}
