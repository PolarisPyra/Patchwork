//! The Settings dialog drawn: the list at the left, and the open page with its header.

// Rust guideline compliant 2026-11-29

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::base::Dialog;
use gpui::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui::component::{ActiveTheme as _, ThemeStyled as _};
use gpui::{
    AnyElement, App, Entity, FontWeight, MouseButton, MouseDownEvent, NavigationDirection, Role,
    SharedString, StyleRefinement, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_xl, fs_xs, radius_lg, theme};
use super::dialog::{SettingsDialog, SettingsEvent};
use super::pages::{PAGES, page};
use super::chat;
use super::logs;
use super::controls;
use super::costs;
use super::devices;
use super::extensions;
use super::gateway;
use super::notifications;
use super::mcp;
use super::permissions;
use super::projects;
use super::providers;
use super::scheduled;
use super::security;
use super::shortcuts;
use super::ssh;
use super::terminal;
use super::themes;
use super::tokens;
use super::updates;
use super::worktrees;

/// The list of pages' width, with room on the right for its scrollbar beside the rows.
pub(super) const NAV_WIDTH: f32 = 252.;

/// The page's padding at its sides and foot, as on the web, so sections sit well in from the
/// list and the dialog's edge.
const PAGE_PAD: f32 = 32.;

/// The dialog's width and height in `window`: as large as it is drawn, leaving a margin round it.
pub(super) fn dialog_size(window: &Window) -> (f32, f32) {
    let viewport = window.viewport_size();
    (
        (f32::from(viewport.width) - 48.).min(1040.),
        (f32::from(viewport.height) - 48.).min(720.),
    )
}

impl SettingsDialog {
    /// The open page's content, in the sections it is built from.
    pub(super) fn pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.section {
            "general" => {
                let mut parts = chat::sections(self, window, cx);
                parts.extend(terminal::sections(self, window, cx));
                stack(parts)
            }
            "appearance" => themes::appearance(self, window, cx),
            "shortcuts" => shortcuts::render(self, window, cx),
            "notifications" => notifications::render(self, cx),
            "providers" => providers::render(self, window, cx),
            "permissions" => permissions::render(self, window, cx),
            "agents" => extensions::render(self, extensions::Tab::Agents, window, cx),
            "skills" => extensions::render(self, extensions::Tab::Skills, window, cx),
            "hooks" => extensions::render(self, extensions::Tab::Hooks, window, cx),
            "mcp" => mcp::render(self, window, cx),
            "projects" => stack(vec![
                projects::render(self, window, cx),
                worktrees::render(self, window, cx),
            ]),
            "scheduled" => scheduled::render(self, window, cx),
            "devices" => devices::render(self, cx),
            "ssh" => ssh::render(self, window, cx),
            "chat-apps" => gateway::render(self, window, cx),
            "usage" => stack(vec![
                tokens::render(self, window, cx),
                controls::Section::new("Costs")
                    .bare()
                    .child(costs::render(self, cx))
                    .into_any_element(),
            ]),
            "vault" => security::render(self, window, cx),
            "logs" => logs::render(self, window, cx),
            "about" => updates::render(self, cx),
            _ => div().into_any_element(),
        }
    }

    /// The open page under its header: the error, if any, and the page's content, scrolled.
    fn page_area(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title = page(self.section)
            .or_else(|| PAGES.first())
            .map_or("", |p| p.label);
        // A found row fades over several frames; keep drawing until it is done.
        if controls::flashing() {
            window.request_animation_frame();
        }
        // The shortcuts page fills the height and scrolls its own list, so its search stays in view.
        let fills = self.section == "shortcuts";
        let body = div()
            .relative()
            .when(fills, |d| d.flex().flex_col().flex_1().min_h_0())
            .child(self.pane(window, cx));
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .id("settings-pane")
                    .role(Role::Region)
                    .aria_label(title)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .map(|d| {
                        if fills {
                            d.overflow_hidden()
                        } else {
                            d.overflow_y_scroll()
                        }
                    })
                    .track_scroll(&self.scroll)
                    // The same padding whether the page scrolls or not: the kit's scrollbar
                    // floats over the content and takes no room, and a page only knows it
                    // overflows after its first draw.
                    .px(px(PAGE_PAD))
                    .pb(px(PAGE_PAD))
                    .children(
                        self.error
                            .clone()
                            .map(|e| controls::alert("settings-error", e).mb_4()),
                    )
                    .child(body),
            )
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    /// The view the open page is drawn in, made on the first draw.
    fn page_region(&mut self, cx: &mut Context<Self>) -> Entity<PageRegion> {
        let dialog = cx.entity();
        self.page_region
            .get_or_insert_with(|| cx.new(|cx| PageRegion::new(&dialog, cx)))
            .clone()
    }
}

