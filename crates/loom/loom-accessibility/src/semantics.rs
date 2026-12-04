use loom_core::{ElementId, ElementKind, EventKind, Node, Tree, names};

use crate::focus::is_focusable;

/// What an element is to assistive technology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Button,
    Link,
    Text,
    Heading,
    Image,
    TextField,
    List,
    ScrollArea,
    Dialog,
    Media,
    Group,
    Generic,
}

impl Role {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "button" => Self::Button,
            "link" => Self::Link,
            "text" => Self::Text,
            "heading" => Self::Heading,
            "image" => Self::Image,
            "textfield" => Self::TextField,
            "list" => Self::List,
            "scroll" => Self::ScrollArea,
            "dialog" => Self::Dialog,
            "media" => Self::Media,
            "group" => Self::Group,
            _ => return None,
        })
    }

    /// The role a node plays: its `role` property, or else what its kind and handlers imply.
    #[must_use]
    pub fn of(node: &Node) -> Self {
        if let Some(role) = node.props().text(names::ROLE).and_then(Self::parse) {
            return role;
        }
        match node.kind() {
            ElementKind::Text => Self::Text,
            ElementKind::Image | ElementKind::Canvas => Self::Image,
            ElementKind::Input => Self::TextField,
            ElementKind::List => Self::List,
            ElementKind::Scroll => Self::ScrollArea,
            ElementKind::Media => Self::Media,
            _ if node.listens(EventKind::Activate) => Self::Button,
            _ => Self::Generic,
        }
    }
}

/// Something assistive technology can do to a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Activate,
    Focus,
    Scroll,
    SetValue,
}

/// A node as assistive technology sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticNode {
    pub id: ElementId,
    pub role: Role,
    pub label: Option<String>,
    pub value: Option<String>,
    pub actions: Vec<Action>,
    pub children: Vec<SemanticNode>,
}

fn text_within(tree: &Tree, id: ElementId, out: &mut Vec<String>) {
    let Some(node) = tree.node(id) else {
        return;
    };
    if node.kind() == ElementKind::Text
        && let Some(text) = node.props().text(names::TEXT)
    {
        out.push(text.to_owned());
    }
    for child in node.children() {
        text_within(tree, *child, out);
    }
}

fn label(tree: &Tree, node: &Node, role: Role) -> Option<String> {
    if let Some(label) = node.props().text(names::LABEL) {
        return Some(label.to_owned());
    }
    match role {
        Role::Text | Role::Heading => node.props().text(names::TEXT).map(str::to_owned),
        Role::Button | Role::Link => {
            let mut parts = Vec::new();
            text_within(tree, node.id(), &mut parts);
            (!parts.is_empty()).then(|| parts.join(" "))
        }
        _ => None,
    }
}

fn derive(tree: &Tree, id: ElementId) -> Vec<SemanticNode> {
    let Some(node) = tree.node(id) else {
        return Vec::new();
    };
    if node.props().flag(names::HIDDEN) {
        return Vec::new();
    }
    let role = Role::of(node);
    let mut actions = Vec::new();
    if node.listens(EventKind::Activate) || matches!(role, Role::Button | Role::Link) {
        actions.push(Action::Activate);
    }
    if is_focusable(node) {
        actions.push(Action::Focus);
    }
    if matches!(role, Role::List | Role::ScrollArea) {
        actions.push(Action::Scroll);
    }
    if role == Role::TextField {
        actions.push(Action::SetValue);
    }
    let label = label(tree, node, role);
    let leaf = matches!(role, Role::Button | Role::Link | Role::Text | Role::Heading);
    let children: Vec<SemanticNode> = if leaf {
        Vec::new()
    } else {
        node.children()
            .iter()
            .flat_map(|child| derive(tree, *child))
            .collect()
    };
    if role == Role::Generic && label.is_none() && actions.is_empty() {
        return children;
    }
    vec![SemanticNode {
        id,
        role,
        label,
        value: node.props().text(names::VALUE).map(str::to_owned),
        actions,
        children,
    }]
}

/// The tree as assistive technology sees it, under a group for the root. Hidden subtrees drop
/// out, and plain containers with nothing to say give way to their children.
#[must_use]
pub fn semantics(tree: &Tree) -> Option<SemanticNode> {
    let root = tree.root()?;
    let mut nodes = derive(tree, root);
    if nodes.len() == 1 && nodes[0].id == root {
        return nodes.pop();
    }
    Some(SemanticNode {
        id: root,
        role: Role::Group,
        label: None,
        value: None,
        actions: Vec::new(),
        children: nodes,
    })
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, EventKind, Propagation, Tree, names};

    use super::{Action, Role, semantics};

    #[test]
    fn plain_containers_flatten_and_buttons_read_their_text() {
        let mut tree = Tree::new();
        tree.render(
            &Element::new(ElementKind::Stack)
                .with_child(
                    Element::new(ElementKind::View).with_child(
                        Element::new(ElementKind::Text).with_prop(names::TEXT, "Inbox"),
                    ),
                )
                .with_child(
                    Element::new(ElementKind::View)
                        .on(EventKind::Activate, |_, _| Propagation::Stop)
                        .with_child(Element::new(ElementKind::Text).with_prop(names::TEXT, "Send")),
                )
                .with_child(
                    Element::new(ElementKind::Input)
                        .with_prop(names::LABEL, "Message")
                        .with_prop(names::VALUE, "hi"),
                )
                .with_child(Element::new(ElementKind::Image).with_prop(names::HIDDEN, true)),
        );
        let Some(root) = semantics(&tree) else {
            panic!("no semantics");
        };
        assert_eq!(root.role, Role::Group);
        let roles: Vec<_> = root
            .children
            .iter()
            .map(|n| (n.role, n.label.as_deref()))
            .collect();
        assert_eq!(
            roles,
            [
                (Role::Text, Some("Inbox")),
                (Role::Button, Some("Send")),
                (Role::TextField, Some("Message")),
            ]
        );
        assert_eq!(root.children[1].actions, [Action::Activate, Action::Focus]);
        assert_eq!(root.children[2].value.as_deref(), Some("hi"));
        assert!(root.children[2].actions.contains(&Action::SetValue));
    }

    #[test]
    fn an_explicit_role_wins() {
        let mut tree = Tree::new();
        tree.render(
            &Element::new(ElementKind::Text)
                .with_prop(names::ROLE, "heading")
                .with_prop(names::TEXT, "Settings"),
        );
        let root = semantics(&tree);
        assert_eq!(root.as_ref().map(|n| n.role), Some(Role::Heading));
        assert_eq!(Role::parse("nope"), None);
    }
}
