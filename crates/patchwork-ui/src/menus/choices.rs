//! The rows of the chat's menus as plain values, poured into gpui-kit's `PopupMenu`.
//!
//! They are built where the composer's state is in hand, compared to tell when a menu needs
//! making again, and filled into the kit menu once it opens.

// Rust guideline compliant 2026-11-28

use std::rc::Rc;

use gpui::component::menu::{PopupMenu, PopupMenuItem};
use gpui::component::{ActiveTheme as _, h_flex};
use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};
use crate::icons::IconName;

/// What a row does when picked.
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// How a row draws in place of its label, for rows with more than one line or a hint.
type Body = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// One row of a composer menu: a pick, or a submenu of more rows.
#[derive(Clone)]
pub struct Choice {
    pub label: SharedString,
    detail: Option<SharedString>,
    icon: Option<IconName>,
    checked: bool,
    disabled: bool,
    /// A line goes above it.
    pub separated: bool,
    /// A small label goes above it, below the line, naming the rows it starts.
    heading: Option<SharedString>,
    pub submenu: Option<Vec<Choice>>,
    body: Option<Body>,
    run: Option<Run>,
}

impl Choice {
    /// A row that runs `run` when picked.
    pub fn new(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            detail: None,
            icon: None,
            checked: false,
            disabled: false,
            separated: false,
            heading: None,
            submenu: None,
            body: None,
            run: Some(Rc::new(run)),
        }
    }

    /// A row that opens `items` beside it.
    pub fn submenu(label: impl Into<SharedString>, items: Vec<Choice>) -> Self {
        Self {
            submenu: Some(items),
            run: None,
            ..Self::new(label, |_, _| {})
        }
    }

    /// Marks the row as the current one of several.
    #[must_use]
    pub fn radio(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Shows the row but leaves it unpickable while `disabled`.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Puts a line above the row.
    #[must_use]
    pub fn separated(mut self) -> Self {
        self.separated = true;
        self
    }

    /// Short muted text beside the label.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A small label above the row naming the rows it starts.
    #[must_use]
    pub fn heading(mut self, heading: impl Into<SharedString>) -> Self {
        self.heading = Some(heading.into());
        self
    }

    /// Draws the row with `body` in place of its label.
    #[must_use]
    pub fn body(mut self, body: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> Self {
        self.body = Some(Rc::new(body));
        self
    }
}

impl std::fmt::Debug for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Choice")
            .field("label", &self.label)
            .field("separated", &self.separated)
            .field("submenu", &self.submenu)
            .finish_non_exhaustive()
    }
}

/// Fills `menu` with `items`, each submenu a kit menu of its own.
pub fn fill(
    menu: PopupMenu,
    items: &[Choice],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    items.iter().fold(menu, |menu, item| {
        let menu = if item.separated {
            menu.separator()
        } else {
            menu
        };
        let menu = match &item.heading {
            Some(heading) => menu.label(heading.clone()),
            None => menu,
        };
        if let Some(rows) = &item.submenu {
            let rows = rows.clone();
            let label = match &item.detail {
                Some(detail) => SharedString::from(format!("{} · {detail}", item.label)),
                None => item.label.clone(),
            };
            let icon = item
                .icon
                .or(item.checked.then_some(IconName::Check))
                .map(Into::into);
            return menu.submenu_with_icon(icon, label, window, cx, move |m, window, cx| {
                fill(m.min_w(px(180.)), &rows, window, cx)
            });
        }
        let row = match (&item.body, &item.detail) {
            (Some(body), _) => {
                let body = Rc::clone(body);
                PopupMenuItem::element(move |window, cx| body(window, cx))
            }
            (None, Some(detail)) => {
                let (label, detail) = (item.label.clone(), detail.clone());
                PopupMenuItem::element(move |_, cx| {
                    h_flex().gap_2().child(label.clone()).child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(detail.clone()),
                    )
                })
            }
            (None, None) => PopupMenuItem::new(item.label.clone()),
        };
        let run = item.run.clone();
        menu.item(
            row.when_some(item.icon, PopupMenuItem::icon)
                .checked(item.checked)
                .disabled(item.disabled)
                .when_some(run, |row, run| {
                    row.on_click(move |_, window, cx| run(window, cx))
                }),
        )
    })
}

/// The rows' names, and their submenus' in brackets, to tell when a menu's rows have changed.
#[must_use]
pub fn shape(items: &[Choice]) -> String {
    items
        .iter()
        .map(|item| match &item.submenu {
            Some(sub) => format!("{}[{}]", item.label, shape(sub)),
            None => item.label.to_string(),
        })
        .collect::<Vec<_>>()
        .join("|")
}

#[cfg(test)]
mod tests {
    use super::{Choice, shape};

    #[test]
    fn shape_names_rows_and_their_submenus() {
        let items = [
            Choice::new("Copy", |_, _| {}),
            Choice::submenu("Open", vec![Choice::new("Terminal", |_, _| {})]),
            Choice::new("Disconnect", |_, _| {}).disabled(true),
        ];
        assert_eq!(shape(&items), "Copy|Open[Terminal]|Disconnect");
    }
}
