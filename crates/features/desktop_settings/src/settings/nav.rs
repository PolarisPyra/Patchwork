//! The Settings list: its search at the top, then either the pages under their group headers or
//! what the search finds.

// Rust guideline compliant 2026-11-29

use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use std::rc::Rc;

use gpui::{AnyElement, App, Entity, Focusable, Role, SharedString, Window, div, prelude::*, px};
use gpui::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui::component::sidebar::{SidebarGroup, SidebarItem as _, SidebarMenu, SidebarMenuItem};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_md, fs_xs, radius, theme};
use gpui::component::Selectable as _;
use patchwork_design_icons::icon;
use super::controls::{center_when_drawn, empty, seek};
use super::dialog::SettingsDialog;
use super::pages::{PAGES, Page};
use super::shortcuts;

/// The most results the search lists: enough to hold every page of a common word, few enough to
/// read at a glance.
const MAX_HITS: usize = 12;

/// One search result: a page, or a setting on it, or a shortcut command.
#[derive(Clone, Copy)]
pub(super) struct Hit {
    page: &'static Page,
    /// The setting's name; None when the result is the page itself.
    setting: Option<&'static str>,
    /// The shortcut command the result is, opened picked on the Shortcuts page.
    command: Option<&'static str>,
}

/// What `query`, in lower case, finds: the pages whose name has it, then the settings, then the
/// shortcut commands.
pub(super) fn hits(query: &str) -> Vec<Hit> {
    let has = |text: &str| text.to_lowercase().contains(query);
    let pages = PAGES.iter().filter(move |p| has(p.label)).map(|page| Hit {
        page,
        setting: None,
        command: None,
    });
    let settings = PAGES.iter().flat_map(move |page| {
        page.words
            .iter()
            // A word that is the page's own name is already the page's result.
            .filter(move |w| has(w) && !w.eq_ignore_ascii_case(page.label))
            .map(move |w| Hit {
                page,
                setting: Some(w),
                command: None,
            })
    });
    // Commands come last: a setting named the same is more likely what is looked for.
    let shortcuts_page = PAGES.iter().find(|p| p.id == "shortcuts");
    let commands = shortcuts::searchable()
        .filter(move |(_, title)| has(title))
        .filter_map(move |(id, name)| {
            Some(Hit {
                page: shortcuts_page?,
                setting: Some(name),
                command: Some(id),
            })
        });
    pages
        .chain(settings)
        .chain(commands)
        .take(MAX_HITS)
        .collect()
}

/// Every page's id, in the order the list shows them.
pub(super) fn page_order() -> impl Iterator<Item = &'static str> {
    PAGES.iter().map(|p| p.id)
}

