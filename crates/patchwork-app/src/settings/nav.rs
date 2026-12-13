//! The Settings list: its search at the top, then either the pages under their group headers or
//! what the search finds.

use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use std::rc::Rc;

use gpui::{AnyElement, App, Entity, Focusable, Role, SharedString, Window, div, prelude::*, px};
use gpui::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui::component::sidebar::{SidebarGroup, SidebarItem};
use gpui::component::{ActiveTheme as _, Collapsible, StyledExt as _, h_flex, v_flex};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_md, fs_xs, radius, theme};
use gpui::component::Selectable as _;
use patchwork_ui::icons::icon;
use super::controls::{center_when_drawn, empty, seek};
use super::dialog::SettingsDialog;
use super::pages::{Glyph, PAGES, Page};
use super::shortcuts;
use super::nav_motion;
use gpui::component::Icon;
use gpui::{ElementId, Hsla};
use std::time::{Duration, Instant};

const MOTION: Duration = Duration::from_millis(900);

/// The most results the search lists: enough to hold every page of a common word, few enough to
/// read at a glance.
const MAX_HITS: usize = 12;
const NAV_ICON: f32 = 20.;

/// One search result: a page, or a setting on it, or a shortcut command.
#[derive(Clone, Copy)]
pub(crate) struct Hit {
    page: &'static Page,
    /// The setting's name; None when the result is the page itself.
    setting: Option<&'static str>,
    /// The shortcut command the result is, opened picked on the Shortcuts page.
    command: Option<&'static str>,
}

/// What `query`, in lower case, finds: the pages whose name has it, then the settings, then the
/// shortcut commands.
pub(super) fn hits(query: &str) -> Vec<Hit> {
    destinations()
        .filter(|hit| hit.labels().0.to_lowercase().contains(query))
        .take(MAX_HITS)
        .collect()
}

impl std::fmt::Debug for Hit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Hit").field(&self.labels()).finish()
    }
}

impl Hit {
    pub(crate) fn labels(self) -> (&'static str, &'static str) {
        match self.setting {
            Some(setting) => (setting, self.page.label),
            None => (self.page.label, self.page.group),
        }
    }
}

pub(crate) fn destinations() -> impl Iterator<Item = Hit> {
    let pages = PAGES.iter().map(|page| Hit {
        page,
        setting: None,
        command: None,
    });
    let settings = PAGES.iter().flat_map(|page| {
        page.words
            .iter()
            .filter(move |word| !word.eq_ignore_ascii_case(page.label))
            .map(move |word| Hit {
                page,
                setting: Some(word),
                command: None,
            })
    });
    let shortcuts_page = PAGES.iter().find(|page| page.id == "shortcuts");
    let commands = shortcuts::searchable().filter_map(move |(id, name)| {
        Some(Hit {
            page: shortcuts_page?,
            setting: Some(name),
            command: Some(id),
        })
    });
    pages.chain(settings).chain(commands)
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
            .map(|s| {
                super::pages::search_term(&s.read(cx).value().trim().to_lowercase()).to_owned()
            })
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
        self.open_destination(hit, window, cx);
    }

    pub(crate) fn open_destination(
        &mut self,
        hit: Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        let typed = !self.query(cx).is_empty();
        let clear = typed.then(|| {
            patchwork_ui::button("settings-search-clear")
                .ghost()
                .xsmall()
                .icon(IconName::X)
                .accessibility_label("Clear the search")
                .tooltip("Clear the search")
                .on_click(cx.listener(|d, _, window, cx| {
                    d.clear_search(window, cx);
                    if let Some(search) = &d.search {
                        let focus = search.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                    }
                }))
        });
        div()
            .flex_none()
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
                    .prefix(
                        div()
                            .text_color(t.text_subtle)
                            .child(icon(IconName::MagnifyingGlass, 14.)),
                    )
                    .when_some(clear, Input::suffix)
                    .aria_label("Search settings"),
            )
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
            let (name, under) = hit.labels();
            patchwork_ui::button(SharedString::from(format!("hit-{at}")))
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
                        .child(
                            div().text_color(subtle).child(match hit.page.icon {
                                Glyph::Pool(name) => icon(name, 15.).into_any_element(),
                                Glyph::Phosphor(glyph) => gpui::component::Icon::from(glyph)
                                    .size(px(15.))
                                    .into_any_element(),
                            }),
                        )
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
                .children(page_groups(
                    self.section,
                    self.icon_motion,
                    t,
                    &open,
                    window,
                    cx,
                ))
                .into_any_element(),
        ]
    }
}

