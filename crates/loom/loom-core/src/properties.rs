use std::collections::BTreeMap;
use std::fmt;

/// Property names shared by Loom guests and hosts.
pub mod names {
    pub const TEXT: &str = "text";
    pub const VALUE: &str = "value";
    pub const PLACEHOLDER: &str = "placeholder";
    pub const HIDDEN: &str = "hidden";
    pub const AXIS: &str = "axis";
    pub const GAP: &str = "gap";
    pub const WIDTH: &str = "width";
    pub const HEIGHT: &str = "height";
    /// Horizontal translation in dp on Android.
    pub const TRANSLATE_X: &str = "translate_x";
    /// Vertical translation in dp on Android.
    pub const TRANSLATE_Y: &str = "translate_y";
    /// Uniform Android view scale.
    pub const SCALE_FACTOR: &str = "scale_factor";
    /// Horizontal Android view scale.
    pub const SCALE_X: &str = "scale_x";
    /// Vertical Android view scale.
    pub const SCALE_Y: &str = "scale_y";
    /// Android view rotation in degrees.
    pub const ROTATION: &str = "rotation";
    /// Android view alpha from zero to one.
    pub const OPACITY: &str = "opacity";
    /// Holds an Android scroll host at an absolute offset in dp; remove it to release the hold.
    pub const SCROLL_HOLD: &str = "scroll_hold";
    /// A scheduled keyframe animation list, as `motion::Keyframes::encode` writes it.
    pub const KEYFRAMES: &str = "keyframes";
    /// The motion properties a view lets worklets write, comma separated.
    pub const MOTION_DECLARE: &str = "motion_declare";
    /// A name for a view the host reports motion layout and size for.
    pub const MOTION_NAME: &str = "motion_name";
    /// Marks the subtree whose layout changes play along the keyboard animation.
    pub const MORPH: &str = "morph";
    /// The portal slot's number, the rectangle and radius in dp, and whether it shows.
    pub const PORTAL_SLOT: &str = "portal_slot";
    pub const PORTAL_X: &str = "portal_x";
    pub const PORTAL_Y: &str = "portal_y";
    pub const PORTAL_W: &str = "portal_w";
    pub const PORTAL_H: &str = "portal_h";
    pub const PORTAL_RADIUS: &str = "portal_radius";
    pub const PORTAL_VISIBLE: &str = "portal_visible";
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
        let mut set = Vec::new();
        let mut removed = Vec::new();
        let mut old_iter = self.0.iter();
        let mut new_iter = next.0.iter();
        let mut old_cur = old_iter.next();
        let mut new_cur = new_iter.next();
        while let (Some((old_key, old_val)), Some((new_key, new_val))) = (old_cur, new_cur) {
            match old_key.cmp(new_key) {
                std::cmp::Ordering::Less => {
                    removed.push(old_key.clone());
                    old_cur = old_iter.next();
                }
                std::cmp::Ordering::Greater => {
                    set.push((new_key.clone(), new_val.clone()));
                    new_cur = new_iter.next();
                }
                std::cmp::Ordering::Equal => {
                    if old_val != new_val {
                        set.push((new_key.clone(), new_val.clone()));
                    }
                    old_cur = old_iter.next();
                    new_cur = new_iter.next();
                }
            }
        }
        if let Some((old_key, _)) = old_cur {
            removed.push(old_key.clone());
            removed.extend(old_iter.map(|(k, _)| k.clone()));
        }
        if let Some((new_key, new_val)) = new_cur {
            set.push((new_key.clone(), new_val.clone()));
            set.extend(new_iter.map(|(k, v)| (k.clone(), v.clone())));
        }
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
