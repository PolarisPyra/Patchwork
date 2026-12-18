//! What the removed UI-test layer hooked into: each call hands back the element unchanged.
use gpui::{Element, Hitbox, InteractiveElement, IntoElement, SharedString};

#[doc(hidden)]
pub type ObservedElement<E> = E;

/// Kept so the elements that called it still read as they did; it returns the element itself.
pub trait TestSupportExt:
    Element<PrepaintState = Option<Hitbox>> + InteractiveElement + Sized
{
    /// Returns the element unchanged.
    fn test_support(self) -> ObservedElement<Self> {
        self
    }
}
impl<E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement> TestSupportExt for E {}

#[doc(hidden)]
pub type ObservedTextElement<E> = E;

/// Kept so text components still read as they did; it builds the element and drops `text`.
pub trait TestTextExt: IntoElement + Sized {
    /// Builds the element; `text` is not kept.
    fn test_text(self, text: impl Into<SharedString>) -> ObservedTextElement<Self::Element> {
        let _ = text.into();
        self.into_element()
    }

    /// Like [`Self::test_text`], for an image's alternative text.
    fn test_alt_text(self, text: impl Into<SharedString>) -> ObservedTextElement<Self::Element> {
        let _ = text.into();
        self.into_element()
    }
}
impl<E: IntoElement> TestTextExt for E {}
