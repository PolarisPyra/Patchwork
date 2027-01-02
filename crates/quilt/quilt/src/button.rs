//! Quilt's button: a label, an icon or any children, in one of a few looks, that acts on a
//! click, Enter or Space.
//!
//! It draws as gpui-component's button did, from Quilt's tokens: the same sizes, padding,
//! corners and colors in each state, so moving a control over changes nothing on screen.

use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, ClickEvent, ElementId, FocusHandle, Hsla, InteractiveElement,
    Interactivity, IntoElement, MouseButton, ParentElement, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative,
};
use quilt_seam::{TooltipContent, TooltipState};
use quilt_swatch::{Theme, border_focus, radius, theme};

use crate::{
    Disableable, FocusableExt, Icon, Selectable, Sizable, Size, Spinner, StyledExt as _,
    tooltip_box,
};

/// How round a button's corners are.
#[derive(Debug, Default, Clone, Copy)]
pub enum ButtonRounded {
    None,
    Small,
    #[default]
    Medium,
    Large,
    Size(Pixels),
}

impl From<Pixels> for ButtonRounded {
    fn from(px: Pixels) -> Self {
        Self::Size(px)
    }
}

/// The colors of a button drawn in its own look, given with [`ButtonVariants::custom`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonCustomVariant {
    color: Hsla,
    foreground: Hsla,
    hover_foreground: Option<Hsla>,
    active_foreground: Option<Hsla>,
    hover: Hsla,
    active: Hsla,
}

impl ButtonCustomVariant {
    /// No fill, in the text color.
    #[must_use]
    pub fn new(cx: &App) -> Self {
        Self {
            color: gpui::transparent_black(),
            foreground: theme(cx).text,
            hover_foreground: None,
            active_foreground: None,
            hover: gpui::transparent_black(),
            active: gpui::transparent_black(),
        }
    }

    /// The base color: the button fills with it at 20% at rest, and an outline button draws its
    /// border in it.
    #[must_use]
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = color;
        self
    }

    /// The text color.
    #[must_use]
    pub fn foreground(mut self, color: Hsla) -> Self {
        self.foreground = color;
        self
    }

    /// The text color under the pointer; the [`foreground`](Self::foreground) by default.
    #[must_use]
    pub fn hover_foreground(mut self, color: Hsla) -> Self {
        self.hover_foreground = Some(color);
        self
    }

    /// The text color while pressed or selected; the [`hover_foreground`](Self::hover_foreground),
    /// else the [`foreground`](Self::foreground), by default.
    #[must_use]
    pub fn active_foreground(mut self, color: Hsla) -> Self {
        self.active_foreground = Some(color);
        self
    }

    /// The fill under the pointer; none by default.
    #[must_use]
    pub fn hover(mut self, color: Hsla) -> Self {
        self.hover = color;
        self
    }

    /// The fill while pressed or selected; none by default.
    #[must_use]
    pub fn active(mut self, color: Hsla) -> Self {
        self.active = color;
        self
    }
}

/// A button's look.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ButtonVariant {
    #[default]
    Default,
    Primary,
    Secondary,
    Danger,
    Info,
    Success,
    Warning,
    Ghost,
    Link,
    Text,
    Custom(ButtonCustomVariant),
}

impl ButtonVariant {
    #[must_use]
    pub fn is_link(&self) -> bool {
        matches!(self, Self::Link)
    }

    #[must_use]
    pub fn is_text(&self) -> bool {
        matches!(self, Self::Text)
    }

    #[must_use]
    pub fn is_ghost(&self) -> bool {
        matches!(self, Self::Ghost)
    }

    fn no_padding(self) -> bool {
        self.is_link() || self.is_text()
    }
}

/// Picks a button's look.
pub trait ButtonVariants: Sized {
    #[must_use]
    fn with_variant(self, variant: ButtonVariant) -> Self;

    /// Filled with the accent.
    #[must_use]
    fn primary(self) -> Self {
        self.with_variant(ButtonVariant::Primary)
    }

    #[must_use]
    fn secondary(self) -> Self {
        self.with_variant(ButtonVariant::Secondary)
    }

