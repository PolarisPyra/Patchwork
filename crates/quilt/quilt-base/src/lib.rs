//! Quilt's foundations: the window root, toasts, Markdown text, window-wide selection and the code
//! editor. Adapted from gpui-base 1.0 (Apache-2.0); see NOTICE.

mod a11y_disabled;
pub mod actions;
pub mod animation;
#[doc(hidden)]
pub mod async_util;
mod auto_scroll;
mod button;
pub mod component_traits;
mod element_ext;
mod event;
mod focus_trap;
mod geometry;
mod global_state;
pub mod input;
mod layout_direction;
#[cfg(target_os = "macos")]
mod macos_accessibility;
pub mod motion;
mod number_input;
mod observe;
mod overscroll;
pub mod plot;
mod reveal_tab_focus;
mod root;
mod scroll_bounce;
mod scrollable_mask;
mod scrollbar;
mod selectable_text;
mod state_style;
mod styled;
pub mod text;
mod text_boundary;
mod text_selection;
mod theme;
pub mod theme_tokens;
mod toast;
mod touch_selection;
mod virtual_list;

pub use auto_scroll::AutoScroll;
pub use button::{Button, ButtonStyles};
pub use component_traits::FocusableExt;
pub use component_traits::{Disableable, Selectable};
pub use element_ext::ElementExt;
// Shared with `gpui-component`'s rows (menu items, command palette); not a
// public API.
#[doc(hidden)]
pub use a11y_disabled::A11yDisabledExt;
pub use event::{InteractiveElementExt, OngoingScrollExt};
pub use focus_trap::FocusTrapElement;
#[doc(hidden)]
pub use focus_trap::active_focus_trap;
pub use geometry::*;
pub use global_state::{DeferredPopover, GlobalState};
pub use input::{Editor, Input, InputBase, InputStyles, Textarea};
pub use layout_direction::{LayoutDirection, LogicalStyledExt};
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use macos_accessibility::install_window_hit_test_forwarder;
pub use motion::{
    Discrete, DiscreteError, Easing, EasingError, Interpolate, IterationCount, Keyframe,
    KeyframeError, Keyframes, LinearStop, MotionPhase, MotionReveal, MotionStatus, MotionTransform,
    MotionValue, PlaybackDirection, Presence, PresencePhase, PresenceSample, ReducedMotion,
    Sequence, SequenceSample, SequenceStep, SignedDuration, Spring, SpringError, Stagger,
    StaggerOrigin, StepPosition, Timing, TimingSample, Transition, TransitionId, TransitionState,
    animate_keyframes, spring, transition, transition_with_status,
};
pub use number_input::{
    Decrement, Increment, NumberInput, NumberInputEvent, NumberInputText, NumberStep, StepAction,
    step_value,
};
pub use observe::{ObservedElement, ObservedTextElement, TestSupportExt, TestTextExt};
pub use plot::PlotMotion;
pub use root::{Root, RootPlugin};
pub use scroll_bounce::{ScrollBounce, ScrollBounceMotion};
pub use scrollable_mask::{
    HorizontalScrollClaim, RoundedFrameCover, ScrollableMask, last_horizontal_scroll_claim,
};
pub use scrollbar::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarPlacement, ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
pub use selectable_text::SelectableText;
pub use state_style::StateStyle;
#[cfg(any(feature = "inspector", debug_assertions))]
pub use styled::styled_ext_reflection_methods;
pub use styled::{RoleOverride, StyledExt, box_shadow, h_flex, v_flex};
pub use text::{
    CaretAffinity, InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode,
    MarkdownParseContext, MarkdownPlugin, RangeHighlight, RangeHighlightError, RenderedText,
    SelectionFormat, SourceHit, TableData, TaskToggleEvent, Text, TextView, TextViewDefaults,
    TextViewMotion, TextViewPlugin, TextViewSelection, TextViewState, TextViewStyle, html,
    markdown, markdown_ast,
};
pub use text_selection::{
    TextSelection, TextSelectionContentKey, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionLayer, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints, TouchHandleLayout,
};
pub use theme::{PlotTheme, ResizableTheme, ScrollbarTheme, Theme, ThemeAppearance};
pub use theme_tokens::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
pub use toast::{
    Toast, ToastAdvance, ToastManager, ToastMotion, ToastOptions, ToastStack, ToastStackState,
    ToastTransitionStatus,
};
pub use touch_selection::{SelectionEdge, TouchHandle, TouchSelectionSnapshot};
#[doc(hidden)]
pub use virtual_list::virtual_list;
pub use virtual_list::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};

use gpui::App;

/// Returns whether the application is compiled for iOS or Android.
///
/// This is a compile-time platform check, not a screen-size or input-device check.
#[inline]
pub const fn is_mobile() -> bool {
    cfg!(any(target_os = "ios", target_os = "android"))
}

/// Initializes global infrastructure owned by the base layer.
pub fn init(cx: &mut App) {
    let _ = Theme::global_mut(cx);
    GlobalState::init(cx);
    layout_direction::init(cx);
    focus_trap::init(cx);
    number_input::init(cx);
    input::init(cx);
    text::init(cx);
    root::init(cx);
}
