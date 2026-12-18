//! The items a popup menu holds.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, ClickEvent, Entity, IntoElement, SharedString, Window,
    prelude::FluentBuilder,
};

use super::{PopupMenu, Side};
use crate::Icon;

/// What runs when an item is clicked.
pub(crate) type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Draws an element item's content.
pub(crate) type RenderItem = Box<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// One row of a popup menu.
pub enum PopupMenuItem {
    /// A line between groups of items.
    Separator,
    /// A heading that cannot be chosen.
    Label(SharedString),
    /// A command with a text label.
    Item {
        /// Drawn at the start.
        icon: Option<Icon>,
        /// What the row says.
        label: SharedString,
        /// Shown but cannot be chosen.
        disabled: bool,
        /// Shown with a check.
        checked: bool,
        /// A destructive command, drawn in the danger color.
        danger: bool,
        /// Dispatched when chosen, and whose key is shown at the end.
        action: Option<Box<dyn Action>>,
        /// Runs when chosen, instead of dispatching the action.
        handler: Option<ClickHandler>,
    },
    /// A command whose content is drawn by the caller.
    ElementItem {
        /// Drawn at the start.
        icon: Option<Icon>,
        /// The name assistive technology reads.
        accessibility_label: Option<SharedString>,
        /// Shown but cannot be chosen.
        disabled: bool,
        /// Shown with a check.
        checked: bool,
        /// Dispatched when chosen, and whose key is shown at the end.
        action: Option<Box<dyn Action>>,
        /// Draws the content.
        render: RenderItem,
        /// Runs when chosen, instead of dispatching the action.
        handler: Option<ClickHandler>,
    },
    /// An item that opens another menu beside this one.
    Submenu {
        /// Drawn at the start.
        icon: Option<Icon>,
        /// What the row says.
        label: SharedString,
        /// Shown but cannot be opened.
        disabled: bool,
        /// The menu it opens.
        menu: Entity<PopupMenu>,
    },
}

impl std::fmt::Debug for PopupMenuItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Separator => f.write_str("Separator"),
            Self::Label(label) => f.debug_tuple("Label").field(label).finish(),
            Self::Item {
                label,
                disabled,
                checked,
                danger,
                ..
            } => f
                .debug_struct("Item")
                .field("label", label)
                .field("disabled", disabled)
                .field("checked", checked)
                .field("danger", danger)
                .finish_non_exhaustive(),
            Self::ElementItem {
                accessibility_label,
                disabled,
                checked,
                ..
            } => f
                .debug_struct("ElementItem")
                .field("accessibility_label", accessibility_label)
                .field("disabled", disabled)
                .field("checked", checked)
                .finish_non_exhaustive(),
            Self::Submenu {
                label, disabled, ..
            } => f
                .debug_struct("Submenu")
                .field("label", label)
                .field("disabled", disabled)
                .finish_non_exhaustive(),
        }
    }
}

impl FluentBuilder for PopupMenuItem {}

impl PopupMenuItem {
    /// A command labeled `label`.
    #[must_use]
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self::Item {
            icon: None,
            label: label.into(),
            disabled: false,
            checked: false,
            danger: false,
            action: None,
            handler: None,
        }
    }

    /// A command whose content `render` draws.
    #[must_use]
    pub fn element<F, E>(render: F) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        Self::ElementItem {
            icon: None,
            accessibility_label: None,
            disabled: false,
            checked: false,
            action: None,
            render: Box::new(move |window, cx| render(window, cx).into_any_element()),
            handler: None,
        }
    }

    /// An item labeled `label` that opens `menu`.
    #[must_use]
    pub fn submenu(label: impl Into<SharedString>, menu: Entity<PopupMenu>) -> Self {
        Self::Submenu {
            icon: None,
            label: label.into(),
            disabled: false,
            menu,
        }
    }

    /// A line between groups of items.
    #[must_use]
    pub fn separator() -> Self {
        Self::Separator
    }

    /// A heading that cannot be chosen.
    #[must_use]
    pub fn label(label: impl Into<SharedString>) -> Self {
        Self::Label(label.into())
    }

    /// Draws `icon` at the start of a command or submenu item.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        if let Self::Item { icon: slot, .. }
        | Self::ElementItem { icon: slot, .. }
        | Self::Submenu { icon: slot, .. } = &mut self
        {
            *slot = Some(icon.into());
        }
        self
    }

    /// The name assistive technology reads for an element item.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        if let Self::ElementItem {
            accessibility_label,
            ..
        } = &mut self
        {
            *accessibility_label = Some(label.into());
        }
        self
    }

    /// Dispatches `action` when chosen, and shows its key.
    #[must_use]
    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        if let Self::Item { action: slot, .. } | Self::ElementItem { action: slot, .. } = &mut self
        {
            *slot = Some(action);
        }
        self
    }

    /// Shows the item but lets nothing choose it.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        if let Self::Item { disabled: slot, .. }
        | Self::ElementItem { disabled: slot, .. }
        | Self::Submenu { disabled: slot, .. } = &mut self
        {
            *slot = disabled;
        }
        self
    }

    /// Shows the item with a check.
    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        if let Self::Item { checked: slot, .. } | Self::ElementItem { checked: slot, .. } =
            &mut self
        {
            *slot = checked;
        }
        self
    }

    /// Draws a command in the danger color, for one that destroys something.
    #[must_use]
    pub fn danger(mut self) -> Self {
        if let Self::Item { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }

    /// Runs `handler` when chosen, instead of dispatching the action.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        if let Self::Item { handler: slot, .. } | Self::ElementItem { handler: slot, .. } =
            &mut self
        {
            *slot = Some(Rc::new(handler));
        }
        self
    }

    /// Whether the item can be chosen.
    pub(crate) fn is_clickable(&self) -> bool {
        match self {
            Self::Item { disabled, .. }
            | Self::ElementItem { disabled, .. }
            | Self::Submenu { disabled, .. } => !disabled,
            Self::Separator | Self::Label(_) => false,
        }
    }

    pub(crate) fn is_separator(&self) -> bool {
        matches!(self, Self::Separator)
    }

    /// Whether the item is one assistive technology counts: not a separator or a heading.
    pub(crate) fn is_menu_item(&self) -> bool {
        !matches!(self, Self::Separator | Self::Label(_))
    }

    /// Whether the item draws something at its start, with checks on `check_side`.
    pub(crate) fn has_left_icon(&self, check_side: Side) -> bool {
        match self {
            Self::Item { icon, checked, .. } | Self::ElementItem { icon, checked, .. } => {
                icon.is_some() || (check_side == Side::Left && *checked)
            }
            Self::Submenu { icon, .. } => icon.is_some(),
            Self::Separator | Self::Label(_) => false,
        }
    }

    pub(crate) fn is_checked(&self) -> bool {
        match self {
            Self::Item { checked, .. } | Self::ElementItem { checked, .. } => *checked,
            _ => false,
        }
    }

    /// The name assistive technology reads for the item.
    pub(crate) fn a11y_label(&self) -> Option<SharedString> {
        match self {
            Self::Item { label, .. } | Self::Label(label) | Self::Submenu { label, .. } => {
                Some(label.clone())
            }
            Self::ElementItem {
                accessibility_label,
                ..
            } => accessibility_label.clone(),
            Self::Separator => None,
        }
    }
}
