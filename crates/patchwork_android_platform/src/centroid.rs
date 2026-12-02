use gpui::{Pixels, Point};

#[derive(Debug, Default)]
pub(crate) struct CentroidTracker {
    count: usize,
    offset: Point<Pixels>,
    position: Option<Point<Pixels>>,
}

impl CentroidTracker {
    pub(crate) fn down(&mut self, raw: Point<Pixels>) -> Point<Pixels> {
        self.count = 1;
        self.offset = Point::default();
        self.position = Some(raw);
        raw
    }

    pub(crate) fn rebase(&mut self, count: usize, raw: Point<Pixels>) -> Point<Pixels> {
        if let Some(prev) = self.position {
            self.offset = prev - raw;
            self.count = count;
            prev
        } else {
            self.count = count;
            self.offset = Point::default();
            self.position = Some(raw);
            raw
        }
    }

    pub(crate) fn moved(&mut self, count: usize, raw: Point<Pixels>) -> Point<Pixels> {
        if let Some(prev) = self.position
            && count != self.count
        {
            self.offset = prev - raw;
            self.count = count;
            return prev;
        }
        let pos = raw + self.offset;
        self.position = Some(pos);
        self.count = count;
        pos
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px};

    use super::CentroidTracker;

    #[test]
    fn adding_and_lifting_fingers_preserves_continuity_and_tracks_centroid() {
        let mut tracker = CentroidTracker::default();
        assert_eq!(
            tracker.down(point(px(100.), px(200.))),
            point(px(100.), px(200.))
        );
        assert_eq!(
            tracker.moved(1, point(px(120.), px(200.))),
            point(px(120.), px(200.))
        );

        assert_eq!(
            tracker.rebase(2, point(px(220.), px(200.))),
            point(px(120.), px(200.))
        );
        assert_eq!(
            tracker.moved(2, point(px(260.), px(210.))),
            point(px(160.), px(210.))
        );

        assert_eq!(
            tracker.rebase(1, point(px(360.), px(210.))),
            point(px(160.), px(210.))
        );
        assert_eq!(
            tracker.moved(1, point(px(390.), px(210.))),
            point(px(190.), px(210.))
        );

        tracker.clear();
        assert_eq!(
            tracker.down(point(px(50.), px(50.))),
            point(px(50.), px(50.))
        );
    }
}
