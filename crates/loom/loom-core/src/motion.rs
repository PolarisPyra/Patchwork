//! The motion contract between Loom and a host: Leyline's seven direct view properties, the
//! layout and size feed a motion host reports for a view, and scheduled keyframe animations.

use std::fmt::Write as _;

use crate::properties::names;

/// One directly animated Android view property, numbered as Leyline's `nativeDeclare` and
/// `viewMotion` records number them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewProperty {
    TranslateX,
    TranslateY,
    ScaleFactor,
    ScaleX,
    ScaleY,
    Rotation,
    Opacity,
}

impl ViewProperty {
    /// Every direct property, in its protocol order.
    pub const ALL: [Self; 7] = [
        Self::TranslateX,
        Self::TranslateY,
        Self::ScaleFactor,
        Self::ScaleX,
        Self::ScaleY,
        Self::Rotation,
        Self::Opacity,
    ];

    /// The property's number in a motion record, 1 through 7.
    #[must_use]
    pub const fn id(self) -> u32 {
        match self {
            Self::TranslateX => 1,
            Self::TranslateY => 2,
            Self::ScaleFactor => 3,
            Self::ScaleX => 4,
            Self::ScaleY => 5,
            Self::Rotation => 6,
            Self::Opacity => 7,
        }
    }

    /// The property's Loom name, such as `translate_x`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TranslateX => names::TRANSLATE_X,
            Self::TranslateY => names::TRANSLATE_Y,
            Self::ScaleFactor => names::SCALE_FACTOR,
            Self::ScaleX => names::SCALE_X,
            Self::ScaleY => names::SCALE_Y,
            Self::Rotation => names::ROTATION,
            Self::Opacity => names::OPACITY,
        }
    }

    /// The property named `name`, or `None` when it is not one of the seven.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|property| property.name() == name)
    }

    /// The property numbered `id`, or `None` outside 1 through 7.
    #[must_use]
    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|property| property.id() == id)
    }
}

/// Where a view sits in its parent and in the window, in dp, as a motion host reports it: the
/// frame rectangle, the view's position in it, and the parent's size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotionLayout {
    pub frame_left: f32,
    pub frame_top: f32,
    pub frame_width: f32,
    pub frame_height: f32,
    pub view_left: f32,
    pub view_top: f32,
    pub parent_width: f32,
    pub parent_height: f32,
}

impl MotionLayout {
    /// Reads the eight floats of a layout record.
    #[must_use]
    pub const fn from_sample(sample: [f32; 8]) -> Self {
        Self {
            frame_left: sample[0],
            frame_top: sample[1],
            frame_width: sample[2],
            frame_height: sample[3],
            view_left: sample[4],
            view_top: sample[5],
            parent_width: sample[6],
            parent_height: sample[7],
        }
    }

    /// The eight floats of a layout record: frame left, top, width and height, view left and
    /// top, then the parent's width and height.
    #[must_use]
    pub const fn to_sample(self) -> [f32; 8] {
        [
            self.frame_left,
            self.frame_top,
            self.frame_width,
            self.frame_height,
            self.view_left,
            self.view_top,
            self.parent_width,
            self.parent_height,
        ]
    }

    /// Whether `other` holds the same numbers.
    #[must_use]
    pub fn close_to(&self, other: &Self) -> bool {
        self.to_sample()
            .iter()
            .zip(other.to_sample())
            .all(|(a, b)| (a - b).abs() < 0.01)
    }
}

/// One scheduled view animation.
///
/// `values` are the property's keyframes, spaced [`Keyframes::FRAME_MS`] milliseconds apart
/// before `speed` divides the span, after `delay_ms`. `flags` carries Leyline's two bits: bit 0
/// clear installs the 64 ms pre-draw stall guard, and bit 1 allows the tick playhead
/// adjustment.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyframes {
    pub property: ViewProperty,
    pub delay_ms: u32,
    pub speed: f32,
    pub flags: u8,
    pub values: Vec<f32>,
}

