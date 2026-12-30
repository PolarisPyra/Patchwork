//! The steps of a reply, each on an allocation of its own.

use std::ops::Index;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::Part;

/// A reply's text, reasoning and tool calls in the order they happened.
///
/// Copies share their parts, and changing one copies only that part. A reply that streams for an
/// hour has thousands of them and is changed while the UI still shows it, so a copy of it has to
/// cost next to nothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Parts(Vec<Arc<Part>>);

impl Parts {
    #[must_use]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Part> {
        self.0.get(index).map(|part| &**part)
    }

    #[must_use]
    pub fn last(&self) -> Option<&Part> {
        self.0.last().map(|part| &**part)
    }

    /// The parts on the allocations copies of the reply share, to tell which of them changed.
    #[must_use]
    pub fn shared(&self) -> &[Arc<Part>] {
        &self.0
    }

    /// Mutable access to the shared part allocations, so callers can inspect each part before
    /// cloning with [`Arc::make_mut`].
    pub fn shared_mut(&mut self) -> &mut [Arc<Part>] {
        &mut self.0
    }

    #[must_use]
    pub fn iter(&self) -> Iter<'_> {
        self.into_iter()
    }

    pub fn push(&mut self, part: Part) {
        self.0.push(Arc::new(part));
    }

    /// The last part, to change.
    pub fn last_mut(&mut self) -> Option<&mut Part> {
        self.0.last_mut().map(Arc::make_mut)
    }

    /// Every part, to change. Each one still shared is copied as it is reached.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Part> {
        self.0.iter_mut().map(Arc::make_mut)
    }

    /// The last part that `is` accepts, to change. The others stay shared.
    pub fn rfind_mut(&mut self, is: impl Fn(&Part) -> bool) -> Option<&mut Part> {
        self.0.iter_mut().rfind(|part| is(part)).map(Arc::make_mut)
    }

    pub fn retain(&mut self, keep: impl Fn(&Part) -> bool) {
        self.0.retain(|part| keep(part));
    }

    pub fn shrink_to_fit(&mut self) {
        self.0.shrink_to_fit();
    }
}

impl PartialEq for Parts {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
    }
}

impl Index<usize> for Parts {
    type Output = Part;

    fn index(&self, index: usize) -> &Part {
        &self.0[index]
    }
}

impl From<Vec<Arc<Part>>> for Parts {
    fn from(parts: Vec<Arc<Part>>) -> Self {
        Self(parts)
    }
}

impl<'a> IntoIterator for &'a Parts {
    type Item = &'a Part;
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        Iter(self.0.iter())
    }
}

/// The parts of a reply in order, from [`Parts::iter`].
#[derive(Debug, Clone)]
pub struct Iter<'a>(std::slice::Iter<'a, Arc<Part>>);

impl<'a> Iterator for Iter<'a> {
    type Item = &'a Part;

    fn next(&mut self) -> Option<&'a Part> {
        self.0.next().map(|part| &**part)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }

    fn nth(&mut self, n: usize) -> Option<&'a Part> {
        self.0.nth(n).map(|part| &**part)
    }
}

impl DoubleEndedIterator for Iter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(|part| &**part)
    }
}

impl ExactSizeIterator for Iter<'_> {}
