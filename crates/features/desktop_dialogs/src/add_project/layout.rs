//! The dialog drawn: the path field over the list of folders.

// Rust guideline compliant 2026-11-28

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::h_flex;
use gpui::component::list::ListItem;
use patchwork_design_icons::Spinner;
use super::folder_browser::AddProject;
use gpui::{FocusHandle, Focusable, FontWeight, Role, SharedString, Window, div, point, prelude::*, px};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, font_mono, fs_md, fs_sm, fs_xs, radius, theme};

use patchwork_design_icons::icon;
use gpui::component::input::{Input, MoveDown, MoveUp};

impl Focusable for AddProject {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AddProject {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        if let Some(text) = self.next_text.take() {
            self.field.update(cx, |f, cx| f.set_value(text, window, cx));
        }
        if std::mem::take(&mut self.refocus) {
            if self.browsing {
                window.focus(&self.field.read(cx).focus_handle(cx), cx);
            } else {
                window.focus(&self.focus, cx);
            }
        }
        let hosts: Vec<(String, Option<String>)> = self
            .machines
            .iter()
            .flatten()
            .filter(|m| !m.local)
            .map(|m| (m.name.clone(), m.hostname.clone()))
            .collect();
        let local_name = self
            .machines
            .iter()
            .flatten()
            .find(|m| m.local)
            .map_or_else(|| "This computer".to_string(), |m| m.name.clone());
        // A row of the machine or folder list: gpui-kit's list item with the icon and name laid out
        // across it.
        let row = |id: SharedString| {
            ListItem::new(id)
                .flex_none()
                .h_9()
                .w_full()
                .rounded(px(radius()))
                .text_size(px(fs_md()))
                .text_color(t.text)
        };
        let line = || h_flex().w_full().min_w_0().items_center().gap_3();
        let viewport = window.viewport_size();
        let error = self.error.clone().map(|e| {
            div()
                .id("add-project-error")
                .role(Role::Alert)
                .border_t_1()
                .border_color(t.border)
                .px_5()
                .py_2()
                .text_size(px(fs_sm()))
                .text_color(t.danger)
                .child(e)
        });