    #[must_use]
    fn danger(self) -> Self {
        self.with_variant(ButtonVariant::Danger)
    }

    #[must_use]
    fn warning(self) -> Self {
        self.with_variant(ButtonVariant::Warning)
    }

    #[must_use]
    fn success(self) -> Self {
        self.with_variant(ButtonVariant::Success)
    }

    #[must_use]
    fn info(self) -> Self {
        self.with_variant(ButtonVariant::Info)
    }

    /// No fill until the pointer is over it.
    #[must_use]
    fn ghost(self) -> Self {
        self.with_variant(ButtonVariant::Ghost)
    }

    /// Underlined, in the link color.
    #[must_use]
    fn link(self) -> Self {
        self.with_variant(ButtonVariant::Link)
    }

    /// No padding, like the text around it.
    #[must_use]
    fn text(self) -> Self {
        self.with_variant(ButtonVariant::Text)
    }

    /// In colors of its own.
    #[must_use]
    fn custom(self, style: ButtonCustomVariant) -> Self {
        self.with_variant(ButtonVariant::Custom(style))
    }
}

/// What a button shows before its label: an icon, or a spinner.
#[derive(Debug, IntoElement)]
pub enum ButtonIcon {
    Icon(Box<Icon>),
    Spinner(Spinner),
}

impl From<Icon> for ButtonIcon {
    fn from(icon: Icon) -> Self {
        Self::Icon(Box::new(icon))
    }
}

impl From<Spinner> for ButtonIcon {
    fn from(spinner: Spinner) -> Self {
        Self::Spinner(spinner)
    }
}

impl ButtonIcon {
    fn sized(self, size: Size) -> AnyElement {
        match self {
            Self::Icon(icon) => {
                let icon = match size {
                    Size::Size(px) => icon.size(px),
                    Size::XSmall => icon.size_3(),
                    Size::Small => icon.size_3p5(),
                    Size::Medium => icon.size_4(),
                    Size::Large => icon.size_6(),
                };
                icon.flex_none().into_any_element()
            }
            Self::Spinner(spinner) => spinner.with_size(size).into_any_element(),
        }
    }
}

impl RenderOnce for ButtonIcon {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.sized(Size::Medium)
    }
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// An action whose key a tooltip shows, and the key context to look it up in.
pub type TooltipAction = (Rc<Box<dyn Action>>, Option<SharedString>);
type HoverHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A button.
#[derive(IntoElement)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate state the caller sets: disabled, selected, open, loading"
)]
pub struct Button {
    id: ElementId,
    base: gpui::Stateful<gpui::Div>,
    icon: Option<ButtonIcon>,
    label: Option<SharedString>,
    /// The announced name, when the visible content is not it.
    accessibility_label: Option<SharedString>,
    children: Vec<AnyElement>,
    disabled: bool,
    selected: bool,
    /// Held by the popover, menu or dropdown this button opens, while it is open.
    open: bool,
    toggled: Option<bool>,
    expanded: Option<bool>,
    aria_selected: Option<bool>,
    role: Option<Role>,
    variant: ButtonVariant,
    rounded: ButtonRounded,
    outline: bool,
    dropdown_caret: bool,
    active_style: Option<StyleRefinement>,
    size: Size,
    compact: bool,
    tooltip: Option<SharedString>,
    tooltip_action: Option<TooltipAction>,
    on_click: Option<ClickHandler>,
    on_hover: Option<HoverHandler>,
    loading: bool,
    focus_ring_enabled: bool,
    focus_handle: Option<FocusHandle>,
    tab_index: isize,
    tab_stop: bool,
}

impl std::fmt::Debug for Button {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Button")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("variant", &self.variant)
            .finish_non_exhaustive()
    }
}

impl From<Button> for AnyElement {
    fn from(button: Button) -> Self {
        button.into_any_element()
    }
}

