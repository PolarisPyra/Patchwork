//! The menu's rows, in gpui-kit's list: what each row shows, and the card around them.
//!
//! The list never takes the keys. They stay in the draft, and the composer moves the highlight
//! and picks for it, as gpui-kit's own input does for the list under its field.

// Rust guideline compliant 2026-11-29

use super::commands::Item;
use gpui::component::IndexPath;
use gpui::component::ThemeStyled as _;
use gpui::component::list::{List, ListDelegate, ListItem, ListState};
use gpui::{
    App, Div, Entity, FontWeight, Point, Role, ScrollStrategy, Window, div, prelude::*, px,
    relative,
};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, font_mono, fs_xs, theme};
use patchwork_design_theme::chat::sigils::SigilKind;
use std::rc::Rc;

/// The height of a file's row, which is one line of its path.
const FILE_ROW_H: f32 = 28.;
/// The height of a command's, skill's or agent's row.
const ROW_H: f32 = 32.;
/// The tallest the list grows before it scrolls.
const LIST_MAX_H: f32 = 480.;

/// The heading over a menu of `kind`, what it says when nothing matches, and its rows' icon.
fn words(kind: SigilKind) -> (&'static str, &'static str, IconName) {
    match kind {
        SigilKind::Files => ("Files", "No matching files", IconName::File),
        SigilKind::Commands => ("Commands", "No matching command.", IconName::Terminal),
        SigilKind::Skills => ("Skills", "No matching skill.", IconName::Sparkle),
        SigilKind::Agents => ("Agents", "No matching agent.", IconName::Robot),
        SigilKind::Chats => ("Chats", "No matching chat.", IconName::ChatCircle),
    }
}

/// The open menu's entries, as gpui-kit's list draws them.
pub(in crate::composer) struct SigilRows {
    kind: SigilKind,
    /// The character the user types for `kind`, shown in place of the default one.
    sigil: char,
    items: Rc<[Item]>,
}

impl SigilRows {
    pub(super) fn new() -> Self {
        Self {
            kind: SigilKind::Commands,
            sigil: '/',
            items: Rc::from([]),
        }
    }

    /// Lists `items` for `kind`. True when they are not the ones already listed.
    fn set(&mut self, kind: SigilKind, sigil: char, items: Rc<[Item]>) -> bool {
        let changed = self.kind != kind || self.items != items;
        self.kind = kind;
        self.sigil = sigil;
        self.items = items;
        changed
    }
}

impl ListDelegate for SigilRows {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.items.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let item = self.items.get(ix.row)?;
        let t = *theme(cx);
        let files = self.kind == SigilKind::Files;
        let shown = if self.kind == SigilKind::Chats {
            format!("{} {}", self.sigil, item.name.get(1..).unwrap_or_default())
        } else {
            format!("{}{}", self.sigil, item.name.get(1..).unwrap_or_default())
        };
        let content = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(fs_xs()));
        let (aria, content) = if files {
            // The name first and its folder after it, quieter, as the web's mention rows.
            let folder_at = item
                .name
                .trim_end_matches('/')
                .rfind('/')
                .map_or(0, |at| at + 1);
            let (folder, name) = item.name.split_at(folder_at);
            let glyph = if item.name.ends_with('/') {
                IconName::FolderSimple
            } else {
                IconName::File
            };
            let content = content
                .font_family(font_mono())
                .child(icon(glyph, 12.).flex_none().text_color(t.text_muted))
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.6))
                        .truncate()
                        .child(name.to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_subtle)
                        .child(folder.to_owned()),
                );
            (item.name.clone(), content)
        } else {
            let (_, _, lead) = words(self.kind);
            let content = content
                .child(icon(lead, 13.).flex_none().text_color(t.text_muted))
                .child(
                    div()
                        .flex_none()
                        .when(self.kind != SigilKind::Chats, |d| {
                            d.font_family(font_mono())
                        })
                        .child(shown.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_muted)
                        .child(item.description.clone()),
                );
            (shown, content)
        };
        Some(
            ListItem::new(("sigil-item", ix.row))
                .accessibility_label(aria)
                .h(px(if files { FILE_ROW_H } else { ROW_H }))
                .px_2()
                .py_0()
                .rounded(px(4.))
                .child(content),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let (_, empty, _) = words(self.kind);
        div()
            .px_2()
            .py_1p5()
            .text_size(px(fs_xs()))
            .text_color(theme(cx).text_muted)
            .child(empty)
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        // The composer keeps the highlight, and hands it to the list each time it draws.
    }
}

