//! The radio group: one tab stop for a set of radios, which the arrow keys move through.
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, Bounds, ClickEvent, Div, Element, ElementId, FocusHandle,
    GlobalElementId, InspectorElementId, InteractiveElement, Interactivity, IntoElement,
    KeyDownEvent, KeyboardClickEvent, LayoutId, ParentElement, Pixels, RenderOnce, Role, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, accesskit, div,
};

use super::ChangeHandler;
use crate::StyledExt as _;

/// A container for a set of [`Radio`](super::Radio)s.
///
/// Which radio is checked, and what checking one does, stays with the radios. The group gives the
/// set the radio-group role and the keyboard of the ARIA radio group pattern:
///
/// - The group is one tab stop. Tab enters it on the checked radio, or the first enabled one
///   when none is checked, and the next Tab leaves it.
/// - Down and Right move focus to the next enabled radio, Up and Left to the one before, along
///   either axis, wrapping at both ends. Moving also checks the radio: its `on_change(true)` runs.
/// - Space checks the focused radio when it is unchecked.
/// - Disabled radios are passed over and never take focus from the keyboard.
///
/// Inside a group, the group decides each radio's tab stop; a radio's own `tab_index` and
/// `tab_stop` apply only outside one.
#[derive(IntoElement)]
pub struct RadioGroup {
    id: ElementId,
    base: Stateful<Div>,
    style: StyleRefinement,
    axis: Axis,
    synthetic_children: Option<SyntheticChildren>,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for RadioGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RadioGroup")
            .field("id", &self.id)
            .field("axis", &self.axis)
            .finish_non_exhaustive()
    }
}

impl RadioGroup {
    /// An empty group with the given id, laid out vertically.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            style: StyleRefinement::default(),
            axis: Axis::Vertical,
            synthetic_children: None,
            children: Vec::new(),
        }
    }

    /// The axis assistive technology announces; vertical by default. The arrow keys work the
    /// same along either.
    #[must_use]
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }
}

/// A radio registered with its group while the group lays out, in tree order.
pub(super) struct RadioEntry {
    pub(super) focus_handle: FocusHandle,
    pub(super) checked: bool,
    pub(super) disabled: bool,
    pub(super) on_change: Option<ChangeHandler>,
    pub(super) size_of_set: Option<usize>,
}

/// The radios of one group, as last rendered, and which of them is its tab stop.
#[derive(Default)]
pub(super) struct RadioRegistry {
    entries: Vec<RadioEntry>,
    /// The radio that is the group's tab stop, chosen after the last layout.
    stop: Option<FocusHandle>,
}

type RegistryRef = Rc<RefCell<RadioRegistry>>;

thread_local! {
    #[cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local, reason = "Android Clippy flags the already const initializer in thread_local expansion"))]
    static GROUP_STACK: RefCell<Vec<RegistryRef>> = const { RefCell::new(Vec::new()) };
}

impl RadioRegistry {
    /// The registry of the radio group laying out now, if any.
    pub(super) fn current() -> Option<RegistryRef> {
        GROUP_STACK.with(|stack| stack.borrow().last().cloned())
    }

    pub(super) fn is_stop(&self, focus_handle: &FocusHandle) -> bool {
        self.stop.as_ref() == Some(focus_handle)
    }

    pub(super) fn register(&mut self, entry: RadioEntry) {
        self.entries.push(entry);
    }
}

/// Wraps a group so the radios rendered while it lays out, however deeply nested, register with
/// it, and its registry matches what was rendered last.
struct RadioGroupScope {
    registry: RegistryRef,
    inner: AnyElement,
}

impl Element for RadioGroupScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.registry.borrow_mut().entries.clear();
        GROUP_STACK.with(|stack| stack.borrow_mut().push(Rc::clone(&self.registry)));
        let layout_id = self.inner.request_layout(window, cx);
        GROUP_STACK.with(|stack| stack.borrow_mut().pop());
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if sync_tab_stop(&self.registry, window) {
            // A refresh asked for while drawing is ignored, so ask on the next frame, for the
            // radios to pick up the new stop.
            window.on_next_frame(|window, _| window.refresh());
        }
        self.inner.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// Makes one enabled radio the group's tab stop: the focused one while the group has focus,