impl Button {
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            icon: None,
            label: None,
            accessibility_label: None,
            children: Vec::new(),
            disabled: false,
            selected: false,
            open: false,
            toggled: None,
            expanded: None,
            aria_selected: None,
            role: None,
            variant: ButtonVariant::default(),
            rounded: ButtonRounded::Medium,
            outline: false,
            dropdown_caret: false,
            active_style: None,
            size: Size::Medium,
            compact: false,
            tooltip: None,
            tooltip_action: None,
            on_click: None,
            on_hover: None,
            loading: false,
            focus_ring_enabled: true,
            focus_handle: None,
            tab_index: 0,
            tab_stop: true,
        }
    }

    /// The accessibility role; a button's, or a link's for [`ButtonVariants::link`], by default.
    #[must_use]
    pub fn role(mut self, role: impl Into<Option<Role>>) -> Self {
        self.role = role.into();
        self
    }

    /// Draws the button with a border and a faint fill of its look's color.
    #[must_use]
    pub fn outline(mut self) -> Self {
        self.outline = true;
        self
    }

    /// How round the corners are.
    #[must_use]
    pub fn rounded(mut self, rounded: impl Into<ButtonRounded>) -> Self {
        self.rounded = rounded.into();
        self
    }

    /// The label. A button without one, or children, shows only its icon.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The name a screen reader announces, when the visible content is not it.
    ///
    /// By default it is the label, or for an icon-only button its tooltip.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// The icon before the label.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<ButtonIcon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// The tooltip, shown below the button after the pointer rests on it.
    #[must_use]
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// The tooltip, with the key that runs `action` beside it.
    #[must_use]
    pub fn tooltip_with_action(
        mut self,
        tooltip: impl Into<SharedString>,
        action: &dyn Action,
        context: Option<&str>,
    ) -> Self {
        self.tooltip = Some(tooltip.into());
        self.tooltip_action = Some((
            Rc::new(action.boxed_clone()),
            context.map(|c| SharedString::from(c.to_owned())),
        ));
        self
    }

    /// Shows a spinner in place of the icon and ignores clicks.
    #[must_use]
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Less padding.
    #[must_use]
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Runs `handler` on a click, or Enter or Space while the button has focus.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Runs `handler` when the pointer enters (`true`) or leaves (`false`) the button.
    #[must_use]
    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(handler));
        self
    }

    /// Uses a caller-owned focus handle, so the app can focus the button and return focus to it.
    #[must_use]
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// Tells assistive technology whether what the button discloses is expanded.
    #[must_use]
    pub fn aria_expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Tells assistive technology whether the button is the selected item of a set.
    #[must_use]
    pub fn aria_selected(mut self, selected: bool) -> Self {
        self.aria_selected = Some(selected);
        self
    }

    /// The button's place in Tab order; 0 by default.
    #[must_use]
    pub fn tab_index(mut self, tab_index: isize) -> Self {
        self.tab_index = tab_index;
        self
    }

    /// Whether Tab stops on the button; it does by default.
    #[must_use]
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Extra style while the button is pressed, over its look's pressed colors.
    #[must_use]
    pub fn active(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.active_style = Some(f(StyleRefinement::default()));
        self
    }

    /// Shows a caret at the end, for a button that opens a menu.
    #[must_use]
    pub fn dropdown_caret(mut self, dropdown_caret: bool) -> Self {
        self.dropdown_caret = dropdown_caret;
        self
    }

    /// Tells assistive technology the button is a toggle, `toggled` on or off. Only the
    /// announcement: use `selected` for the look.
    #[must_use]
    pub fn toggled(mut self, toggled: bool) -> Self {
        self.toggled = Some(toggled);
        self
    }

    fn interactive(&self) -> bool {
        !(self.disabled || self.loading)
    }

    /// The name announced, and the description, from the explicit name, the label and the
    /// tooltip: an icon-only button is named by its tooltip.
    fn announced(&self) -> (Option<SharedString>, Option<SharedString>) {
        match self
            .accessibility_label
            .clone()
            .or_else(|| self.label.clone())
        {
            Some(label) => (Some(label), self.tooltip.clone()),
            None => (self.tooltip.clone(), None),
        }
    }
}

impl Disableable for Button {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl FocusableExt for Button {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.focus_ring_enabled = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.focus_ring_enabled
    }
}

impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl crate::overlay::PopoverTrigger for Button {
    fn popover_open(mut self, open: bool) -> Self {
        self.open = self.open || open;
        self
    }
}

impl crate::menu::DropdownMenu for Button {
    fn menu_open(mut self, open: bool) -> Self {
        self.open = self.open || open;
        self
    }
}

impl Sizable for Button {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl ButtonVariants for Button {
    fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl RenderOnce for Button {
    #[expect(
        clippy::too_many_lines,
        reason = "one button's layout, states, accessibility and input, in the order they apply"
    )]
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *theme(cx);
        let variant = self.variant;
        let outline = self.outline;
        let interactive = self.interactive();
        let disabled = self.disabled;
        let selected = self.selected || self.open;
        let loading = self.loading;
        let normal = Look::normal(variant, outline, &t);
        let hovered = Look::hovered(variant, outline, &t);
        let pressed = Look::pressed(variant, outline, &t);
        let picked = Look::selected(variant, outline, &t);
        let faded = Look::disabled(variant, outline, &t);
        let icon_size = match self.size {
            Size::Size(v) => Size::Size(v * 0.75),
            size => size,
        };
        let has_content = self.icon.is_some() || self.label.is_some() || !self.children.is_empty();
        let icon_only = self.label.is_none() && self.children.is_empty();
        let (accessibility_label, description) = self.announced();

        let focus_handle = self.focus_handle.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let focus_visible = quilt_seam::is_focus_visible(&focus_handle, window);
        let tooltip = self.tooltip.clone().map(|text| {
            let action = self.tooltip_action.clone();
            let content: TooltipContent =
                Rc::new(move |window, cx| tooltip_box(text.clone(), action.clone(), window, cx));
            (TooltipState::of(&self.id, window, cx), content)
        });

        let rounding = match self.rounded {
            ButtonRounded::Small => px(radius()) * 0.5,
            ButtonRounded::Medium => px(radius()),
            ButtonRounded::Large => px(radius()) * 2.,
            ButtonRounded::Size(px) => px,
            ButtonRounded::None => Pixels::ZERO,
        };
        let instance_style = self.base.style().clone();
        let compact = self.compact;
        let size = self.size;

        let mut root = self
            .base
            // Anything that acts on a click shows the hand.
            .map(|this| {
                if interactive {
                    this.cursor_pointer()
                } else {
                    this.cursor_default()
                }
            })
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .when(!variant.no_padding(), |this| {
                if icon_only {
                    match size {
                        Size::Size(px) => this.size(px),
                        Size::XSmall => this.size_5(),
                        Size::Small => this.size_6(),
                        Size::Large | Size::Medium => this.size_8(),
                    }
                } else {
                    match size {
                        Size::Size(size) => this.px(size * 0.2),
                        Size::XSmall => this.h_5().px_1().when(compact, Styled::min_w_5),
                        Size::Small => this
                            .h_6()
                            .px_2()
                            .when(compact, |this| this.min_w_6().px_1p5()),
                        Size::Medium => this
                            .h_8()
                            .px_2p5()
                            .when(compact, |this| this.min_w_8().px_2()),
                        Size::Large => this
                            .h_8()
                            .px_3()
                            .when(compact, |this| this.min_w_8().px_2()),
                    }
                }
            })
            .rounded(rounding)
            .when(
                matches!(variant, ButtonVariant::Default) || outline,
                Styled::border_1,
            )
            .when(!disabled && !selected, |this| {
                this.border_color(normal.border)
                    .bg(normal.bg)
                    .text_color(normal.fg)
                    .when(normal.underline, Styled::text_decoration_1)
            })
            .when(
                interactive && (!selected || self.active_style.is_some()),
                |this| {
                    let caller = self.active_style.clone();
                    this.active(move |this| {
                        let this = if selected {
                            this
                        } else {
                            this.bg(pressed.bg)
                                .border_color(pressed.border)
                                .text_color(pressed.fg)
                        };
                        match &caller {
                            Some(style) => this.refine_style(style),
                            None => this,
                        }
                    })
                },
            )
            .hover(move |this| {
                // Always registered: GPUI refreshes a cached hover only while one is present.
                if !interactive || selected {
                    return this;
                }
                this.bg(hovered.bg)
                    .border_color(hovered.border)
                    .text_color(hovered.fg)
            })
            .line_height(relative(1.25))
            .refine_style(&instance_style);