/// Opens the page with the id it is given, from a click on the page's item.
type Open = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

fn page_groups(
    section: &str,
    motion: Option<(&'static str, Instant)>,
    t: &Theme,
    open: &Open,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let moving = (!cx.reduce_motion())
        .then_some(motion)
        .flatten()
        .and_then(|(id, start)| {
            let p = start.elapsed().as_secs_f32() / MOTION.as_secs_f32();
            (p < 1.).then_some((id, p))
        });
    if moving.is_some() {
        window.request_animation_frame();
    }
    PAGES
        .chunk_by(|a, b| a.group == b.group)
        .enumerate()
        .map(|(at, pages)| {
            let group = pages.first().map_or("", |page| page.group);
            SidebarGroup::new(group)
                .child(NavMenu {
                    pages,
                    section: section.to_owned().into(),
                    moving,
                    muted: t.text_muted,
                    open: Rc::clone(open),
                    collapsed: false,
                })
                .render(SharedString::from(format!("pages-{at}")), window, cx)
                .into_any_element()
        })
        .collect()
}

#[derive(Clone)]
struct NavMenu {
    pages: &'static [Page],
    section: SharedString,
    moving: Option<(&'static str, f32)>,
    muted: Hsla,
    open: Open,
    collapsed: bool,
}

impl Collapsible for NavMenu {
    fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    fn collapsed(mut self, collapsed: bool) -> Self {
        self.collapsed = collapsed;
        self
    }
}

impl SidebarItem for NavMenu {
    fn render(self, id: impl Into<ElementId>, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = id.into();
        let theme = cx.theme();
        let (radius, hover, hover_text, active, active_text) = (
            theme.radius,
            theme.sidebar_accent.opacity(0.8),
            theme.sidebar_accent_foreground,
            theme.tokens.sidebar_accent,
            theme.sidebar_accent_foreground,
        );
        v_flex()
            .gap_0p5()
            .children(self.pages.iter().enumerate().map(|(ix, page)| {
                let page_id = page.id;
                let on = self.section == page_id;
                let open = Rc::clone(&self.open);
                let p = self
                    .moving
                    .and_then(|(moved, p)| (moved == page_id).then_some(p));
                div()
                    .id(SharedString::from(format!("{id}-{ix}")))
                    .w_full()
                    .child(
                        h_flex()
                            .id("item")
                            .role(Role::TreeItem)
                            .aria_label(page.label)
                            .aria_selected(on)
                            .size_full()
                            .overflow_x_hidden()
                            .flex_shrink_0()
                            .h_9()
                            .px_2()
                            .gap_x_2()
                            .rounded(radius)
                            .text_sm()
                            .cursor_pointer()
                            .when(!on, |row| {
                                row.text_color(self.muted)
                                    .hover(|row| row.bg(hover).text_color(hover_text))
                            })
                            .when(on, |row| {
                                row.font_medium().bg(active).text_color(active_text)
                            })
                            .child(nav_icon(page, p))
                            .child(h_flex().flex_1().overflow_x_hidden().child(page.label))
                            .on_click(move |_, window, cx| open(page_id, window, cx)),
                    )
            }))
    }
}

fn nav_icon(page: &Page, p: Option<f32>) -> AnyElement {
    let parts = p
        .map(|p| nav_motion::parts(page.id, p, NAV_ICON))
        .unwrap_or_default();
    if parts.is_empty() {
        return Icon::from(page.icon).size(px(NAV_ICON)).into_any_element();
    }
    div()
        .relative()
        .flex_shrink_0()
        .size(px(NAV_ICON))
        .children(parts.into_iter().map(|(path, moved)| {
            Icon::empty()
                .path(path)
                .absolute()
                .top_0()
                .left_0()
                .size(px(NAV_ICON))
                .transform(moved)
        }))
        .into_any_element()
}
