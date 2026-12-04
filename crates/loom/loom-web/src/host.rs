use std::collections::VecDeque;

use loom_core::{ElementId, ElementKind, Op, PropValue};
use loom_platform::{
    Capabilities, Capability, Haptic, Host, HostError, Insets, Platform, Scene, TextSize,
    check_url, estimate_text,
};

use crate::command::{DomCommand, KIND_ATTRIBUTE, ROOT, attribute_for, tag_for};

/// Something the app asks the browser to do outside the DOM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserRequest {
    OpenUrl(String),
    WriteClipboard(String),
}

/// The browser host: turns operations into DOM commands queued for the page.
#[derive(Debug, Clone)]
pub struct WebHost {
    scene: Scene,
    commands: Vec<DomCommand>,
    requests: VecDeque<BrowserRequest>,
    clipboard: Option<String>,
    insets: Insets,
}

impl Default for WebHost {
    fn default() -> Self {
        Self::new()
    }
}

fn prop_command(node: u64, kind: ElementKind, name: &str, value: Option<&PropValue>) -> DomCommand {
    match (kind, name, value) {
        (ElementKind::Text, "text", Some(value)) => DomCommand::SetText {
            node,
            text: value.to_string(),
        },
        (ElementKind::Text, "text", None) => DomCommand::ClearText { node },
        (_, _, Some(value)) => DomCommand::SetAttribute {
            node,
            name: attribute_for(name),
            value: value.to_string(),
        },
        (_, _, None) => DomCommand::RemoveAttribute {
            node,
            name: attribute_for(name),
        },
    }
}

impl WebHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            scene: Scene::new(),
            commands: Vec::new(),
            requests: VecDeque::new(),
            clipboard: None,
            insets: Insets::default(),
        }
    }

    #[must_use]
    pub fn pending_commands(&self) -> &[DomCommand] {
        &self.commands
    }

    pub fn take_commands(&mut self) -> Vec<DomCommand> {
        std::mem::take(&mut self.commands)
    }

    pub fn take_requests(&mut self) -> Vec<BrowserRequest> {
        self.requests.drain(..).collect()
    }

    /// Called with the page's `env(safe-area-inset-*)` values.
    pub fn set_safe_area(&mut self, insets: Insets) {
        self.insets = insets;
    }

    /// Called with the text of a paste event, the only clipboard read a page gets unprompted.
    pub fn pasted(&mut self, text: String) {
        self.clipboard = Some(text);
    }

    fn translate(scene: &Scene, op: &Op, out: &mut Vec<DomCommand>) -> Result<(), HostError> {
        let child_before = |parent: ElementId, index: usize, without: Option<ElementId>| {
            scene.node(parent).map(|node| {
                node.children
                    .iter()
                    .filter(|child| Some(**child) != without)
                    .nth(index)
                    .map(|child| child.get())
            })
        };
        match op {
            Op::Insert {
                parent,
                index,
                id,
                kind,
                props,
            } => {
                let node = id.get();
                out.push(DomCommand::Create {
                    node,
                    tag: tag_for(*kind),
                });
                out.push(DomCommand::SetAttribute {
                    node,
                    name: KIND_ATTRIBUTE.to_owned(),
                    value: kind.name().to_owned(),
                });
                out.extend(
                    props
                        .iter()
                        .map(|(name, value)| prop_command(node, *kind, name, Some(value))),
                );
                let (parent, before) = match parent {
                    Some(parent) => (
                        parent.get(),
                        child_before(*parent, *index, None)
                            .ok_or_else(|| HostError::InvalidOp(format!("no parent {parent}")))?,
                    ),
                    None => (ROOT, None),
                };
                out.push(DomCommand::InsertBefore {
                    parent,
                    node,
                    before,
                });
            }
            Op::Remove { id } => out.push(DomCommand::Remove { node: id.get() }),
            Op::Move { parent, id, index } => {
                let before = child_before(*parent, *index, Some(*id))
                    .ok_or_else(|| HostError::InvalidOp(format!("no parent {parent}")))?;
                out.push(DomCommand::InsertBefore {
                    parent: parent.get(),
                    node: id.get(),
                    before,
                });
            }
            Op::Update { id, patch } => {
                let kind = scene
                    .node(*id)
                    .ok_or_else(|| HostError::InvalidOp(format!("no node {id}")))?
                    .kind;
                let node = id.get();
                out.extend(
                    patch
                        .removed
                        .iter()
                        .map(|name| prop_command(node, kind, name, None)),
                );
                out.extend(
                    patch
                        .set
                        .iter()
                        .map(|(name, value)| prop_command(node, kind, name, Some(value))),
                );
            }
        }
        Ok(())
    }
}