impl SettingsDialog {
    /// What the search field holds, trimmed and in lower case.
    pub(super) fn query(&self, cx: &Context<Self>) -> String {
        self.search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_lowercase())
            .unwrap_or_default()
    }

    /// Moves the highlight along the results by `step`.
    pub(super) fn step_hit(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = hits(&self.query(cx)).len();
        if count > 0 {
            self.search_at = (self.search_at as isize + step).clamp(0, count as isize - 1) as usize;
            cx.notify();
        }
    }

    /// Opens the page of the result at `at` and empties the search. A setting's row is scrolled
    /// to the middle of the page and flashed, so the eye finds it.
    pub(super) fn open_hit(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = hits(&self.query(cx)).get(at).copied() else {
            return;
        };
        self.clear_search(window, cx);
        self.open_section(hit.page.id, cx);
        self.focus_pages(window, cx);
        if let Some(id) = hit.command {
            self.show_command(id, cx);
            return;
        }
        if let Some(name) = hit.setting {
            seek(Some((name, theme(cx).bg_accent_soft)));
            center_when_drawn(self.scroll.clone(), window);
        }
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            search.update(cx, |field, cx| field.set_value("", window, cx));
        }
        self.search_at = 0;
        cx.notify();
    }

    /// Focuses the list of pages, whose open page is the one the keys act on.
    pub(super) fn focus_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self
            .page_list
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        window.focus(&list, cx);
    }

    /// The search field, made and focused the first time the list is drawn, so typing at once
    /// searches.
    fn nav_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(search) = &self.search {
            return search.clone();
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let watch =
            cx.subscribe_in(
                &search,
                window,
                |d, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        d.search_at = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => d.open_hit(d.search_at, window, cx),
                    _ => {}
                },
            );
        self.search_watch = Some(watch);
        let focus = search.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.search = Some(search.clone());
        search
    }

    /// The search field at the top of the list, with an X that empties it.
    pub(super) fn nav_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let search = self.nav_search(window, cx);
        let focused = search.read(cx).focus_handle(cx).is_focused(window);
        let typed = !self.query(cx).is_empty();
        div()
            .flex()
            .flex_none()
            .h_8()
            .items_center()
            .gap_2()
            .rounded(px(radius()))
            .border_1()
            .border_color(if focused { t.border_strong } else { t.border })
            .bg(t.bg_input)
            .px_2p5()
            .text_size(px(fs_md()))
            .child(
                div()
                    .text_color(t.text_subtle)
                    .child(icon(IconName::MagnifyingGlass, 14.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .capture_action(cx.listener(|d, _: &MoveUp, _, cx| {
                        d.step_hit(-1, cx);
                        cx.stop_propagation();
                    }))
                    .capture_action(cx.listener(|d, _: &MoveDown, _, cx| {
                        d.step_hit(1, cx);
                        cx.stop_propagation();
                    }))
                    .child(
                        Input::new(&search)
                            .appearance(false)
                            .aria_label("Search settings"),
                    ),
            )
            .when(typed, |d| {
                d.child(
                    patchwork_design_theme::button("settings-search-clear")
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .accessibility_label("Clear the search")
                        .tooltip("Clear the search")
                        .on_click(cx.listener(|d, _, window, cx| {
                            d.clear_search(window, cx);
                            if let Some(search) = &d.search {
                                let focus = search.read(cx).focus_handle(cx);
                                window.focus(&focus, cx);
                            }
                        })),
                )
            })
            .into_any_element()
    }

    /// The list under the search: the results while something is typed, else the pages.
    pub(super) fn nav_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = *theme(cx);
        let query = self.query(cx);
        if query.is_empty() {
            self.pages(&t, window, cx)
        } else {
            vec![self.results(&query, &t, cx)]
        }
    }

    fn results(&self, query: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let found = hits(query);
        if found.is_empty() {
            return div()
                .id("settings-no-results")
                .role(Role::Status)
                .child(empty("No settings match", t))
                .into_any_element();
        }
        let (hover, fg, muted, subtle) = (t.bg_hover, t.text, t.text_muted, t.text_subtle);
        let rows = found.into_iter().enumerate().map(|(at, hit)| {
            let current = at == self.search_at;
            let (name, under) = match hit.setting {
                Some(setting) => (setting, hit.page.label),
                None => (hit.page.label, hit.page.group),
            };
            patchwork_design_theme::button(SharedString::from(format!("hit-{at}")))
                .ghost()
                .accessibility_label(SharedString::from(format!("{name}, {under}")))
                .role(Role::ListBoxOption)
                .selected(current)
                .flex_none()
                .w_full()
                .h_auto()
                .rounded(px(radius()))
                .px_2()
                .py_1p5()
                .map(|b| {
                    if current {
                        b.bg(hover).text_color(fg)
                    } else {
                        b.text_color(muted)
                    }
                })
                .on_hover(cx.listener(move |d, over: &bool, _, cx| {
                    if *over && d.search_at != at {
                        d.search_at = at;
                        cx.notify();
                    }
                }))
                .child(
                    div()
                        .size_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .child(div().text_color(subtle).child(icon(hit.page.icon, 15.)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().text_size(px(fs_md())).child(name))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(fs_xs()))
                                        .text_color(subtle)
                                        .child(under),
                                ),
                        ),
                )
                .on_click(cx.listener(move |d, _, window, cx| d.open_hit(at, window, cx)))
        });
        div()
            .id("settings-results")
            .role(Role::ListBox)
            .aria_label("Matches")
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }

    /// The pages under their group headers, as one tab stop.
    ///
    /// The kit's items take no focus of their own, so the list does: Up and Down open the page
    /// before or after, and the open page's item is outlined while the keyboard is in the list.
    fn pages(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let focus = self
            .page_list
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let keyed = focus.is_focused(window) && window.last_input_was_keyboard();
        let dialog = cx.entity().downgrade();
        let open: Open = Rc::new(move |id, _, cx| {
            // The dialog is gone only while it closes, when the click opens nothing.
            let _ = dialog.update(cx, |d, cx| d.open_section(id, cx));
        });
        vec![
            div()
                .id("settings-page-tree")
                .role(Role::Tree)
                .aria_label("Pages")
                .track_focus(&focus)
                .tab_index(0)
                .flex()
                .flex_col()
                .gap_1()
                .children(page_groups(self.section, keyed, t, &open, window, cx))
                .into_any_element(),
        ]
    }
}

