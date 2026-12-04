/// A width and a height; either may be infinite when unbounded.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const ZERO: Self = Self::new(0., 0.);

    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// A placed box: its top-left corner and its size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    #[must_use]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// Space at each edge.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spacing {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Spacing {
    #[must_use]
    pub const fn uniform(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    #[must_use]
    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }

    #[must_use]
    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
}

/// The smallest and largest size a box may take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constraints {
    pub min: Size,
    pub max: Size,
}

impl Constraints {
    #[must_use]
    pub const fn tight(size: Size) -> Self {
        Self {
            min: size,
            max: size,
        }
    }

    #[must_use]
    pub const fn loose(max: Size) -> Self {
        Self {
            min: Size::ZERO,
            max,
        }
    }

    #[must_use]
    pub fn constrain(&self, size: Size) -> Size {
        Size::new(
            size.width
                .clamp(self.min.width, self.max.width.max(self.min.width)),
            size.height
                .clamp(self.min.height, self.max.height.max(self.min.height)),
        )
    }

    /// These constraints less `spacing` on every side.
    #[must_use]
    pub fn deflate(&self, spacing: Spacing) -> Self {
        let shrink = |value: f32, by: f32| (value - by).max(0.);
        Self {
            min: Size::new(
                shrink(self.min.width, spacing.horizontal()),
                shrink(self.min.height, spacing.vertical()),
            ),
            max: Size::new(
                shrink(self.max.width, spacing.horizontal()),
                shrink(self.max.height, spacing.vertical()),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Constraints, Rect, Size, Spacing};

    #[test]
    fn constraints_clamp_and_deflate() {
        let c = Constraints {
            min: Size::new(10., 10.),
            max: Size::new(100., f32::INFINITY),
        };
        assert_eq!(c.constrain(Size::new(500., 5.)), Size::new(100., 10.));
        let inner = c.deflate(Spacing::uniform(8.));
        assert_eq!(inner.min, Size::new(0., 0.));
        assert_eq!(inner.max.width, 84.);
        assert!(inner.max.height.is_infinite());
    }

    #[test]
    fn rects_hit_test_and_overlap() {
        let a = Rect::new(0., 0., 10., 10.);
        assert!(a.contains(5., 5.));
        assert!(!a.contains(10., 5.));
        assert!(a.intersects(&Rect::new(9., 9., 5., 5.)));
        assert!(!a.intersects(&Rect::new(10., 0., 5., 5.)));
    }
}