/// The open page as a view of its own, drawn from the dialog's state.
///
/// GPUI redraws the view a scroll happens in and reuses the last frame of every other cached
/// one. With the page in its own view, scrolling it leaves the list of pages and the header as
/// they were drawn, and scrolling the list leaves the page. Every change to the dialog redraws
/// the page too, since it draws from the dialog's state.
pub(super) struct PageRegion {
    dialog: WeakEntity<SettingsDialog>,
    _changes: Subscription,
}

impl PageRegion {
    fn new(dialog: &Entity<SettingsDialog>, cx: &mut Context<Self>) -> Self {
        Self {
            dialog: dialog.downgrade(),
            _changes: cx.observe(dialog, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for PageRegion {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.dialog.update(cx, |d, cx| d.page_area(window, cx)).ok();
        div().size_full().flex().flex_col().min_h_0().children(body)
    }
}

/// `el` with the mouse's side buttons going back and forward through the pages, as they do in
/// the app, which does not see them while Settings is open.
fn side_buttons<E: InteractiveElement>(el: E, cx: &mut Context<SettingsDialog>) -> E {
    el.on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Back),
        cx.listener(|d, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            d.go_back(cx);
        }),
    )
    .on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Forward),
        cx.listener(|d, _: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            d.go_forward(cx);
        }),
    )
}

/// Sections from more than one source, one under the other.
fn stack(parts: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_col().children(parts).into_any_element()
}

/// Where the page is: its group, the page, and the inner page open on it. With an inner page
/// open, the page is a link back to its list.
fn breadcrumb(
    group: &'static str,
    title: &'static str,
    inner: Option<String>,
    back: impl Fn(&mut App) + 'static,
    t: &Theme,
) -> Breadcrumb {
    let item = |label: SharedString| BreadcrumbItem::new(label).text_color(t.text_subtle);
    let crumbs = Breadcrumb::new()
        .gap_1()
        .min_w_0()
        .text_size(px(fs_xs()))
        .child(item(group.into()));
    match inner {
        None => crumbs.child(item(title.into())),
        Some(inner) => crumbs
            .child(item(title.into()).on_click(move |_, _, cx| back(cx)))
            .child(item(inner.into()).min_w_0().truncate()),
    }
}