        // A loading button with no icon shows the spinner where an icon would sit.
        let icon = match self.icon {
            Some(ButtonIcon::Icon(_)) if loading => Some(ButtonIcon::Spinner(Spinner::new())),
            Some(icon) => Some(icon),
            None => loading.then(|| ButtonIcon::Spinner(Spinner::new())),
        };
        // A lone icon is centered by the button itself, unless the caller aligned the button.
        let lone_icon = icon_only
            && !self.dropdown_caret
            && instance_style.align_items.is_none()
            && instance_style.justify_content.is_none();
        let (icon, content) = if lone_icon {
            (icon.map(|icon| icon.sized(icon_size)), None)
        } else {
            (None, Some(icon))
        };
        let content = content.map(|icon| {
            div()
                .flex()
                .flex_row()
                .size_full()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .items_center()
                .justify_center()
                .map(|this| match size {
                    Size::XSmall => this.text_xs(),
                    Size::Small | Size::Medium => this.text_sm(),
                    _ => this.text_base(),
                })
                .map(|this| match size {
                    Size::XSmall | Size::Small => this.gap_1(),
                    _ => this.gap_2(),
                })
                .when_some(icon, |this, icon| this.child(icon.sized(icon_size)))
                .when_some(self.label, |this, label| {
                    this.child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(label),
                    )
                })
                .children(self.children)
                .when(self.dropdown_caret, |this| {
                    this.when(has_content, Styled::justify_between).child(
                        Icon::new("icons/chevron-down.svg", None)
                            .map(|icon| match size {
                                Size::XSmall => icon.size_3(),
                                Size::Small => icon.size_3p5(),
                                _ => icon.size_4(),
                            })
                            .flex_none()
                            .text_color(normal.fg.opacity(0.75)),
                    )
                })
        });

        let corner = quilt_seam::corner_of(root.style(), window);
        let border = quilt_seam::border_width(root.style(), window);
        let on_click = self.on_click.filter(|_| interactive);
        let on_hover = self.on_hover.filter(|_| interactive);

        if let Some((state, _)) = tooltip.as_ref().filter(|(s, _)| s.read(cx).needs_place()) {
            let state = state.clone();
            root = root.relative().child(
                gpui::canvas(
                    move |bounds, _, cx| TooltipState::place(&state, bounds, cx),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            );
        }
        let overlay = tooltip
            .as_ref()
            .and_then(|(state, content)| TooltipState::overlay(state, content, window, cx));
        let tooltip_state = tooltip.map(|(state, _)| state);

        root.role(self.role.unwrap_or(if variant.is_link() {
            Role::Link
        } else {
            Role::Button
        }))
        .when(selected, |el| {
            el.bg(picked.bg)
                .border_color(picked.border)
                .text_color(picked.fg)
                .refine_style(&instance_style)
        })
        .when(disabled, |el| {
            el.bg(faded.bg)
                .text_color(faded.fg)
                .border_color(faded.border)
                .shadow_none()
                .refine_style(&instance_style)
        })
        .when_some(
            accessibility_label,
            gpui::StatefulInteractiveElement::aria_label,
        )
        .when_some(description, |el, description| {
            el.aria_description(description)
        })
        .when_some(self.toggled, |this, toggled| {
            this.aria_toggled(if toggled {
                gpui::accesskit::Toggled::True
            } else {
                gpui::accesskit::Toggled::False
            })
        })
        .when_some(
            self.expanded,
            gpui::StatefulInteractiveElement::aria_expanded,
        )
        .when_some(
            self.aria_selected,
            gpui::StatefulInteractiveElement::aria_selected,
        )
        .track_focus(&focus_handle)
        .tab_index(self.tab_index)
        .tab_stop(self.tab_stop && !disabled)
        .children(icon)
        .children(content)
        .children(overlay)
        // Fade the whole button while loading, so every look dims alike.
        .when(loading && !disabled, |this| this.opacity(0.8))
        .when(!disabled, |this| {
            let tooltip_state = tooltip_state.clone();
            this.on_any_mouse_down(move |event, window, cx| {
                // A press with any mouse button must not focus the button.
                window.prevent_default();
                if let Some(state) = &tooltip_state {
                    TooltipState::hide(state, cx);
                }
                if event.button != MouseButton::Left {
                    return;
                }
                if loading {
                    cx.stop_propagation();
                }
            })
        })
        .when(on_click.is_some() || loading, |this| {
            this.on_click(move |event, window, cx| {
                if loading {
                    cx.stop_propagation();
                }
                if let Some(on_click) = &on_click {
                    on_click(event, window, cx);
                }
            })
        })
        .when(on_hover.is_some() || tooltip_state.is_some(), |this| {
            this.on_hover(move |hovered, window, cx| {
                if let Some(state) = &tooltip_state {
                    TooltipState::hover(state, *hovered, cx);
                }
                if let Some(on_hover) = &on_hover {
                    on_hover(hovered, window, cx);
                }
            })
        })
        .when(focus_visible && self.focus_ring_enabled, |this| {
            this.border_color(border_focus())
                .child(quilt_seam::focus_ring(corner, border, border_focus()))
        })
    }
}

