//! A description list: labelled values laid out in rows of columns, with the label beside its
//! value or above it, bordered as a table or set apart by gaps.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{AnyElement, App, Axis, DefiniteLength, SharedString, Window, div, prelude::*, px, relative};
use quilt_swatch::{radius, theme};

use crate::{Sizable, Size, h_flex, v_flex};

/// The label or the value of a [`DescriptionItem`].
#[derive(IntoElement)]
pub enum DescriptionText {
    /// Plain text.
    String(SharedString),
    /// Any element.
    AnyElement(AnyElement),
}

impl std::fmt::Debug for DescriptionText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::String(text) => f.debug_tuple("String").field(text).finish(),
            Self::AnyElement(_) => f.write_str("AnyElement(..)"),
        }
    }
}

impl From<&str> for DescriptionText {
    fn from(text: &str) -> Self {
        Self::String(SharedString::from(text.to_owned()))
    }
}

impl From<String> for DescriptionText {
    fn from(text: String) -> Self {
        Self::String(SharedString::from(text))
    }
}

impl From<SharedString> for DescriptionText {
    fn from(text: SharedString) -> Self {
        Self::String(text)
    }
}

impl From<AnyElement> for DescriptionText {
    fn from(element: AnyElement) -> Self {
        Self::AnyElement(element)
    }
}

impl RenderOnce for DescriptionText {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        match self {
            Self::String(text) => div().child(text).into_any_element(),
            Self::AnyElement(element) => element,
        }
    }
}

/// One entry of a [`DescriptionList`]: a labelled value, or a band separating rows.
#[derive(Debug)]
pub enum DescriptionItem {
    /// A label and its value, spanning `span` columns.
    Item {
        label: DescriptionText,
        value: DescriptionText,
        span: usize,
    },
    /// A thin band between rows.
    Separator,
}

impl DescriptionItem {
    /// An item labelled `label`, with an empty value, one column wide.
    #[must_use]
    pub fn new(label: impl Into<DescriptionText>) -> Self {
        Self::Item {
            label: label.into(),
            value: "".into(),
            span: 1,
        }
    }

    /// Sets the item's value; a separator stays as it is.
    #[must_use]
    pub fn value(mut self, value: impl Into<DescriptionText>) -> Self {
        if let Self::Item { value: own, .. } = &mut self {
            *own = value.into();
        }
        self
    }

    /// Sets how many columns the item spans; a separator stays as it is.
    #[must_use]
    pub fn span(mut self, span: usize) -> Self {
        if let Self::Item { span: own, .. } = &mut self {
            *own = span;
        }
        self
    }

    fn item_span(&self) -> Option<usize> {
        match self {
            Self::Item { span, .. } => Some(*span),
            Self::Separator => None,
        }
    }
}

/// A list of labelled values in rows of [`columns`](Self::columns).
///
/// Horizontal (the default) puts each label beside its value; vertical puts it above. Bordered
/// (the default) draws the list as a table with shaded labels.
#[derive(Debug, IntoElement)]
pub struct DescriptionList {
    items: Vec<DescriptionItem>,
    size: Size,
    layout: Axis,
    label_width: DefiniteLength,
    bordered: bool,
    columns: usize,
}

impl Default for DescriptionList {
    fn default() -> Self {
        Self::new()
    }
}

