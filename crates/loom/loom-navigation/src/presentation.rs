/// How tall a sheet stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Detent {
    Medium,
    Large,
    /// A share of the container's height, from 0 to 1.
    Fraction(f32),
}

impl Detent {
    /// The sheet's height in a container `container` tall.
    #[must_use]
    pub fn height(self, container: f32) -> f32 {
        let share = match self {
            Self::Medium => 0.5,
            Self::Large => 0.92,
            Self::Fraction(share) => share.clamp(0., 1.),
        };
        container * share
    }
}

/// How a route is shown over the stack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Presentation {
    Modal,
    Sheet(Detent),
    FullScreen,
}

impl Presentation {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Modal => "modal",
            Self::Sheet(_) => "sheet",
            Self::FullScreen => "full-screen",
        }
    }
}

/// A route shown over the stack.
#[derive(Debug, Clone, PartialEq)]
pub struct Presented<R> {
    pub route: R,
    pub style: Presentation,
}

/// The routes shown over the stack, bottom first.
#[derive(Debug, Clone, PartialEq)]
pub struct PresentationState<R> {
    layers: Vec<Presented<R>>,
}

impl<R> Default for PresentationState<R> {
    fn default() -> Self {
        Self { layers: Vec::new() }
    }
}

impl<R> PresentationState<R> {
    pub fn present(&mut self, route: R, style: Presentation) {
        self.layers.push(Presented { route, style });
    }

    pub fn dismiss(&mut self) -> Option<Presented<R>> {
        self.layers.pop()
    }

    pub fn dismiss_all(&mut self) -> Vec<Presented<R>> {
        let mut dismissed = std::mem::take(&mut self.layers);
        dismissed.reverse();
        dismissed
    }

    #[must_use]
    pub fn top(&self) -> Option<&Presented<R>> {
        self.layers.last()
    }

    #[must_use]
    pub fn is_presenting(&self) -> bool {
        !self.layers.is_empty()
    }

    /// Moves the top sheet to `detent`. Returns whether the top layer was a sheet.
    pub fn set_detent(&mut self, detent: Detent) -> bool {
        match self.layers.last_mut() {
            Some(Presented {
                style: style @ Presentation::Sheet(_),
                ..
            }) => {
                *style = Presentation::Sheet(detent);
                true
            }
            _ => false,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Presented<R>> {
        self.layers.iter()
    }
}