/// A button's colors in one state.
#[derive(Clone, Copy)]
struct Look {
    bg: Hsla,
    border: Hsla,
    fg: Hsla,
    underline: bool,
}

#[derive(Clone, Copy)]
enum Press {
    Normal,
    Hovered,
    Active,
}

/// The colors gpui-component's theme held, from Quilt's tokens.
struct Kit<'a>(&'a Theme);

impl Kit<'_> {
    fn input_background(&self) -> Hsla {
        crate::input_background(self.0.is_dark(), self.0.border_strong, self.0.bg_app)
    }

    fn success_hover(&self) -> Hsla {
        // `filter: brightness(0.92)`, as Patchwork's own success button hovers.
        Hsla {
            l: self.0.success.l * 0.92,
            ..self.0.success
        }
    }
}

const CLEAR: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0.,
};

impl Look {
    fn outline_bg(variant: ButtonVariant, press: Press, t: &Theme) -> Hsla {
        let k = Kit(t);
        match (variant, press) {
            (ButtonVariant::Default, Press::Normal) => k.input_background(),
            (ButtonVariant::Default, Press::Hovered) => t.border_strong.opacity(0.5),
            (ButtonVariant::Default, Press::Active) => t.border_strong.opacity(0.7),
            (ButtonVariant::Primary | ButtonVariant::Info, Press::Normal) => t.accent.opacity(0.1),
            (ButtonVariant::Primary | ButtonVariant::Info, Press::Hovered) => {
                t.accent_hover.opacity(0.2)
            }
            (ButtonVariant::Primary | ButtonVariant::Info, Press::Active) => {
                t.accent_hover.opacity(0.4)
            }
            (ButtonVariant::Secondary, Press::Normal) => t.bg_editor.opacity(0.1),
            (ButtonVariant::Secondary, Press::Hovered) => t.bg_hover.opacity(0.2),
            (ButtonVariant::Secondary, Press::Active) => t.bg_selected_muted.opacity(0.4),
            (ButtonVariant::Danger, Press::Normal) => t.danger.opacity(0.1),
            (ButtonVariant::Danger, Press::Hovered) => t.danger.opacity(0.2),
            (ButtonVariant::Danger, Press::Active) => t.danger.opacity(0.4),
            (ButtonVariant::Warning, Press::Normal) => t.warning.opacity(0.1),
            (ButtonVariant::Warning, Press::Hovered) => t.warning.opacity(0.2),
            (ButtonVariant::Warning, Press::Active) => t.warning.opacity(0.4),
            (ButtonVariant::Success, Press::Normal) => t.success.opacity(0.1),
            (ButtonVariant::Success, Press::Hovered) => k.success_hover().opacity(0.2),
            (ButtonVariant::Success, Press::Active) => t.success.opacity(0.4),
            (ButtonVariant::Ghost | ButtonVariant::Link | ButtonVariant::Text, _) => CLEAR,
            (ButtonVariant::Custom(colors), _) => colors.color.opacity(0.2),
        }
    }