impl DescriptionList {
    /// An empty, bordered, horizontal list of three columns with 120 px labels.
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            size: Size::default(),
            layout: Axis::Horizontal,
            label_width: px(120.).into(),
            bordered: true,
            columns: 3,
        }
    }

    /// An empty list with labels above their values.
    #[must_use]
    pub fn vertical() -> Self {
        Self::new().layout(Axis::Vertical)
    }

    /// An empty list with labels beside their values, the default.
    #[must_use]
    pub fn horizontal() -> Self {
        Self::new().layout(Axis::Horizontal)
    }

    /// The width of each label in a horizontal list; 120 px by default.
    #[must_use]
    pub fn label_width(mut self, label_width: impl Into<DefiniteLength>) -> Self {
        self.label_width = label_width.into();
        self
    }

    /// Whether labels sit beside (horizontal) or above (vertical) their values.
    #[must_use]
    pub fn layout(mut self, layout: Axis) -> Self {
        self.layout = layout;
        self
    }

    /// Draws the list as a bordered table; on by default.
    #[must_use]
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    /// The number of columns, from 1 to 10; 3 by default.
    #[must_use]
    pub fn columns(mut self, columns: usize) -> Self {
        self.columns = columns.clamp(1, 10);
        self
    }

    /// Adds an item labelled `label` showing `value`, spanning `span` columns.
    #[must_use]
    pub fn item(
        mut self,
        label: impl Into<DescriptionText>,
        value: impl Into<DescriptionText>,
        span: usize,
    ) -> Self {
        self.items.push(DescriptionItem::Item {
            label: label.into(),
            value: value.into(),
            span,
        });
        self
    }

    /// Adds an item.
    #[must_use]
    pub fn child(mut self, child: impl Into<DescriptionItem>) -> Self {
        self.items.push(child.into());
        self
    }

    /// Adds items.
    #[must_use]
    pub fn children(
        mut self,
        children: impl IntoIterator<Item = impl Into<DescriptionItem>>,
    ) -> Self {
        self.items.extend(children.into_iter().map(Into::into));
        self
    }

    /// Adds a band between rows.
    #[must_use]
    pub fn separator(mut self) -> Self {
        self.items.push(DescriptionItem::Separator);
        self
    }

    /// Breaks `items` into rows of at most `columns` columns. A span wider than a row is cut to
    /// the row, and a separator fills one.
    fn group_item_rows(items: Vec<DescriptionItem>, columns: usize) -> Vec<Vec<DescriptionItem>> {
        let mut rows: Vec<Vec<DescriptionItem>> = Vec::new();
        let mut current_span = 0;
        for mut item in items {
            let span = item.item_span().unwrap_or(columns).min(columns);
            // Rendering reads the span back from the item, so the cut is kept on it.
            if let DescriptionItem::Item { span: own, .. } = &mut item {
                *own = span;
            }
            if rows.is_empty() || current_span + span > columns {
                rows.push(Vec::new());
                current_span = 0;
            }
            if let Some(row) = rows.last_mut() {
                row.push(item);
            }
            current_span += span;
        }
        rows
    }
}

impl Sizable for DescriptionList {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for DescriptionList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let horizontal = self.layout == Axis::Horizontal;
        let bordered = self.bordered;
        let columns = self.columns;
        let base_gap = match self.size {
            Size::XSmall | Size::Small => px(2.),
            Size::Large => px(8.),
            Size::Medium | Size::Size(_) => px(4.),
        };
        let (padding_x, padding_y) = if bordered {
            match self.size {
                Size::XSmall | Size::Small => (px(4.), px(2.)),
                Size::Large => (px(12.), px(6.)),
                Size::Medium | Size::Size(_) => (px(8.), px(4.)),
            }
        } else {
            (px(0.), px(0.))
        };
        let label_width = horizontal.then_some(self.label_width);
        let gap = if bordered { px(0.) } else { base_gap };

        let rows = Self::group_item_rows(self.items, columns);
        let rows_len = rows.len();

        v_flex()
            .gap(gap)
            .overflow_hidden()
            .when(bordered, |this| {
                this.rounded(px(radius())).border_1().border_color(t.border)
            })
            .children(rows.into_iter().enumerate().map(|(ix, items)| {
                let is_last = ix + 1 == rows_len;
                h_flex()
                    .when(bordered && !is_last, |this| {
                        this.border_b_1().border_color(t.border)
                    })
                    .children(items.into_iter().enumerate().map(|(item_ix, item)| {
                        let is_first_col = item_ix == 0;
                        match item {
                            DescriptionItem::Item { label, value, span } => {
                                let cell = if horizontal {
                                    div().flex().flex_row().h_full()
                                } else {
                                    v_flex()
                                };
                                #[expect(
                                    clippy::cast_precision_loss,
                                    reason = "span and columns are at most 10"
                                )]
                                let basis = relative(span as f32 / columns as f32);
                                cell.flex_1()
                                    .flex_basis(basis)
                                    .overflow_x_hidden()
                                    .child(
                                        div()
                                            .when(horizontal, Styled::h_full)
                                            .text_color(t.text_muted)
                                            .text_sm()
                                            .px(padding_x)
                                            .py(padding_y)
                                            .when(bordered, |this| {
                                                this.when(horizontal, |this| {
                                                    this.border_r_1()
                                                        .when(!is_first_col, Styled::border_l_1)
                                                })
                                                .when(!horizontal, Styled::border_b_1)
                                                .border_color(t.border)
                                                .bg(t.bg_panel)
                                            })
                                            .when_some(label_width, |this, width| {
                                                this.w(width).flex_shrink_0()
                                            })
                                            .child(label),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .px(padding_x)
                                            .py(padding_y)
                                            .overflow_hidden()
                                            .child(value),
                                    )
                                    .into_any_element()
                            }
                            DescriptionItem::Separator => div()
                                .h_2()
                                .w_full()
                                .when(bordered, |this| this.bg(t.bg_panel))
                                .into_any_element(),
                        }
                    }))
            }))
    }
}