/// Lists `items` for `kind` with row `highlight` highlighted, back at the top when they are not
/// the ones already listed.
pub(super) fn show(
    list: &Entity<ListState<SigilRows>>,
    kind: SigilKind,
    sigil: char,
    items: Rc<[Item]>,
    highlight: usize,
    window: &mut Window,
    cx: &mut App,
) {
    list.update(cx, |list, cx| {
        let selected = (!items.is_empty()).then(|| IndexPath::default().row(highlight));
        if list.delegate_mut().set(kind, sigil, items) {
            list.scroll_handle().set_offset(Point::default());
        }
        list.set_selected_index(selected, window, cx);
    });
}

/// Moves the highlight to `row`, scrolling just far enough to show it.
pub(super) fn highlight(
    list: &Entity<ListState<SigilRows>>,
    row: usize,
    window: &mut Window,
    cx: &mut App,
) {
    list.update(cx, |list, cx| {
        let ix = IndexPath::default().row(row);
        list.set_selected_index(Some(ix), window, cx);
        list.scroll_to_item(ix, ScrollStrategy::Nearest, window, cx);
    });
}

/// The menu's card, as the web's slash and mention menus: a heading naming the list over
/// gpui-kit's list of the rows.
///
/// A press on it leaves the keys in the draft, so a click on a row picks it without the draft
/// losing them.
pub(super) fn card(list: &Entity<ListState<SigilRows>>, t: &Theme, cx: &App) -> Div {
    let (label, _, _) = words(list.read(cx).delegate().kind);
    // The heading sits outside the scrolled list, so the keys' row numbers stay the list's.
    div()
        .occlude()
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .flex()
        .flex_col()
        .overflow_hidden()
        .popover_style(cx)
        .rounded(px(8.))
        .border_1()
        .border_color(t.border_strong)
        .bg(t.bg_elevated)
        .p_1()
        .font_weight(FontWeight::NORMAL)
        .child(
            div()
                .px_2()
                .py_1()
                .text_size(px(fs_xs()))
                .text_color(t.text_subtle)
                .child(label),
        )
        .child(
            div()
                .id("sigil-menu")
                .role(Role::Group)
                .aria_label(label)
                .flex()
                .flex_col()
                .min_h_0()
                .child(List::new(list).max_h(px(LIST_MAX_H))),
        )
}

#[cfg(test)]
mod tests {
    use super::{Item, ROW_H, SigilRows, card, highlight, show};
    use gpui::component::list::{ListEvent, ListState};
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{
        Entity, FocusHandle, Subscription, TestAppContext, VisualTestContext, Window, div,
        prelude::*, px,
    };
    use patchwork_design_theme::Theme;
    use patchwork_design_theme::chat::sigils::SigilKind;
    use std::rc::Rc;

    /// The menu over a draft that holds the keys, as the composer draws it.
    struct Menu {
        list: Entity<ListState<SigilRows>>,
        draft: FocusHandle,
        /// The row a click picked.
        picked: Option<usize>,
        _picked: Subscription,
    }