    fn bg(variant: ButtonVariant, outline: bool, t: &Theme) -> Hsla {
        if outline {
            return Self::outline_bg(variant, Press::Normal, t);
        }
        match variant {
            ButtonVariant::Default | ButtonVariant::Secondary => t.bg_editor,
            ButtonVariant::Primary | ButtonVariant::Info => t.accent,
            ButtonVariant::Danger => t.danger,
            ButtonVariant::Warning => t.warning,
            ButtonVariant::Success => t.success,
            ButtonVariant::Ghost | ButtonVariant::Link | ButtonVariant::Text => CLEAR,
            ButtonVariant::Custom(colors) => colors.color.opacity(0.2),
        }
    }

    fn fg(variant: ButtonVariant, outline: bool, t: &Theme) -> Hsla {
        match variant {
            ButtonVariant::Default | ButtonVariant::Secondary | ButtonVariant::Ghost => t.text,
            ButtonVariant::Primary | ButtonVariant::Info if outline => t.accent,
            ButtonVariant::Danger if outline => t.danger,
            ButtonVariant::Warning if outline => t.warning,
            ButtonVariant::Success if outline => t.success,
            ButtonVariant::Primary
            | ButtonVariant::Info
            | ButtonVariant::Danger
            | ButtonVariant::Warning
            | ButtonVariant::Success => t.text_on_accent,
            ButtonVariant::Link => t.accent_text,
            ButtonVariant::Text => t.text.opacity(0.9),
            ButtonVariant::Custom(colors) => colors.foreground,
        }
    }

    fn border(variant: ButtonVariant, outline: bool, t: &Theme) -> Hsla {
        match variant {
            ButtonVariant::Default => t.border_strong,
            ButtonVariant::Secondary => t.border,
            ButtonVariant::Danger if outline => t.danger.opacity(0.4),
            ButtonVariant::Info if outline => t.accent.opacity(0.4),
            ButtonVariant::Warning if outline => t.warning.opacity(0.4),
            ButtonVariant::Success if outline => t.success.opacity(0.4),
            ButtonVariant::Danger => t.danger,
            ButtonVariant::Primary | ButtonVariant::Info => t.accent,
            ButtonVariant::Warning => t.warning,
            ButtonVariant::Success => t.success,
            ButtonVariant::Ghost | ButtonVariant::Link | ButtonVariant::Text => CLEAR,
            ButtonVariant::Custom(colors) if outline => colors.color.opacity(0.4),
            ButtonVariant::Custom(colors) => colors.color,
        }
    }

    fn normal(variant: ButtonVariant, outline: bool, t: &Theme) -> Self {
        Self {
            bg: Self::bg(variant, outline, t),
            border: Self::border(variant, outline, t),
            fg: Self::fg(variant, outline, t),
            underline: variant.is_link(),
        }
    }

    fn hovered(variant: ButtonVariant, outline: bool, t: &Theme) -> Self {
        let bg = match variant {
            ButtonVariant::Custom(colors) => colors.hover,
            ButtonVariant::Ghost if t.is_dark() => t.bg_hover.opacity(0.5),
            ButtonVariant::Ghost => t.bg_hover,
            ButtonVariant::Link | ButtonVariant::Text => CLEAR,
            _ if outline => Self::outline_bg(variant, Press::Hovered, t),
            ButtonVariant::Default | ButtonVariant::Secondary => t.bg_hover,
            ButtonVariant::Primary | ButtonVariant::Info => t.accent_hover,
            ButtonVariant::Danger => t.danger,
            ButtonVariant::Warning => t.warning,
            ButtonVariant::Success => Kit(t).success_hover(),
        };
        let fg = match variant {
            ButtonVariant::Link => t.accent_text,
            ButtonVariant::Text | ButtonVariant::Ghost => t.text,
            ButtonVariant::Custom(colors) => colors.hover_foreground.unwrap_or(colors.foreground),
            _ => Self::fg(variant, outline, t),
        };
        Self {
            bg,
            border: Self::border(variant, outline, t),
            fg,
            underline: variant.is_link(),
        }
    }