impl Keyframes {
    /// The gap between neighbouring keyframes before speed divides it, in milliseconds.
    pub const FRAME_MS: f32 = 8.3333;

    /// An animation of `property` through `values`, with no delay, unit speed and the stall
    /// guard on.
    #[must_use]
    pub fn new(property: ViewProperty, values: impl Into<Vec<f32>>) -> Self {
        Self {
            property,
            delay_ms: 0,
            speed: 1.0,
            flags: 1,
            values: values.into(),
        }
    }

    /// Starts the animation after `delay_ms` milliseconds.
    #[must_use]
    pub fn delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    /// Runs the animation `speed` times as fast as one keyframe every frame.
    #[must_use]
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// Sets the speed so the keyframes take `ms` milliseconds in all.
    #[must_use]
    pub fn over(mut self, ms: f32) -> Self {
        let steps = self.values.len().saturating_sub(1) as f32;
        self.speed = if ms > 0.0 && steps > 0.0 {
            steps * Self::FRAME_MS / ms
        } else {
            1.0
        };
        self
    }

    /// Sets the two schedule flags.
    #[must_use]
    pub fn flags(mut self, flags: u8) -> Self {
        self.flags = flags;
        self
    }

    /// How long the keyframes take to play, in milliseconds.
    #[must_use]
    pub fn duration_ms(&self) -> f32 {
        let speed = if self.speed > 0.0 { self.speed } else { 1.0 };
        let steps = self.values.len().saturating_sub(1) as f32;
        steps * Self::FRAME_MS / speed
    }

    /// The property's value `elapsed_ms` after the animation's own start, linear between
    /// neighbouring keyframes and held at the ends.
    #[must_use]
    pub fn sample(&self, elapsed_ms: f32) -> f32 {
        let Some(&first) = self.values.first() else {
            return 0.0;
        };
        let last = self.values.len() - 1;
        if last == 0 {
            return first;
        }
        let duration = self.duration_ms();
        if duration <= 0.0 {
            return self.values[last];
        }
        let position = (elapsed_ms / duration).clamp(0.0, 1.0) * last as f32;
        let index = position.floor() as usize;
        if index >= last {
            return self.values[last];
        }
        let t = position - index as f32;
        self.values[index] + (self.values[index + 1] - self.values[index]) * t
    }

    /// This animation's line in a `keyframes` property:
    /// `property delay_ms speed flags value,value,...`.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut line = format!(
            "{} {} {} {} ",
            self.property.name(),
            self.delay_ms,
            self.speed,
            self.flags
        );
        for (index, value) in self.values.iter().enumerate() {
            if index > 0 {
                line.push(',');
            }
            let _ = write!(line, "{value}");
        }
        line
    }

    /// Reads one animation from `line`, or `None` when it does not parse.
    #[must_use]
    pub fn parse_line(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        let property = ViewProperty::from_name(fields.next()?)?;
        let delay_ms = fields.next()?.parse::<u32>().ok()?;
        let speed = fields.next()?.parse::<f32>().ok()?;
        let flags = fields.next()?.parse::<u8>().ok()?;
        let values: Vec<f32> = fields
            .next()?
            .split(',')
            .filter_map(|value| value.parse::<f32>().ok())
            .collect();
        if values.is_empty() {
            return None;
        }
        Some(Self {
            property,
            delay_ms,
            speed: if speed > 0.0 { speed } else { 1.0 },
            flags,
            values,
        })
    }

    /// Every animation in `text`, skipping entries that do not parse.
    #[must_use]
    pub fn parse(text: &str) -> Vec<Self> {
        text.split(';').filter_map(Self::parse_line).collect()
    }

    /// Encodes `animations` as a `keyframes` property value.
    #[must_use]
    pub fn encode_all(animations: &[Self]) -> String {
        animations
            .iter()
            .map(Self::encode)
            .collect::<Vec<_>>()
            .join(";")
    }
}
