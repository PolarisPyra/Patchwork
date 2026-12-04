/// A stack of routes that always keeps its root.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteStack<R> {
    routes: Vec<R>,
    root: R,
}

impl<R> RouteStack<R> {
    #[must_use]
    pub fn new(root: R) -> Self {
        Self {
            routes: Vec::new(),
            root,
        }
    }

    pub fn push(&mut self, route: R) {
        self.routes.push(route);
    }

    /// Pops the top route, unless only the root is left.
    pub fn pop(&mut self) -> Option<R> {
        self.routes.pop()
    }

    /// Swaps the top route, or the root when it stands alone, for `route`, returning the old one.
    pub fn replace(&mut self, route: R) -> R {
        match self.routes.last_mut() {
            Some(top) => std::mem::replace(top, route),
            None => std::mem::replace(&mut self.root, route),
        }
    }

    /// Pops everything above the root, returning what was popped, top first.
    pub fn pop_to_root(&mut self) -> Vec<R> {
        let mut popped = std::mem::take(&mut self.routes);
        popped.reverse();
        popped
    }

    /// Pops down to the topmost route `matches` picks, leaving it on top. Returns whether one did.
    pub fn pop_to(&mut self, matches: impl Fn(&R) -> bool) -> bool {
        if let Some(at) = self.routes.iter().rposition(&matches) {
            self.routes.truncate(at + 1);
            true
        } else if matches(&self.root) {
            self.routes.clear();
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn top(&self) -> &R {
        self.routes.last().unwrap_or(&self.root)
    }

    #[must_use]
    pub fn root(&self) -> &R {
        &self.root
    }

    /// How many routes there are, the root included.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.routes.len() + 1
    }

    #[must_use]
    pub fn can_pop(&self) -> bool {
        !self.routes.is_empty()
    }

    /// The routes from the root up.
    pub fn iter(&self) -> impl Iterator<Item = &R> {
        std::iter::once(&self.root).chain(&self.routes)
    }
}

#[cfg(test)]
mod tests {
    use super::RouteStack;

    #[test]
    fn the_root_survives_every_pop() {
        let mut stack = RouteStack::new("home");
        assert_eq!(stack.pop(), None);
        stack.push("list");
        stack.push("detail");
        assert_eq!(stack.depth(), 3);
        assert_eq!(*stack.top(), "detail");
        assert_eq!(stack.pop(), Some("detail"));
        assert_eq!(stack.pop_to_root(), vec!["list"]);
        assert_eq!(*stack.top(), "home");
        assert!(!stack.can_pop());
    }

    #[test]
    fn replace_and_pop_to_work_on_the_top_down() {
        let mut stack = RouteStack::new("home");
        assert_eq!(stack.replace("start"), "home");
        stack.push("a");
        stack.push("b");
        stack.push("c");
        assert_eq!(stack.replace("d"), "c");
        assert!(stack.pop_to(|r| *r == "a"));
        assert_eq!(stack.iter().copied().collect::<Vec<_>>(), ["start", "a"]);
        assert!(!stack.pop_to(|r| *r == "zzz"));
        assert!(stack.pop_to(|r| *r == "start"));
        assert_eq!(stack.depth(), 1);
    }
}
