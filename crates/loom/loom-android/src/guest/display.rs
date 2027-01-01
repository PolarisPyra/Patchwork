//! The display Android assigned to this activity, in GPUI logical pixels.

use std::time::Duration;
use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay};
#[cfg(target_os = "android")]
use gpui::{point, px, size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Display {
    id: DisplayId,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    refresh: Duration,
}

impl Display {
    #[cfg(target_os = "android")]
    pub(super) fn from_sample(id: u64, data: &[f32]) -> Option<Self> {
        let &[x, y, w, h, left, top, right, bottom, hz] = data else {
            return None;
        };
        if !data.iter().all(|v| v.is_finite()) || hz <= 0.0 || w < left + right || h < top + bottom
        {
            return None;
        }
        Some(Self {
            id: DisplayId::new(id),
            bounds: Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
            visible: Bounds::new(
                point(px(x + left), px(y + top)),
                size(px(w - left - right), px(h - top - bottom)),
            ),
            refresh: Duration::try_from_secs_f64(1.0 / f64::from(hz)).ok()?,
        })
    }
}

impl PlatformDisplay for Display {
    fn id(&self) -> DisplayId {
        self.id
    }
    fn uuid(&self) -> anyhow::Result<uuid::Uuid> {
        anyhow::bail!("Android display IDs do not identify hardware across reboots")
    }
    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }
    fn visible_bounds(&self) -> Bounds<Pixels> {
        self.visible
    }
    fn refresh_interval(&self) -> Option<Duration> {
        Some(self.refresh)
    }
}