impl Host for WebHost {
    fn platform(&self) -> Platform {
        Platform::Web
    }

    fn capabilities(&self) -> Capabilities {
        Platform::Web.default_capabilities()
    }

    fn apply(&mut self, ops: &[Op]) -> Result<(), HostError> {
        let mut scene = self.scene.clone();
        let mut commands = Vec::new();
        for op in ops {
            Self::translate(&scene, op, &mut commands)?;
            scene.apply(op)?;
        }
        self.scene = scene;
        self.commands.extend(commands);
        Ok(())
    }

    fn measure_text(&self, text: &str, font_size: f32, max_width: Option<f32>) -> TextSize {
        estimate_text(text, font_size, max_width)
    }

    fn clipboard_text(&self) -> Result<Option<String>, HostError> {
        Ok(self.clipboard.clone())
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), HostError> {
        self.clipboard = Some(text.to_owned());
        self.requests
            .push_back(BrowserRequest::WriteClipboard(text.to_owned()));
        Ok(())
    }

    fn open_url(&mut self, url: &str) -> Result<(), HostError> {
        check_url(url)?;
        self.requests
            .push_back(BrowserRequest::OpenUrl(url.to_owned()));
        Ok(())
    }

    fn haptic(&mut self, _haptic: Haptic) -> Result<(), HostError> {
        self.require(Capability::Haptics)
    }

    fn safe_area(&self) -> Insets {
        self.insets
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, Tree};
    use loom_platform::{Capability, Haptic, Host, HostError};
    use loom_testing::conformance;

    use super::{BrowserRequest, WebHost};
    use crate::{Dom, DomCommand};

    fn readback(host: &WebHost) -> Option<loom_core::Snapshot> {
        let mut dom = Dom::new();
        dom.apply_all(host.pending_commands()).ok()?;
        dom.snapshot()
    }

    #[test]
    fn the_web_host_passes_conformance_through_its_dom() {
        assert_eq!(conformance(WebHost::new, readback), Ok(()));
    }

    #[test]
    fn a_reorder_becomes_insert_before_the_right_sibling() {
        let mut host = WebHost::new();
        let mut tree = Tree::new();
        let list = |keys: &[&str]| {
            Element::new(ElementKind::List).with_children(keys.iter().map(|k| {
                Element::new(ElementKind::Text)
                    .with_key(*k)
                    .with_prop("text", *k)
            }))
        };
        let first = tree.render(&list(&["a", "b", "c"]));
        assert_eq!(host.apply(&first.ops), Ok(()));
        let _ = host.take_commands();
        let second = tree.render(&list(&["c", "a", "b"]));
        assert_eq!(host.apply(&second.ops), Ok(()));
        let (Some(a), Some(c)) = (tree.find_by_key("a"), tree.find_by_key("c")) else {
            panic!("rows not mounted");
        };
        let Some(list) = tree.root() else {
            panic!("no root");
        };
        assert_eq!(
            host.take_commands(),
            vec![DomCommand::InsertBefore {
                parent: list.get(),
                node: c.get(),
                before: Some(a.get()),
            }]
        );
    }

    #[test]
    fn browser_services_queue_requests_and_haptics_are_unsupported() {
        let mut host = WebHost::new();
        assert_eq!(host.open_url("https://example.com"), Ok(()));
        assert_eq!(host.set_clipboard_text("x"), Ok(()));
        assert_eq!(
            host.take_requests(),
            vec![
                BrowserRequest::OpenUrl("https://example.com".to_owned()),
                BrowserRequest::WriteClipboard("x".to_owned()),
            ]
        );
        host.pasted("pasted".to_owned());
        assert_eq!(host.clipboard_text(), Ok(Some("pasted".to_owned())));
        assert_eq!(
            host.haptic(Haptic::Light),
            Err(HostError::Unsupported(Capability::Haptics))
        );
    }
}
