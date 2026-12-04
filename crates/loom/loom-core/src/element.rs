use std::fmt;

use crate::context::Context;
use crate::event::{Event, EventKind, Handler, Propagation};
use crate::properties::{PropValue, Properties};

/// A mounted element's identity, stable for as long as it stays in its tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ElementId(u64);

impl ElementId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ElementId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// What an element is, which decides how a host draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementKind {
    View,
    Stack,
    Flow,
    Text,
    Image,
    Input,
    Canvas,
    Scroll,
    List,
    Navigator,
    Overlay,
    Media,
}

impl ElementKind {
    pub const ALL: [Self; 12] = [
        Self::View,
        Self::Stack,
        Self::Flow,
        Self::Text,
        Self::Image,
        Self::Input,
        Self::Canvas,
        Self::Scroll,
        Self::List,
        Self::Navigator,
        Self::Overlay,
        Self::Media,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Stack => "stack",
            Self::Flow => "flow",
            Self::Text => "text",
            Self::Image => "image",
            Self::Input => "input",
            Self::Canvas => "canvas",
            Self::Scroll => "scroll",
            Self::List => "list",
            Self::Navigator => "navigator",
            Self::Overlay => "overlay",
            Self::Media => "media",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// The key that keeps an element's identity across renders when its siblings move.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(String);

impl Key {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for Key {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for Key {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<usize> for Key {
    fn from(value: usize) -> Self {
        Self(value.to_string())
    }
}

/// A description of an element and its children, rendered into a [`Tree`](crate::Tree).
#[derive(Debug, Clone)]
pub struct Element {
    kind: ElementKind,
    key: Option<Key>,
    props: Properties,
    handlers: Vec<(EventKind, Handler)>,
    children: Vec<Element>,
}

impl Element {
    #[must_use]
    pub fn new(kind: ElementKind) -> Self {
        Self {
            kind,
            key: None,
            props: Properties::new(),
            handlers: Vec::new(),
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_key(mut self, key: impl Into<Key>) -> Self {
        self.key = Some(key.into());
        self
    }

    #[must_use]
    pub fn with_prop(mut self, name: impl Into<String>, value: impl Into<PropValue>) -> Self {
        self.props.set(name, value);
        self
    }

    #[must_use]
    pub fn with_child(mut self, child: Element) -> Self {
        self.children.push(child);
        self
    }

    #[must_use]
    pub fn with_children(mut self, children: impl IntoIterator<Item = Element>) -> Self {
        self.children.extend(children);
        self
    }

    #[must_use]
    pub fn on(
        mut self,
        kind: EventKind,
        handler: impl Fn(&Event, &mut Context) -> Propagation + 'static,
    ) -> Self {
        self.handlers.push((kind, Handler::new(handler)));
        self
    }

    pub fn set_prop(&mut self, name: impl Into<String>, value: impl Into<PropValue>) {
        self.props.set(name, value);
    }

    #[must_use]
    pub fn kind(&self) -> ElementKind {
        self.kind
    }

    #[must_use]
    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    #[must_use]
    pub fn props(&self) -> &Properties {
        &self.props
    }

    #[must_use]
    pub fn handlers(&self) -> &[(EventKind, Handler)] {
        &self.handlers
    }

    #[must_use]
    pub fn children(&self) -> &[Element] {
        &self.children
    }
}

#[cfg(test)]
mod tests {
    use super::{Element, ElementKind, Key};
    use crate::{EventKind, Propagation};

    #[test]
    fn kinds_round_trip_through_their_names() {
        for kind in ElementKind::ALL {
            assert_eq!(ElementKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(ElementKind::from_name("table"), None);
    }

    #[test]
    fn the_builder_collects_key_props_handlers_and_children() {
        let element = Element::new(ElementKind::Stack)
            .with_key(3_usize)
            .with_prop("gap", 4.0_f32)
            .on(EventKind::Activate, |_, _| Propagation::Stop)
            .with_children([Element::new(ElementKind::Text)]);
        assert_eq!(element.key(), Some(&Key::from("3")));
        assert_eq!(element.props().float("gap"), Some(4.0));
        assert_eq!(element.handlers().len(), 1);
        assert_eq!(element.children().len(), 1);
    }
}
