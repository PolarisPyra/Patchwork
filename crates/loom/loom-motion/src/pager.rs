use crate::fling::{Fling, MAX_VELOCITY, MIN_VELOCITY, Settle};

/// Paging through equal pages, settling on one after a swipe.
///
/// A swipe let go at up to 50 dp a second goes to the nearest page. A faster one is projected
/// with Android's fling physics, its speed capped at 8000 dp a second, and goes to the page
/// boundary just past where the fling would come to rest, however many pages away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pager {
    pub page_width: f32,
    pub page_count: usize,
    /// The fastest, in dp a second, a swipe can be let go and still go to the nearest page.
    pub fling_threshold: f32,
    /// The fastest, in dp a second, a swipe is taken to be let go.
    pub max_velocity: f32,
    pub fling: Fling,
}

impl Pager {
    #[must_use]
    pub fn new(page_width: f32, page_count: usize) -> Self {
        Self {
            page_width,
            page_count,
            fling_threshold: MIN_VELOCITY,
            max_velocity: MAX_VELOCITY,
            fling: Fling::default(),
        }
    }

    /// The scroll offset that shows page `page`.
    #[must_use]
    pub fn offset_for(&self, page: usize) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "page counts are small")]
        let page = page.min(self.page_count.saturating_sub(1)) as f32;
        page * self.page_width
    }

    /// `velocity` within the pager's cap.
    #[must_use]
    pub fn clamp_velocity(&self, velocity: f32) -> f32 {
        if velocity.is_finite() {
            velocity.clamp(-self.max_velocity, self.max_velocity)
        } else {
            0.
        }
    }

    /// The page to settle on when a swipe from `current` is let go at `offset` moving at
    /// `velocity`, positive toward later pages. A slow swipe goes to the nearest page, at most
    /// one from `current`; a fast one to the page past its projected end.
    #[must_use]
    pub fn target_page(&self, current: usize, offset: f32, velocity: f32) -> usize {
        let last = self.page_count.saturating_sub(1);
        let current = current.min(last);
        if self.page_width <= 0. {
            return current;
        }
        let velocity = self.clamp_velocity(velocity);
        let target = if velocity.abs() <= self.fling_threshold {
            let nearest = (offset / self.page_width).round().max(0.);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "rounded and clamped to zero"
            )]
            let nearest = nearest as usize;
            nearest.clamp(current.saturating_sub(1), current + 1)
        } else {
            let end = (offset + self.fling.distance(velocity)).clamp(0., self.offset_for(last));
            let page = end / self.page_width;
            let page = if velocity > 0. {
                page.ceil()
            } else {
                page.floor()
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "rounded from a clamped, non-negative offset"
            )]
            let page = page.max(0.) as usize;
            page
        };
        target.min(last)
    }

    /// The move from `offset` onto `page`, let go at `velocity`, carrying that speed.
    #[must_use]
    pub fn settle(&self, offset: f32, page: usize, velocity: f32) -> Settle {
        Settle::new(
            self.offset_for(page) - offset,
            self.clamp_velocity(velocity),
        )
    }
}
