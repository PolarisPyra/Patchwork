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

#[cfg(test)]
mod tests {
    use super::{Detent, Presentation, PresentationState};

    #[test]
    fn layers_dismiss_top_first() {
        let mut state = PresentationState::default();
        state.present("share", Presentation::Sheet(Detent::Medium));
        state.present("confirm", Presentation::Modal);
        assert_eq!(state.top().map(|p| p.route), Some("confirm"));
        assert!(!state.set_detent(Detent::Large));
        assert_eq!(state.dismiss().map(|p| p.route), Some("confirm"));
        assert!(state.set_detent(Detent::Large));
        assert_eq!(
            state.top().map(|p| p.style),
            Some(Presentation::Sheet(Detent::Large))
        );
        state.present("more", Presentation::FullScreen);
        let routes: Vec<_> = state.dismiss_all().into_iter().map(|p| p.route).collect();
        assert_eq!(routes, ["more", "share"]);
        assert!(!state.is_presenting());
    }

    #[test]
    fn detents_size_against_the_container() {
        assert!((Detent::Medium.height(800.) - 400.).abs() < f32::EPSILON);
        assert!((Detent::Fraction(2.).height(800.) - 800.).abs() < f32::EPSILON);
        assert_eq!(Presentation::Sheet(Detent::Large).name(), "sheet");
    }
}
