use loom_core::{Element, ElementKind};
use loom_layout::{Rect, Size};

/// Which side of its anchor an overlay sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Above,
    Below,
    Start,
    End,
}

impl Placement {
    #[must_use]
    pub fn opposite(self) -> Self {
        match self {
            Self::Above => Self::Below,
            Self::Below => Self::Above,
            Self::Start => Self::End,
            Self::End => Self::Start,
        }
    }

    fn rect(self, anchor: Rect, size: Size, gap: f32) -> Rect {
        let centre_x = anchor.x + (anchor.width - size.width) / 2.;
        let centre_y = anchor.y + (anchor.height - size.height) / 2.;
        let (x, y) = match self {
            Self::Above => (centre_x, anchor.y - gap - size.height),
            Self::Below => (centre_x, anchor.bottom() + gap),
            Self::Start => (anchor.x - gap - size.width, centre_y),
            Self::End => (anchor.right() + gap, centre_y),
        };
        Rect::new(x, y, size.width, size.height)
    }
}

fn fits(placement: Placement, rect: Rect, bounds: Rect) -> bool {
    match placement {
        Placement::Above | Placement::Below => {
            rect.y >= bounds.y && rect.bottom() <= bounds.bottom()
        }
        Placement::Start | Placement::End => rect.x >= bounds.x && rect.right() <= bounds.right(),
    }
}

/// Places an overlay `size` big beside `anchor` on the `preferred` side, flipping to the other
/// side when it does not fit there, then sliding it inside `bounds`.
#[must_use]
pub fn place(
    anchor: Rect,
    size: Size,
    bounds: Rect,
    preferred: Placement,
    gap: f32,
) -> (Placement, Rect) {
    let other = preferred.opposite();
    let chosen = if fits(preferred, preferred.rect(anchor, size, gap), bounds)
        || !fits(other, other.rect(anchor, size, gap), bounds)
    {
        preferred
    } else {
        other
    };
    let rect = chosen.rect(anchor, size, gap);
    let x = rect.x.min(bounds.right() - size.width).max(bounds.x);
    let y = rect.y.min(bounds.bottom() - size.height).max(bounds.y);
    (chosen, Rect::new(x, y, size.width, size.height))
}

/// Content laid over the rest, in order.
#[must_use]
pub fn overlay(children: impl IntoIterator<Item = Element>) -> Element {
    Element::new(ElementKind::Overlay).with_children(children)
}

#[cfg(test)]
mod tests {
    use loom_layout::{Rect, Size};

    use super::{Placement, place};

    #[test]
    fn overlays_flip_when_cramped_and_stay_on_screen() {
        let bounds = Rect::new(0., 0., 300., 300.);
        let size = Size::new(100., 50.);
        let (chosen, rect) = place(
            Rect::new(100., 100., 40., 20.),
            size,
            bounds,
            Placement::Below,
            4.,
        );
        assert_eq!(
            (chosen, rect),
            (Placement::Below, Rect::new(70., 124., 100., 50.))
        );
        let (chosen, rect) = place(
            Rect::new(0., 270., 40., 20.),
            size,
            bounds,
            Placement::Below,
            4.,
        );
        assert_eq!((chosen, rect.x, rect.y), (Placement::Above, 0., 216.));
        let (chosen, _) = place(
            Rect::new(0., 0., 300., 300.),
            size,
            bounds,
            Placement::End,
            0.,
        );
        assert_eq!(chosen, Placement::End);
    }
}
