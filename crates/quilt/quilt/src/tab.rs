//! Scrollable tabs with fixed controls at either end.
use std::rc::Rc;
use gpui::{
    AnyElement, App, Div, ElementId, Pixels, Role, ScrollHandle, Stateful, StyleRefinement, Window,
    div, prelude::*, px,
};
use quilt_swatch::{radius, theme};
use crate::{Sizable, Size};

pub type Tab = Stateful<Div>;
type Pick = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

pub fn tab(id: impl Into<ElementId>) -> Tab {
    div()
        .id(id)
        .role(Role::Tab)
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .h_full()
        .flex_none()
        .cursor_pointer()
}

#[derive(Default, Clone, Copy)]
enum Appearance {
    #[default]
    Strip,
    Outline,
    Segmented,
    /// Each tab a rounded rectangle of its own, set apart from the content below.
    Cards,
}

#[derive(Clone, Copy)]
enum TabWidth {
    Max(Pixels),
    Fixed(Pixels),
}

#[derive(IntoElement)]
pub struct TabBar {
    id: ElementId,
    style: StyleRefinement,
    tabs: Vec<Tab>,
    selected: Option<usize>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    tab_width: Option<TabWidth>,
    pick: Option<Pick>,
    appearance: Appearance,
    size: Size,
}

impl Styled for TabBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl Sizable for TabBar {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}
impl TabBar {
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            tabs: Vec::new(),
            selected: None,
            prefix: None,
            suffix: None,
            tab_width: None,
            pick: None,
            appearance: Appearance::Strip,
            size: Size::Medium,
        }
    }
    #[must_use]
    pub fn children(mut self, tabs: impl IntoIterator<Item = Tab>) -> Self {
        self.tabs.extend(tabs);
        self
    }
    #[must_use]
    pub fn selected_index(mut self, index: usize) -> Self {
        self.selected = Some(index);
        self
    }
    #[must_use]
    pub fn max_width(mut self, width: Pixels) -> Self {
        self.tab_width = Some(TabWidth::Max(width));
        self
    }
    /// Sets a fixed width for every tab in the bar.
    #[must_use]
    pub fn tab_width(mut self, width: Pixels) -> Self {
        self.tab_width = Some(TabWidth::Fixed(width));
        self
    }
    #[must_use]
    pub fn prefix(mut self, element: impl IntoElement) -> Self {
        self.prefix = Some(element.into_any_element());
        self
    }
    #[must_use]
    pub fn suffix(mut self, element: impl IntoElement) -> Self {
        self.suffix = Some(element.into_any_element());
        self
    }
    #[must_use]
    pub fn outline(mut self) -> Self {
        self.appearance = Appearance::Outline;
        self
    }
    /// Draws each tab as a rounded rectangle of its own, inset in the bar with a gap between
    /// tabs, instead of a strip whose shown tab runs into the content below.
    #[must_use]
    pub fn cards(mut self) -> Self {
        self.appearance = Appearance::Cards;
        self
    }
    #[must_use]
    pub fn segmented(mut self) -> Self {
        self.appearance = Appearance::Segmented;
        self
    }
    #[must_use]
    pub fn on_click(mut self, pick: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.pick = Some(Rc::new(pick));
        self
    }
}

impl RenderOnce for TabBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| (ScrollHandle::new(), None));
        let handle = state.update(cx, |(handle, last), _| {
            if *last != self.selected {
                if let Some(i) = self.selected {
                    handle.scroll_to_item(i);
                }
                *last = self.selected;
            }
            handle.clone()
        });
        let t = *theme(cx);
        let height = match self.size {
            Size::Small => px(28.),
            Size::XSmall => px(24.),
            Size::Medium => px(32.),
            Size::Large => px(36.),
            Size::Size(h) => h,
        };
        let tabs = self.tabs.into_iter().enumerate().map(|(i, tab)| {
            let active = self.selected == Some(i);
            tab.aria_selected(active)
                .tab_index(0)
                .tab_stop(active || (self.selected.is_none() && i == 0))
                .text_sm()
                .text_color(if active { t.text } else { t.text_muted })
                // A card may draw past its edge, into the gap beside it; its title clips itself.
                .when_some(self.tab_width, |tab, width| {
                    let tab = match width {
                        TabWidth::Max(width) => tab.max_w(width),
                        TabWidth::Fixed(width) => tab.w(width),
                    };
                    tab.when(!matches!(self.appearance, Appearance::Cards), |tab| {
                        tab.overflow_hidden()
                    })
                })
                // A tab at rest is bare text; the pointer gives it a faint surface.
                .when(!active, |tab| {
                    tab.hover(|s| s.bg(t.bg_hover).text_color(t.text))
                })
                .map(|tab| match self.appearance {
                    Appearance::Strip => tab.when(active, |tab| {
                        tab.bg(t.bg_editor).border_b_2().border_color(t.accent)
                    }),
                    Appearance::Outline => tab
                        .rounded(px(radius()))
                        .border_1()
                        .border_color(if active { t.accent } else { t.border })
                        .when(active, |tab| tab.bg(t.bg_accent_soft)),
                    Appearance::Segmented => tab
                        .rounded(px(radius()))
                        .when(active, |tab| tab.bg(t.bg_editor)),
                    Appearance::Cards => {
                        // Only the shown tab is a card: a solid surface a clear step off the
                        // app's, under its title at full strength. The rest are bare titles in
                        // the muted text, so the bar stays dark and its one card stands out.
                        tab.h(height - px(16.))
                            .rounded(px(radius()))
                            .when(active, |tab| tab.bg(t.bg_app.blend(t.text.opacity(0.12))))
                    }
                })
                .when_some(self.pick.as_ref(), |tab, pick| {
                    let pick = Rc::clone(pick);
                    tab.on_click(move |_, window, cx| pick(&i, window, cx))
                })
        });
        let mut row = div()
            .id(self.id)
            .flex()
            .items_center()
            .min_w_0()
            .h(height)
            .when(matches!(self.appearance, Appearance::Segmented), |row| {
                row.bg(t.bg_hover).rounded(px(radius())).p_0p5()
            })
            .children(self.prefix)
            .child(
                div()
                    .id("tabs")
                    .role(Role::TabList)
                    .h_full()
                    .flex()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(&handle)
                    .when(
                        matches!(self.appearance, Appearance::Strip),
                        gpui::Styled::flex_1,
                    )
                    .when(matches!(self.appearance, Appearance::Cards), |row| {
                        row.flex_1().items_center().gap_2().px_2()
                    })
                    .when(matches!(self.appearance, Appearance::Outline), |row| {
                        row.gap_1()
                    })
                    .children(tabs),
            )
            .children(self.suffix);
        row.style().refine(&self.style);
        row
    }
}

impl std::fmt::Debug for TabBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TabBar")
            .field("id", &self.id)
            .field("selected", &self.selected)
            .field("count", &self.tabs.len())
            .finish_non_exhaustive()
    }
}