impl Render for SettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let dialog = cx.entity().downgrade();
        let back = move |cx: &mut App| {
            let _ = dialog.update(cx, SettingsDialog::back_to_page_list);
        };
        let nav_focus = self
            .general
            .nav_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let page = page(self.section).or_else(|| PAGES.first());
        let (group, title) = page.map_or(("", ""), |p| (p.group, p.label));
        let inner = self.sub_page_label();
        let field = self.nav_field(window, cx);
        let list = self.nav_list(window, cx);
        let page_region = self.page_region(cx);
        let (width, height) = dialog_size(window);
        let this = cx.entity().downgrade();
        // gpui-kit's dialog holds the focus and keeps Tab inside; Escape stays with `on_key`, which
        // closes a form or the search before the dialog.
        let dialog =
            Dialog::new(cx)
                .focus_handle(self.focus.clone())
                .accessibility_label("Settings")
                .close_on_escape(false)
                // The dialog draws over the rest and its backdrop takes every press, so the side
                // buttons are caught on the popup and on the backdrop, not around the dialog.
                .backdrop(side_buttons(div().size_full().bg(cx.theme().overlay), cx))
                .on_cancel(move |_, _, cx| {
                    let _ = this.update(cx, |_, cx| cx.emit(SettingsEvent::Closed));
                    false
                })
                .popup(side_buttons(
                    div()
                        .id("settings")
                        .occlude()
                        // A press on nothing that takes the focus leaves the control holding it, such
                        // as a dropdown, for the dialog, as a press outside a field does on the web.
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|d, _: &MouseDownEvent, window, cx| {
                                if !window.default_prevented() {
                                    window.focus(&d.focus, cx);
                                }
                            }),
                        )
                        .popover_style(cx)
                        .rounded(px(radius_lg()))
                        .bg(t.bg_elevated)
                        .text_color(t.text)
                        .flex()
                        .h(px(height))
                        .w(px(width))
                        .overflow_hidden()
                        .child(
                            div()
                                .id("settings-pages")
                                .role(Role::Navigation)
                                .aria_label("Settings pages")
                                .track_focus(&nav_focus)
                                .flex()
                                .flex_col()
                                .flex_none()
                                .w(px(NAV_WIDTH))
                                .border_r_1()
                                .border_color(t.border)
                                // The popup's `overflow_hidden` clips to a rectangle, so the column
                                // rounds its own outer corners to match the popup's.
                                .rounded_l(px(radius_lg()))
                                .bg(t.bg_app)
                                .child(div().flex_none().p_2p5().pr_4().pb_1().child(field))
                                .child(
                                    div()
                                        .id("settings-page-list")
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        // The scrollbar draws over the list's right edge, so the
                                        // rows end before it.
                                        .pl_2p5()
                                        .pr_4()
                                        .pt_1()
                                        .pb_3()
                                        .children(list),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .flex_none()
                                        .items_start()
                                        .gap_3()
                                        .px(px(PAGE_PAD))
                                        .pt_6()
                                        .pb_4()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w_0()
                                                .child(breadcrumb(group, title, inner, back, &t))
                                                .child(
                                                    div()
                                                        .id("settings-title")
                                                        .role(Role::Heading)
                                                        .mt_0p5()
                                                        .text_size(px(fs_xl()))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(t.text)
                                                        .child(title),
                                                ),
                                        )
                                        .child(
                                            // Pulled up and out so the X sits in the corner, as on the web.
                                            div().mt(px(-4.)).mr(px(-12.)).child(
                                                patchwork_design_theme::button("settings-close")
                                                    .ghost()
                                                    .small()
                                                    .icon(IconName::X)
                                                    .accessibility_label("Close")
                                                    .tooltip("Close")
                                                    .on_click(cx.listener(|_, _, _, cx| {
                                                        cx.emit(SettingsEvent::Closed);
                                                    })),
                                            ),
                                        ),
                                )
                                .child(page_region.cached(
                                    StyleRefinement::default().flex_1().min_h_0().min_w_0(),
                                )),
                        ),
                    cx,
                ));
        div()
            .size_full()
            .key_context("Settings")
            .on_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(
                |d, _: &patchwork_design_theme::actions::FocusNext, window, cx| {
                    d.cycle_focus(true, window, cx);
                },
            ))
            .on_action(cx.listener(
                |d, _: &patchwork_design_theme::actions::FocusPrev, window, cx| {
                    d.cycle_focus(false, window, cx);
                },
            ))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::base::TestSupportExt as _;
    use gpui::test::TestWindowExt as _;
    use gpui::{Modifiers, TestAppContext, Window, div, point, prelude::*, px};
    use patchwork_design_theme::Theme;

    use super::breadcrumb;

    /// A breadcrumb, with how many times its page was clicked to go back.
    struct Crumbs {
        inner: Option<String>,
        backs: Rc<Cell<usize>>,
    }

    impl Render for Crumbs {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let backs = Rc::clone(&self.backs);
            div()
                .id("crumbs")
                .test_support()
                .w(px(320.))
                .child(breadcrumb(
                    "Tools",
                    "MCP servers",
                    self.inner.clone(),
                    move |_| backs.set(backs.get() + 1),
                    &Theme::dark(),
                ))
        }
    }

    /// Draws a breadcrumb with `inner` open, clicks along it from end to end, and says how often
    /// a click went back. The kit's items carry no id to click them by.
    fn backs_after_clicking_along(inner: Option<&str>, cx: &mut TestAppContext) -> usize {
        cx.update(gpui::init);
        cx.update(|cx| cx.set_global(gpui::component::Theme::default()));
        let backs = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| Crumbs {
            inner: inner.map(str::to_string),
            backs: Rc::clone(&backs),
        });
        let crumbs = cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("crumbs").bounds()
        });
        let mut x = crumbs.left();
        while x < crumbs.right() {
            // Along the line of text, at the top of the window-high box.
            cx.simulate_click(point(x, crumbs.top() + px(6.)), Modifiers::none());
            x += px(4.);
        }
        backs.get()
    }

    #[gpui::test]
    fn the_page_goes_back_to_its_list_from_an_inner_page(cx: &mut TestAppContext) {
        assert!(backs_after_clicking_along(Some("GitHub"), cx) > 0);
    }

    #[gpui::test]
    fn the_page_is_not_a_link_on_the_list_itself(cx: &mut TestAppContext) {
        assert_eq!(backs_after_clicking_along(None, cx), 0);
    }
}
