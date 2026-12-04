use crate::presentation::{Presentation, PresentationState, Presented};
use crate::route::RouteStack;

/// What going back did.
#[derive(Debug, Clone, PartialEq)]
pub enum Back<R> {
    Dismissed(Presented<R>),
    Popped(R),
    AtRoot,
}

/// A route stack with routes presented over it. Back dismisses what is presented before it pops.
#[derive(Debug, Clone, PartialEq)]
pub struct Navigator<R> {
    stack: RouteStack<R>,
    presented: PresentationState<R>,
}

impl<R> Navigator<R> {
    #[must_use]
    pub fn new(root: R) -> Self {
        Self {
            stack: RouteStack::new(root),
            presented: PresentationState::default(),
        }
    }

    /// Pushes `route` onto the stack, dismissing anything presented over it.
    pub fn push(&mut self, route: R) {
        self.presented.dismiss_all();
        self.stack.push(route);
    }

    pub fn present(&mut self, route: R, style: Presentation) {
        self.presented.present(route, style);
    }

    pub fn back(&mut self) -> Back<R> {
        if let Some(presented) = self.presented.dismiss() {
            Back::Dismissed(presented)
        } else if let Some(route) = self.stack.pop() {
            Back::Popped(route)
        } else {
            Back::AtRoot
        }
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.presented.is_presenting() || self.stack.can_pop()
    }

    #[must_use]
    pub fn stack(&self) -> &RouteStack<R> {
        &self.stack
    }

    #[must_use]
    pub fn presented(&self) -> &PresentationState<R> {
        &self.presented
    }

    /// What the user is looking at: the top presented route, or else the top of the stack.
    #[must_use]
    pub fn visible(&self) -> &R {
        self.presented
            .top()
            .map_or_else(|| self.stack.top(), |presented| &presented.route)
    }
}

#[cfg(test)]
mod tests {
    use super::{Back, Navigator};
    use crate::{Detent, Presentation, Presented};

    #[test]
    fn back_dismisses_then_pops_then_stops_at_the_root() {
        let mut nav = Navigator::new("home");
        nav.push("chat");
        nav.present("share", Presentation::Sheet(Detent::Medium));
        assert_eq!(*nav.visible(), "share");
        assert_eq!(
            nav.back(),
            Back::Dismissed(Presented {
                route: "share",
                style: Presentation::Sheet(Detent::Medium)
            })
        );
        assert_eq!(nav.back(), Back::Popped("chat"));
        assert!(!nav.can_go_back());
        assert_eq!(nav.back(), Back::AtRoot);
    }

    #[test]
    fn pushing_clears_what_was_presented() {
        let mut nav = Navigator::new(0);
        nav.present(9, Presentation::Modal);
        nav.push(1);
        assert!(!nav.presented().is_presenting());
        assert_eq!(*nav.visible(), 1);
        assert_eq!(nav.stack().depth(), 2);
    }
}