    fn pressed(variant: ButtonVariant, outline: bool, t: &Theme) -> Self {
        let bg = match variant {
            ButtonVariant::Custom(colors) => colors.active,
            ButtonVariant::Link | ButtonVariant::Text => CLEAR,
            ButtonVariant::Ghost => t.bg_hover,
            _ if outline => Self::outline_bg(variant, Press::Active, t),
            ButtonVariant::Default | ButtonVariant::Secondary => t.bg_selected_muted,
            ButtonVariant::Primary | ButtonVariant::Info => t.accent_hover,
            ButtonVariant::Danger => t.danger,
            ButtonVariant::Warning => t.warning,
            ButtonVariant::Success => t.success,
        };
        let fg = match variant {
            ButtonVariant::Link => t.accent_text,
            ButtonVariant::Text => t.text.opacity(0.7),
            ButtonVariant::Custom(colors) => colors
                .active_foreground
                .or(colors.hover_foreground)
                .unwrap_or(colors.foreground),
            _ => Self::fg(variant, outline, t),
        };
        Self {
            bg,
            border: Self::border(variant, outline, t),
            fg,
            underline: variant.is_link(),
        }
    }

    fn selected(variant: ButtonVariant, outline: bool, t: &Theme) -> Self {
        if outline {
            return Self {
                fg: Self::fg(variant, outline, t),
                ..Self::pressed(variant, outline, t)
            };
        }
        let bg = match variant {
            ButtonVariant::Ghost => t.bg_hover,
            ButtonVariant::Default | ButtonVariant::Secondary => t.bg_selected_muted,
            ButtonVariant::Primary | ButtonVariant::Info => t.accent_hover,
            ButtonVariant::Danger => t.danger,
            ButtonVariant::Warning => t.warning,
            ButtonVariant::Success => t.success,
            ButtonVariant::Link | ButtonVariant::Text => CLEAR,
            ButtonVariant::Custom(colors) => colors.active,
        };
        let fg = match variant {
            ButtonVariant::Link => t.accent_text,
            ButtonVariant::Text => t.text.opacity(0.7),
            ButtonVariant::Custom(colors) => colors
                .active_foreground
                .or(colors.hover_foreground)
                .unwrap_or(colors.foreground),
            _ => Self::fg(variant, false, t),
        };
        Self {
            bg,
            border: Self::border(variant, outline, t),
            fg,
            underline: variant.is_link(),
        }
    }

    fn disabled(variant: ButtonVariant, outline: bool, t: &Theme) -> Self {
        let fg = t.text_muted.opacity(0.5);
        let (bg, border) = if outline {
            (
                Self::outline_bg(variant, Press::Normal, t).opacity(0.5),
                Self::border(variant, true, t).opacity(0.5),
            )
        } else {
            match variant {
                ButtonVariant::Default => (
                    Kit(t).input_background().opacity(0.5),
                    t.border_strong.opacity(0.5),
                ),
                ButtonVariant::Link | ButtonVariant::Ghost | ButtonVariant::Text => (CLEAR, CLEAR),
                ButtonVariant::Primary | ButtonVariant::Info => {
                    (t.accent.opacity(0.15), t.accent.opacity(0.15))
                }
                ButtonVariant::Danger => (t.danger.opacity(0.15), t.danger.opacity(0.15)),
                ButtonVariant::Warning => (t.warning.opacity(0.15), t.warning.opacity(0.15)),
                ButtonVariant::Success => (t.success.opacity(0.15), t.success.opacity(0.15)),
                ButtonVariant::Secondary => (t.bg_editor, t.bg_editor),
                ButtonVariant::Custom(colors) => {
                    (colors.color.opacity(0.15), colors.color.opacity(0.15))
                }
            }
        };
        Self {
            bg,
            border,
            fg,
            underline: variant.is_link(),
        }
    }
}
