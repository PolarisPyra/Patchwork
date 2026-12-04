use std::collections::BTreeMap;
use std::fmt;

/// The property names Loom's own crates read and write.
pub mod names {
    pub const TEXT: &str = "text";
    pub const LABEL: &str = "label";
    pub const ROLE: &str = "role";
    pub const SRC: &str = "src";
    pub const VALUE: &str = "value";
    pub const PLACEHOLDER: &str = "placeholder";
    pub const FOCUSABLE: &str = "focusable";
    pub const TAB_INDEX: &str = "tab_index";
    pub const HIDDEN: &str = "hidden";
    pub const AXIS: &str = "axis";
    pub const ALIGN: &str = "align";
    pub const JUSTIFY: &str = "justify";
    pub const GAP: &str = "gap";
    pub const PADDING: &str = "padding";
    pub const WIDTH: &str = "width";
    pub const HEIGHT: &str = "height";
    pub const GROW: &str = "grow";
    pub const FONT_SIZE: &str = "font_size";
}

/// One property's value.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    Bool(bool),
    Int(i64),
    Float(f32),
    Text(String),
    /// A color packed as `0xRRGGBBAA`.
    Color(u32),
}

impl PropValue {
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "integer properties are small sizes and counts"
    )]
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Self::Float(value) => Some(*value),
            Self::Int(value) => Some(*value as f32),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
}

impl fmt::Display for PropValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Float(value) => write!(f, "{value}"),
            Self::Text(value) => f.write_str(value),
            Self::Color(value) => write!(f, "#{value:08x}"),
        }
    }
}

impl From<bool> for PropValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for PropValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<i32> for PropValue {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<f32> for PropValue {
    fn from(value: f32) -> Self {
        Self::Float(value)
    }
}

impl From<&str> for PropValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for PropValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// An element's properties, ordered by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Properties(BTreeMap<String, PropValue>);

impl Properties {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<PropValue>) {
        self.0.insert(name.into(), value.into());
    }

    pub fn remove(&mut self, name: &str) -> Option<PropValue> {
        self.0.remove(name)
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&PropValue> {
        self.0.get(name)
    }

    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(PropValue::as_str)
    }

    #[must_use]
    pub fn float(&self, name: &str) -> Option<f32> {
        self.get(name).and_then(PropValue::as_f32)
    }

    #[must_use]
    pub fn flag(&self, name: &str) -> bool {
        self.get(name).and_then(PropValue::as_bool).unwrap_or(false)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &PropValue)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The changes that turn `self` into `next`.
    #[must_use]
    pub fn diff(&self, next: &Self) -> PropsPatch {
        let set = next
            .0
            .iter()
            .filter(|(name, value)| self.0.get(*name) != Some(*value))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let removed = self
            .0
            .keys()
            .filter(|name| !next.0.contains_key(*name))
            .cloned()
            .collect();
        PropsPatch { set, removed }
    }

    pub fn apply(&mut self, patch: &PropsPatch) {
        for name in &patch.removed {
            self.0.remove(name);
        }
        for (name, value) in &patch.set {
            self.0.insert(name.clone(), value.clone());
        }
    }
}

impl<K: Into<String>, V: Into<PropValue>> FromIterator<(K, V)> for Properties {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(
            iter.into_iter()
                .map(|(name, value)| (name.into(), value.into()))
                .collect(),
        )
    }
}

/// Property changes: values to set and names to drop.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PropsPatch {
    pub set: Vec<(String, PropValue)>,
    pub removed: Vec<String>,
}

impl PropsPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.removed.is_empty()
    }
}

/// The direction a container lays its children along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Axis {
    Horizontal,
    #[default]
    Vertical,
    /// Children stacked on top of each other.
    Depth,
}

/// Where children sit across a container's axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

/// How spare room along a container's axis is shared out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

macro_rules! vocabulary {
    ($ty:ty { $($variant:ident => $name:literal),* $(,)? }) => {
        impl $ty {
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $name),* }
            }

            #[must_use]
            pub fn parse(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)* _ => None }
            }
        }

        impl From<$ty> for PropValue {
            fn from(value: $ty) -> Self {
                Self::Text(value.as_str().to_owned())
            }
        }
    };
}

vocabulary!(Axis { Horizontal => "horizontal", Vertical => "vertical", Depth => "depth" });
vocabulary!(Align { Start => "start", Center => "center", End => "end", Stretch => "stretch" });
vocabulary!(Justify {
    Start => "start",
    Center => "center",
    End => "end",
    SpaceBetween => "space-between",
});

#[cfg(test)]
mod tests {
    use super::{Align, Axis, Justify, PropValue, Properties};

    #[test]
    fn diff_sets_changed_values_and_drops_missing_ones() {
        let old: Properties = [("a", 1), ("b", 2), ("c", 3)].into_iter().collect();
        let mut next: Properties = [("a", 1), ("b", 5)].into_iter().collect();
        next.set("d", "new");
        let patch = old.diff(&next);
        assert_eq!(
            patch.set,
            vec![
                ("b".to_owned(), PropValue::Int(5)),
                ("d".to_owned(), PropValue::Text("new".to_owned()))
            ]
        );
        assert_eq!(patch.removed, vec!["c".to_owned()]);
        let mut applied = old.clone();
        applied.apply(&patch);
        assert_eq!(applied, next);
        assert!(next.diff(&next).is_empty());
    }

    #[test]
    fn values_read_back_and_print_canonically() {
        assert_eq!(PropValue::Int(3).as_f32(), Some(3.0));
        assert_eq!(PropValue::Color(0x11_22_33_ff).to_string(), "#112233ff");
        assert_eq!(PropValue::from(true).to_string(), "true");
        assert_eq!(PropValue::from("x").as_str(), Some("x"));
        assert_eq!(PropValue::from(1.5_f32).as_bool(), None);
    }

    #[test]
    fn layout_vocabulary_round_trips() {
        for axis in [Axis::Horizontal, Axis::Vertical, Axis::Depth] {
            assert_eq!(Axis::parse(axis.as_str()), Some(axis));
        }
        assert_eq!(Align::parse("stretch"), Some(Align::Stretch));
        assert_eq!(Justify::parse("space-between"), Some(Justify::SpaceBetween));
        assert_eq!(Justify::parse("sideways"), None);
    }
}
