use std::any::Any;
use std::collections::HashMap;
use std::fmt;

use crate::element::ElementId;

/// State that outlives a render: named slots, per-element slots, focus and a dirty flag.
#[derive(Default)]
pub struct Context {
    slots: HashMap<String, Box<dyn Any>>,
    element_slots: HashMap<(ElementId, String), Box<dyn Any>>,
    focused: Option<ElementId>,
    dirty: bool,
}

impl fmt::Debug for Context {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context")
            .field("slots", &self.slots.len())
            .field("element_slots", &self.element_slots.len())
            .field("focused", &self.focused)
            .field("dirty", &self.dirty)
            .finish()
    }
}

impl Context {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn get<T: 'static>(&self, key: &str) -> Option<&T> {
        self.slots.get(key).and_then(|slot| slot.downcast_ref())
    }

    /// The slot's value, or `default` when it is empty or holds another type.
    #[must_use]
    pub fn get_or<T: Clone + 'static>(&self, key: &str, default: T) -> T {
        self.get::<T>(key).cloned().unwrap_or(default)
    }

    pub fn set<T: 'static>(&mut self, key: &str, value: T) {
        self.slots.insert(key.to_owned(), Box::new(value));
        self.dirty = true;
    }

    /// Changes a slot in place, starting it from `init` when it is empty, and asks for a render.
    pub fn update<T: 'static>(
        &mut self,
        key: &str,
        init: impl FnOnce() -> T,
        f: impl FnOnce(&mut T),
    ) {
        let mut value = take(self.slots.remove(key)).unwrap_or_else(init);
        f(&mut value);
        self.set(key, value);
    }

    #[must_use]
    pub fn get_for<T: 'static>(&self, id: ElementId, key: &str) -> Option<&T> {
        self.element_slots
            .get(&(id, key.to_owned()))
            .and_then(|slot| slot.downcast_ref())
    }

    pub fn set_for<T: 'static>(&mut self, id: ElementId, key: &str, value: T) {
        self.element_slots
            .insert((id, key.to_owned()), Box::new(value));
        self.dirty = true;
    }

    /// Drops the state of every element `alive` turns down, as after it unmounts.
    pub fn prune(&mut self, alive: impl Fn(ElementId) -> bool) {
        self.element_slots.retain(|(id, _), _| alive(*id));
        if self.focused.is_some_and(|id| !alive(id)) {
            self.focused = None;
        }
    }

    pub fn focus(&mut self, id: Option<ElementId>) {
        if self.focused != id {
            self.focused = id;
            self.dirty = true;
        }
    }

    #[must_use]
    pub fn focused(&self) -> Option<ElementId> {
        self.focused
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Whether anything asked for a render since the last call, clearing the request.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

fn take<T: 'static>(slot: Option<Box<dyn Any>>) -> Option<T> {
    slot.and_then(|slot| slot.downcast::<T>().ok())
        .map(|value| *value)
}

#[cfg(test)]
mod tests {
    use super::Context;
    use crate::ElementId;

    #[test]
    fn slots_keep_values_and_mark_the_context_dirty() {
        let mut cx = Context::new();
        assert_eq!(cx.get_or("count", 0_u32), 0);
        cx.update("count", || 0_u32, |count| *count += 2);
        cx.update("count", || 0_u32, |count| *count += 3);
        assert_eq!(cx.get::<u32>("count"), Some(&5));
        assert!(cx.take_dirty());
        assert!(!cx.take_dirty());
        cx.update("count", String::new, |text| text.push('x'));
        assert_eq!(cx.get::<String>("count").map(String::as_str), Some("x"));
    }

    #[test]
    fn element_state_and_focus_go_when_the_element_unmounts() {
        let mut cx = Context::new();
        let (a, b) = (ElementId::new(1), ElementId::new(2));
        cx.set_for(a, "scroll", 10.0_f32);
        cx.set_for(b, "scroll", 20.0_f32);
        cx.focus(Some(b));
        cx.prune(|id| id == a);
        assert_eq!(cx.get_for::<f32>(a, "scroll"), Some(&10.0));
        assert_eq!(cx.get_for::<f32>(b, "scroll"), None);
        assert_eq!(cx.focused(), None);
    }
}