/// Opens the page with the id it is given, from a click on the page's item.
type Open = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

/// Every group of pages as the kit's sidebar group, its pages as the kit's menu items.
///
/// The item of the page `section` is lit and its icon filled, and outlined when `keyed`. The
/// group at `g` has the id `pages-{g}`, and its page at `p` the id `pages-{g}-0-{p}`.
fn page_groups(
    section: &str,
    keyed: bool,
    t: &Theme,
    open: &Open,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let (muted, ring) = (t.text_muted, t.accent);
    PAGES
        .chunk_by(|a, b| a.group == b.group)
        .enumerate()
        .map(|(at, pages)| {
            let items = pages.iter().map(|page| {
                let id = page.id;
                let on = id == section;
                let open = Rc::clone(open);
                SidebarMenuItem::new(page.label)
                    .cursor_pointer()
                    .icon(if on { page.icon_on } else { page.icon })
                    .active(on)
                    // The border is always there, so the outline does not move the item.
                    .border_1()
                    .border_color(if on && keyed {
                        ring
                    } else {
                        gpui::transparent_black()
                    })
                    .when(!on, |item| item.text_color(muted))
                    .on_click(move |_, window, cx| open(id, window, cx))
            });
            let group = pages.first().map_or("", |page| page.group);
            SidebarGroup::new(group)
                .child(SidebarMenu::new().gap_0p5().children(items))
                .render(SharedString::from(format!("pages-{at}")), window, cx)
                .into_any_element()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use gpui::test::TestWindowExt as _;
    use gpui::{TestAppContext, Window, div, prelude::*, px};
    use patchwork_design_theme::Theme;

    use super::{Open, PAGES, page_groups};

    /// The list of pages, with the page a click opened.
    struct Pages {
        section: &'static str,
    }

    impl Render for Pages {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::dark();
            let view = cx.entity().downgrade();
            let open: Open = Rc::new(move |id, _, cx| {
                let _ = view.update(cx, |pages, cx| {
                    pages.section = id;
                    cx.notify();
                });
            });
            div()
                .w(px(220.))
                .children(page_groups(self.section, false, &t, &open, window, cx))
        }
    }

    /// The id of the item of the page at `at` of [`PAGES`].
    fn item(at: usize) -> String {
        let mut group = 0;
        let mut first = 0;
        for i in 1..=at {
            if PAGES[i].group != PAGES[i - 1].group {
                group += 1;
                first = i;
            }
        }
        format!("pages-{group}-0-{}", at - first)
    }

    #[gpui::test]
    fn every_page_has_an_item_and_a_click_opens_its_page(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        cx.update(|cx| cx.set_global(gpui::component::Theme::default()));
        let (view, cx) = cx.add_window_view(|_, _| Pages {
            section: PAGES[0].id,
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            let mut below = px(0.);
            for (at, page) in PAGES.iter().enumerate() {
                let bounds = window.find(item(at)).bounds();
                assert!(bounds.size.width > px(0.), "{} is drawn", page.id);
                assert!(bounds.top() >= below, "{} is under the last", page.id);
                below = bounds.bottom();
            }
            let last = PAGES.len() - 1;
            window.click(item(last), cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).section, PAGES[last].id);
        });
    }
}