        let body = if self.browsing {
            let follow = std::mem::take(&mut self.follow);
            let query = self.query(cx);
            let visible = self.visible(cx);
            let active = self.index.min(visible.len().saturating_sub(1));
            if follow {
                if active == 0 {
                    self.list_scroll.set_offset(point(px(0.), px(0.)));
                } else {
                    self.list_scroll.scroll_to_item(active);
                }
            }
            let empty = (!self.loading && visible.is_empty())
                .then(|| empty_state(empty_copy(query.as_deref()), &t));
            let rows: Vec<_> = visible
                .iter()
                .enumerate()
                .map(|(i, entry)| {
                    let path = entry.path.clone();
                    let is_active = i == active;
                    row(SharedString::from(format!("folder-{}", entry.name)))
                        .role(Role::ListBoxOption)
                        .accessibility_label(SharedString::from(entry.name.clone()))
                        .aria_selected(is_active)
                        .selected(is_active)
                        .child(
                            line()
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(t.text_muted)
                                        .child(icon(IconName::Folder, 16.)),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "folder-name-{}",
                                            entry.name
                                        )))
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .tooltip({
                                            let full: SharedString = entry.path.clone().into();
                                            move |window, cx| {
                                                gpui::component::tooltip::Tooltip::new(full.clone())
                                                    .build(window, cx)
                                            }
                                        })
                                        .child(entry.name.clone()),
                                ),
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.browse(Some(path.clone()), cx)),
                        )
                })
                .collect();
            let parent = self.listing.as_ref().and_then(|l| l.parent.clone());
            let disabled = self.listing.is_none() || self.loading || self.adding;
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .h(px(56.))
                        .items_center()
                        .gap_1()
                        .pl_3()
                        .pr_5()
                        .border_b_1()
                        .border_color(t.border)
                        .when(!hosts.is_empty(), |bar| {
                            bar.child(
                                patchwork_design_theme::button("add-project-back")
                                    .ghost()
                                    .small()
                                    .icon(IconName::CaretLeft)
                                    .accessibility_label("Back to machines")
                                    .tooltip("Back to machines")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.show_machines(false, cx)),
                                    ),
                            )
                        })
                        .child(
                            patchwork_design_theme::button("add-project-up")
                                .ghost()
                                .small()
                                .icon(IconName::ArrowUp)
                                .accessibility_label("Parent folder")
                                .tooltip("Parent folder")
                                .disabled(parent.is_none())
                                .when_some(parent, |b, parent| {
                                    b.on_click(cx.listener(move |this, _, _, cx| {
                                        this.browse(Some(parent.clone()), cx);
                                    }))
                                }),
                        )
                        .children(self.host.clone().map(|host| {
                            div()
                                .id("browse-host")
                                .ml_1()
                                .flex_none()
                                .max_w_40()
                                .truncate()
                                .tooltip({
                                    let full: SharedString = host.clone().into();
                                    move |window, cx| {
                                        gpui::component::tooltip::Tooltip::new(full.clone())
                                            .build(window, cx)
                                    }
                                })
                                .font_family(font_mono())
                                .text_size(px(fs_md()))
                                .text_color(t.text_muted)
                                .child(format!("{host}:"))
                        }))
                        .child(
                            div()
                                .ml_1()
                                .flex_1()
                                .min_w_0()
                                .font_family(font_mono())
                                .text_size(px(fs_md()))
                                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                    this.step(-1, cx);
                                    cx.stop_propagation();
                                }))
                                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                    this.step(1, cx);
                                    cx.stop_propagation();
                                }))
                                .child(
                                    Input::new(&self.field)
                                        .appearance(false)
                                        .aria_label("Folder path"),
                                ),
                        )
                        .when(self.loading, |bar| {
                            bar.child(Spinner::new().with_size(gpui::px(14.)).color(t.text_subtle))
                        }),
                )
                .child(
                    div()
                        .id("add-project-folders")
                        .role(Role::ListBox)
                        .aria_label("Folders")
                        .flex()
                        .flex_col()
                        .h_80()
                        .min_h_0()
                        .p_2()
                        .overflow_y_scroll()
                        .track_scroll(&self.list_scroll)
                        .vertical_scrollbar(&self.list_scroll)
                        .children(empty)
                        .children(rows),
                )
                .children(error)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .h_12()
                        .items_center()
                        .gap_4()
                        .px_5()
                        .border_t_1()
                        .border_color(t.border)
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child("↑↓ navigate")
                        .child("↵ open")
                        .child("⌫ up")
                        .child(
                            patchwork_design_theme::button("add-project")
                                .primary()
                                .small()
                                .disabled(disabled)
                                .accessibility_label("Add project")
                                .ml_auto()
                                .loading(self.adding)
                                .label("Add project")
                                .when(!disabled, |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| this.add(cx)))
                                }),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .h(px(56.))
                        .items_center()
                        .px_5()
                        .border_b_1()
                        .border_color(t.border)
                        .text_size(px(patchwork_design_theme::fs_lg()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Add a project"),
                )
                .child(
                    div()
                        .id("machines")
                        .role(Role::Group)
                        .aria_label("Machines")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .p_2()
                        .child(
                            row(SharedString::from("machine-local"))
                                .role(Role::Button)
                                .accessibility_label(SharedString::from(local_name.clone()))
                                .tab_index(0)
                                .child(
                                    line()
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_color(t.text_muted)
                                                .child(icon(IconName::Desktop, 16.)),
                                        )
                                        .child(
                                            div()
                                                .id("machine-local-name")
                                                .min_w_0()
                                                .flex_1()
                                                .truncate()
                                                .tooltip({
                                                    let full: SharedString =
                                                        local_name.clone().into();
                                                    move |window, cx| {
                                                        gpui::component::tooltip::Tooltip::new(
                                                            full.clone(),
                                                        )
                                                        .build(window, cx)
                                                    }
                                                })
                                                .child(local_name),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_size(px(fs_xs()))
                                                .text_color(t.text_subtle)
                                                .child("This computer"),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_color(t.text_subtle)
                                                .child(icon(IconName::CaretRight, 12.)),
                                        ),
                                )
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.open_machine(None, cx)),
                                ),
                        )
                        .child(
                            div()
                                .px_3()
                                .pt_3()
                                .pb_1p5()
                                .text_size(px(fs_xs()))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text_subtle)
                                .child("SSH hosts"),
                        )
                        .children(hosts.iter().map(|(name, hostname)| {
                            let host = name.clone();
                            row(SharedString::from(format!("machine-{name}")))
                                .role(Role::Button)
                                .accessibility_label(SharedString::from(name.clone()))
                                .tab_index(0)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_machine(Some(host.clone()), cx);
                                }))
                                .child(
                                    line()
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_color(t.text_muted)
                                                .child(icon(IconName::HardDrives, 16.)),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "machine-name-{name}"
                                                )))
                                                .min_w_0()
                                                .flex_1()
                                                .truncate()
                                                .tooltip({
                                                    let full: SharedString = name.clone().into();
                                                    move |window, cx| {
                                                        gpui::component::tooltip::Tooltip::new(
                                                            full.clone(),
                                                        )
                                                        .build(window, cx)
                                                    }
                                                })
                                                .child(name.clone()),
                                        )
                                        .children(hostname.clone().map(|h| {
                                            div()
                                                .id(SharedString::from(format!(
                                                    "machine-host-{name}"
                                                )))
                                                .tooltip({
                                                    let full: SharedString = h.clone().into();
                                                    move |window, cx| {
                                                        gpui::component::tooltip::Tooltip::new(
                                                            full.clone(),
                                                        )
                                                        .build(window, cx)
                                                    }
                                                })
                                                .flex_none()
                                                .max_w(px(220.))
                                                .truncate()
                                                .font_family(font_mono())
                                                .text_size(px(fs_xs()))
                                                .text_color(t.text_muted)
                                                .child(h)
                                        })),
                                )
                        })),
                )
                .children(error)
                .into_any_element()
        };

        // The machine list waits for the hosts, so it never flashes before switching to the
        // folders.
        let shown = self.machines.is_some() || self.browsing;
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .w_full()
            .max_h(viewport.height * 0.6)
            .overflow_hidden()
            .when(shown, |card| card.child(body))
    }
}

/// What the folder list says when it has no rows: a filter that matched nothing, or a folder with
/// no folders in it.
fn empty_copy(query: Option<&str>) -> &'static str {
    if query.is_some_and(|q| !q.is_empty()) {
        "No matches"
    } else {
        "No folders"
    }
}

/// gpui-kit's [`Empty`] with `title` as the reason the list has nothing in it.
fn empty_state(title: &'static str, t: &Theme) -> Empty {
    Empty::new().p_4().header(
        EmptyHeader::new().title(
            EmptyTitle::new()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::NORMAL)
                .text_color(t.text_subtle)
                .child(title),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::empty_copy;

    #[test]
    fn empty_copy_names_a_filter_that_matched_nothing() {
        assert_eq!(empty_copy(Some("src")), "No matches");
    }

    #[test]
    fn empty_copy_names_an_empty_folder() {
        assert_eq!(empty_copy(None), "No folders");
        assert_eq!(empty_copy(Some("")), "No folders");
    }
}