    impl Menu {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let list = cx.new(|cx| ListState::new(SigilRows::new(), window, cx));
            let picked = cx.subscribe(&list, |this: &mut Self, _, event: &ListEvent, _| {
                if let ListEvent::Confirm(ix) = event {
                    this.picked = Some(ix.row);
                }
            });
            let draft = cx.focus_handle();
            draft.focus(window, cx);
            Self {
                list,
                draft,
                picked: None,
                _picked: picked,
            }
        }
    }

    impl Render for Menu {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(div().id("draft").track_focus(&self.draft).h_8())
                .child(div().id("card").test_support().w(px(420.)).child(card(
                    &self.list,
                    &Theme::dark(),
                    cx,
                )))
        }
    }

    fn commands(count: usize) -> Rc<[Item]> {
        (0..count)
            .map(|i| Item {
                name: format!("/command-{i}"),
                description: format!("What command {i} does"),
            })
            .collect()
    }

    /// A window drawing the menu with `items` listed for `kind` and the first row highlighted.
    fn menu(
        cx: &mut TestAppContext,
        kind: SigilKind,
        sigil: char,
        items: Rc<[Item]>,
    ) -> (Entity<Menu>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(Theme::dark());
        });
        let (view, cx) = cx.add_window_view(Menu::new);
        cx.update(|window, cx| {
            let list = view.read(cx).list.clone();
            show(&list, kind, sigil, items, 0, window, cx);
            window.render_frame(cx);
            window.render_frame(cx);
        });
        (view, cx)
    }

    #[gpui::test]
    fn a_click_on_a_row_picks_it_and_leaves_the_keys_in_the_draft(cx: &mut TestAppContext) {
        let (view, cx) = menu(cx, SigilKind::Commands, ';', commands(3));
        cx.update(|window, cx| {
            // The user's own sigil stands in for the default one.
            assert_eq!(
                window.find(("sigil-item", 1_usize)).label(),
                Some(";command-1")
            );
            window.click(("sigil-item", 1_usize), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let view = view.read(cx);
            assert_eq!(view.picked, Some(1));
            assert!(
                view.draft.is_focused(window),
                "the click took the keys from the draft"
            );
        });
    }

    #[gpui::test]
    fn a_file_row_is_named_by_its_whole_path(cx: &mut TestAppContext) {
        let files: Rc<[Item]> = Rc::from([Item {
            name: "src/composer/draft.rs".into(),
            description: String::new(),
        }]);
        let (_, cx) = menu(cx, SigilKind::Files, '@', files);
        cx.update(|window, _| {
            assert_eq!(
                window.find(("sigil-item", 0_usize)).label(),
                Some("src/composer/draft.rs")
            );
        });
    }

    #[gpui::test]
    fn a_long_list_scrolls_to_the_highlighted_row(cx: &mut TestAppContext) {
        let (view, cx) = menu(cx, SigilKind::Commands, '/', commands(100));
        cx.update(|window, cx| {
            let card = window.find("card").bounds();
            assert!(
                card.size.height < px(540.),
                "the list grew past its limit: {card:?}"
            );
            assert!(window.try_find(("sigil-item", 60_usize)).is_none());
            let list = view.read(cx).list.clone();
            highlight(&list, 60, window, cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let row = window.find(("sigil-item", 60_usize)).bounds();
            assert!(
                row.top() >= card.top() && row.bottom() <= card.bottom(),
                "row {row:?} is outside the menu {card:?}"
            );
            assert_eq!(list.read(cx).selected_index().map(|ix| ix.row), Some(60));
        });
    }

    #[gpui::test]
    fn listing_other_entries_goes_back_to_the_top(cx: &mut TestAppContext) {
        let (view, cx) = menu(cx, SigilKind::Commands, '/', commands(100));
        cx.update(|window, cx| {
            let list = view.read(cx).list.clone();
            highlight(&list, 60, window, cx);
            window.render_frame(cx);
            window.render_frame(cx);
            // Drawn again with the same entries, as each frame does, the list stays put.
            show(
                &list,
                SigilKind::Commands,
                '/',
                commands(100),
                60,
                window,
                cx,
            );
            window.render_frame(cx);
            assert!(window.try_find(("sigil-item", 60_usize)).is_some());
            show(&list, SigilKind::Commands, '/', commands(90), 0, window, cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find(("sigil-item", 0_usize)).is_some());
            assert!(window.try_find(("sigil-item", 60_usize)).is_none());
        });
    }

    #[gpui::test]
    fn nothing_matching_leaves_room_to_say_so(cx: &mut TestAppContext) {
        let (_, cx) = menu(cx, SigilKind::Skills, '$', Rc::from([]));
        let empty = cx.update(|window, _| window.find("card").bounds().size.height);
        let (_, cx) = menu(cx, SigilKind::Skills, '$', commands(1));
        let one = cx.update(|window, _| window.find("card").bounds().size.height);
        // The heading alone is shorter than the card with a line under it.
        assert!(empty > one - px(ROW_H), "empty {empty:?}, one row {one:?}");
        assert!(empty < one + px(ROW_H), "empty {empty:?}, one row {one:?}");
    }
}