/// otherwise the checked one, otherwise the first. True when the stop changed.
fn sync_tab_stop(registry: &RegistryRef, window: &Window) -> bool {
    let mut registry = registry.borrow_mut();
    let enabled = |entry: &&RadioEntry| !entry.disabled;
    let stop = registry
        .entries
        .iter()
        .filter(enabled)
        .find(|entry| entry.focus_handle.is_focused(window))
        .or_else(|| registry.entries.iter().filter(enabled).find(|e| e.checked))
        .or_else(|| registry.entries.iter().find(|entry| !entry.disabled))
        .map(|entry| entry.focus_handle.clone());
    if registry.stop == stop {
        false
    } else {
        registry.stop = stop;
        true
    }
}

/// Moves focus, and the check, to the next or previous enabled radio on an arrow key.
fn handle_key_down(
    registry: &RegistryRef,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    // A parent that already handled the key owns it.
    if event.keystroke.modifiers.modified() || window.default_prevented() {
        return;
    }
    let forward = match event.keystroke.key.as_str() {
        "down" | "right" => true,
        "up" | "left" => false,
        _ => return,
    };

    let (target, on_change) = {
        let entries = &registry.borrow().entries;
        let Some(current) = entries
            .iter()
            .position(|entry| entry.focus_handle.is_focused(window))
        else {
            return;
        };
        let enabled: Vec<usize> = (0..entries.len())
            .filter(|&ix| !entries[ix].disabled)
            .collect();
        let (Some(&first), Some(&last)) = (enabled.first(), enabled.last()) else {
            return;
        };
        let target = if forward {
            enabled
                .iter()
                .copied()
                .find(|&ix| ix > current)
                .unwrap_or(first)
        } else {
            enabled
                .iter()
                .rev()
                .copied()
                .find(|&ix| ix < current)
                .unwrap_or(last)
        };
        let entry = &entries[target];
        let on_change = (!entry.checked).then(|| entry.on_change.clone()).flatten();
        (entry.focus_handle.clone(), on_change)
    };

    cx.stop_propagation();
    window.prevent_default();
    window.focus(&target, cx);
    if sync_tab_stop(registry, window) {
        window.refresh();
    }
    // Selection follows focus. The handler runs once the registry is no longer borrowed, since
    // it usually renders the group again.
    if let Some(on_change) = on_change {
        let event = ClickEvent::Keyboard(KeyboardClickEvent::default());
        on_change(true, &event, window, cx);
    }
}

impl Styled for RadioGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for RadioGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for RadioGroup {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for RadioGroup {
    fn a11y_synthetic_children(
        mut self,
        f: impl FnOnce(&mut gpui::A11ySubtreeBuilder) + 'static,
    ) -> Self {
        self.synthetic_children = Some(Box::new(f));
        self
    }
}

impl RenderOnce for RadioGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            base,
            style,
            axis,
            synthetic_children,
            children,
        } = self;

        // The registry outlives the frame, so the key handler sees the radios rendered last, in
        // the order they are drawn.
        let registry = Rc::clone(
            window
                .use_keyed_state(id, cx, |_, _| RegistryRef::default())
                .read(cx),
        );
        let key_handler = {
            let registry = Rc::clone(&registry);
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                handle_key_down(&registry, event, window, cx);
            }
        };

        RadioGroupScope {
            registry: Rc::clone(&registry),
            inner: base
                .role(Role::RadioGroup)
                .aria_orientation(match axis {
                    Axis::Horizontal => accesskit::Orientation::Horizontal,
                    Axis::Vertical => accesskit::Orientation::Vertical,
                })
                .on_key_down(key_handler)
                // The radios register while laying out. Use the total they declare, since the
                // group may draw only part of the set.
                .a11y_synthetic_children(move |builder| {
                    let entries = &registry.borrow().entries;
                    if let Some(size) = entries.iter().find_map(|entry| entry.size_of_set) {
                        builder.parent_node().set_size_of_set(size);
                    }
                    if let Some(build) = synthetic_children {
                        build(builder);
                    }
                })
                .children(children)
                .refine_style(&style)
                .into_any_element(),
        }
    }
}
type SyntheticChildren = Box<dyn FnOnce(&mut gpui::A11ySubtreeBuilder)>;
