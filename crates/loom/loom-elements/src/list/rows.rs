use std::ops::Range;

/// Row heights with running totals, so finding the rows at a scroll offset is a binary search.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowHeights {
    ends: Vec<f32>,
}

impl RowHeights {
    #[must_use]
    pub fn new(heights: Vec<f32>) -> Self {
        let mut total = 0.;
        let ends = heights
            .into_iter()
            .map(|h| {
                total += h.max(0.);
                total
            })
            .collect();
        Self { ends }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    #[must_use]
    pub fn total(&self) -> f32 {
        self.ends.last().copied().unwrap_or(0.)
    }

    /// Where row `index` starts; past the end, the total.
    #[must_use]
    pub fn offset_of(&self, index: usize) -> f32 {
        index
            .checked_sub(1)
            .and_then(|i| self.ends.get(i))
            .copied()
            .unwrap_or(if index == 0 { 0. } else { self.total() })
    }

    #[must_use]
    pub fn height_of(&self, index: usize) -> f32 {
        self.ends
            .get(index)
            .map_or(0., |end| end - self.offset_of(index))
    }

    /// The row at `y`, or the last row when `y` is past the end.
    #[must_use]
    pub fn index_at(&self, y: f32) -> Option<usize> {
        if self.ends.is_empty() {
            return None;
        }
        Some(
            self.ends
                .partition_point(|end| *end <= y)
                .min(self.ends.len() - 1),
        )
    }

    /// The rows in a `viewport` long view at `offset`, with `overscan` more each side.
    #[must_use]
    pub fn visible_range(&self, offset: f32, viewport: f32, overscan: usize) -> Range<usize> {
        let Some(first) = self.index_at(offset.max(0.)) else {
            return 0..0;
        };
        let bottom = offset + viewport.max(0.);
        let last = self
            .ends
            .partition_point(|end| *end < bottom)
            .clamp(first, self.ends.len() - 1);
        first.saturating_sub(overscan)..(last + 1 + overscan).min(self.ends.len())
    }
}

#[cfg(test)]
mod tests {
    use super::RowHeights;

    #[test]
    fn rows_are_found_by_offset() {
        let rows = RowHeights::new(vec![10., 30., 20., 40.]);
        assert!((rows.total() - 100.).abs() < f32::EPSILON);
        assert!((rows.offset_of(2) - 40.).abs() < f32::EPSILON);
        assert!((rows.offset_of(9) - 100.).abs() < f32::EPSILON);
        assert!((rows.height_of(1) - 30.).abs() < f32::EPSILON);
        assert_eq!(rows.index_at(39.9), Some(1));
        assert_eq!(rows.index_at(40.), Some(2));
        assert_eq!(rows.index_at(500.), Some(3));
        assert_eq!(rows.visible_range(15., 20., 0), 1..2);
        assert_eq!(rows.visible_range(15., 30., 1), 0..4);
        assert_eq!(RowHeights::default().visible_range(0., 10., 2), 0..0);
    }
}
