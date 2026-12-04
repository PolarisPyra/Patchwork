use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use loom_core::Snapshot;
use loom_platform::HostError;

use crate::command::{DomCommand, KIND_ATTRIBUTE, ROOT, prop_for};

/// One element in a [`Dom`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomNode {
    pub tag: &'static str,
    pub attributes: BTreeMap<String, String>,
    pub text: Option<String>,
    pub children: Vec<u64>,
    pub parent: Option<u64>,
}

/// An in-memory DOM that carries out [`DomCommand`]s as a browser would, for tests and for
/// rendering HTML on the server.
#[derive(Debug, Clone, Default)]
pub struct Dom {
    nodes: HashMap<u64, DomNode>,
    container: Vec<u64>,
}

fn invalid(why: String) -> HostError {
    HostError::InvalidOp(why)
}

impl Dom {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn node(&self, node: u64) -> Option<&DomNode> {
        self.nodes.get(&node)
    }

    /// Carries out `commands` in order.
    ///
    /// # Errors
    ///
    /// [`HostError::InvalidOp`] for a command about a node the DOM does not have.
    pub fn apply_all<'a>(
        &mut self,
        commands: impl IntoIterator<Item = &'a DomCommand>,
    ) -> Result<(), HostError> {
        commands
            .into_iter()
            .try_for_each(|command| self.apply(command))
    }

    /// Carries out one command.
    ///
    /// # Errors
    ///
    /// As [`Dom::apply_all`].
    pub fn apply(&mut self, command: &DomCommand) -> Result<(), HostError> {
        match command {
            DomCommand::Create { node, tag } => {
                if *node == ROOT || self.nodes.contains_key(node) {
                    return Err(invalid(format!("node {node} already exists")));
                }
                self.nodes.insert(
                    *node,
                    DomNode {
                        tag,
                        attributes: BTreeMap::new(),
                        text: None,
                        children: Vec::new(),
                        parent: None,
                    },
                );
            }
            DomCommand::SetAttribute { node, name, value } => {
                self.get(*node)?
                    .attributes
                    .insert(name.clone(), value.clone());
            }
            DomCommand::RemoveAttribute { node, name } => {
                self.get(*node)?.attributes.remove(name);
            }
            DomCommand::SetText { node, text } => self.get(*node)?.text = Some(text.clone()),
            DomCommand::ClearText { node } => self.get(*node)?.text = None,
            DomCommand::InsertBefore {
                parent,
                node,
                before,
            } => {
                self.get(*node)?;
                if *parent != ROOT {
                    self.get(*parent)?;
                }
                self.detach(*node);
                let siblings = self.children_mut(*parent)?;
                let at = match before {
                    Some(before) => siblings
                        .iter()
                        .position(|child| child == before)
                        .ok_or_else(|| invalid(format!("{before} is not under {parent}")))?,
                    None => siblings.len(),
                };
                siblings.insert(at, *node);
                self.get(*node)?.parent = Some(*parent);
            }
            DomCommand::Remove { node } => {
                self.get(*node)?;
                self.detach(*node);
                let mut pending = vec![*node];
                while let Some(node) = pending.pop() {
                    if let Some(removed) = self.nodes.remove(&node) {
                        pending.extend(removed.children);
                    }
                }
            }
        }
        Ok(())
    }

    fn get(&mut self, node: u64) -> Result<&mut DomNode, HostError> {
        self.nodes
            .get_mut(&node)
            .ok_or_else(|| invalid(format!("no node {node}")))
    }

    fn children_mut(&mut self, parent: u64) -> Result<&mut Vec<u64>, HostError> {
        if parent == ROOT {
            Ok(&mut self.container)
        } else {
            self.get(parent).map(|node| &mut node.children)
        }
    }

    fn detach(&mut self, node: u64) {
        let Some(parent) = self.nodes.get_mut(&node).and_then(|n| n.parent.take()) else {
            return;
        };
        if let Ok(siblings) = self.children_mut(parent) {
            siblings.retain(|child| *child != node);
        }
    }

    /// The page container's contents as HTML.
    #[must_use]
    pub fn to_html(&self) -> String {
        let mut out = String::new();
        for node in &self.container {
            self.write_html(*node, &mut out);
        }
        out
    }

    fn write_html(&self, node: u64, out: &mut String) {
        let Some(n) = self.nodes.get(&node) else {
            return;
        };
        out.push('<');
        out.push_str(n.tag);
        for (name, value) in &n.attributes {
            let _ = write!(out, " {name}=\"{}\"", escape(value));
        }
        out.push('>');
        if matches!(n.tag, "img" | "input") {
            return;
        }
        if let Some(text) = &n.text {
            out.push_str(&escape(text));
        }
        for child in &n.children {
            self.write_html(*child, out);
        }
        let _ = write!(out, "</{}>", n.tag);
    }

    /// What the container's first element shows, read back as Loom sees it.
    #[must_use]
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.container
            .first()
            .and_then(|node| self.snapshot_of(*node))
    }

    fn snapshot_of(&self, node: u64) -> Option<Snapshot> {
        let n = self.nodes.get(&node)?;
        let mut props: BTreeMap<String, String> = n
            .attributes
            .iter()
            .filter_map(|(name, value)| Some((prop_for(name)?, value.clone())))
            .collect();
        if let Some(text) = &n.text {
            props.insert("text".to_owned(), text.clone());
        }
        Some(Snapshot {
            kind: n.attributes.get(KIND_ATTRIBUTE)?.clone(),
            props,
            children: n
                .children
                .iter()
                .filter_map(|child| self.snapshot_of(*child))
                .collect(),
        })
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::Dom;
    use crate::command::{DomCommand, ROOT};

    #[test]
    fn insert_before_moves_nodes_that_are_already_placed() {
        let mut dom = Dom::new();
        let commands = [
            DomCommand::Create {
                node: 1,
                tag: "div",
            },
            DomCommand::Create {
                node: 2,
                tag: "span",
            },
            DomCommand::Create {
                node: 3,
                tag: "img",
            },
            DomCommand::InsertBefore {
                parent: ROOT,
                node: 1,
                before: None,
            },
            DomCommand::InsertBefore {
                parent: 1,
                node: 2,
                before: None,
            },
            DomCommand::InsertBefore {
                parent: 1,
                node: 3,
                before: Some(2),
            },
            DomCommand::SetText {
                node: 2,
                text: "a < b".to_owned(),
            },
            DomCommand::SetAttribute {
                node: 3,
                name: "src".to_owned(),
                value: "x.png".to_owned(),
            },
            DomCommand::InsertBefore {
                parent: 1,
                node: 2,
                before: Some(3),
            },
        ];
        assert_eq!(dom.apply_all(&commands), Ok(()));
        assert_eq!(
            dom.to_html(),
            "<div><span>a &lt; b</span><img src=\"x.png\"></div>"
        );
        assert_eq!(dom.apply(&DomCommand::Remove { node: 1 }), Ok(()));
        assert_eq!(dom.to_html(), "");
        assert!(dom.node(2).is_none());
        assert!(dom.apply(&DomCommand::ClearText { node: 2 }).is_err());
    }
}
