mod navigator;
mod presentation;
mod route;

pub use navigator::{Back, Navigator};
pub use presentation::{Detent, Presentation, PresentationState, Presented};
pub use route::RouteStack;

#[derive(Debug)]
pub struct History<T>(Vec<T>);

impl<T> Default for History<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Copy + PartialEq> History<T> {
    pub fn open(&mut self, from: T, to: T) {
        if from != to {
            self.0.push(from);
        }
    }

    pub fn back(&mut self) -> Option<T> {
        self.0.pop()
    }

    #[must_use]
    pub fn peek(&self) -> Option<T> {
        self.0.last().copied()
    }

    #[must_use]
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
