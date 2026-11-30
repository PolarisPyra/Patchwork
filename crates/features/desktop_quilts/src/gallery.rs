//! The gallery: every quilt as a card with its picture or as a row, filtered by kind and by
//! where it was made, searched, and grouped with the pinned first, then by project, with tiles
//! that start a chat making a new one.

// Rust guideline compliant 2026-11-29

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::input::Input;
use gpui::component::menu::{ContextMenu, ContextMenuExt as _};
use gpui::component::skeleton::Skeleton;
use gpui::component::tab::{Tab, TabBar};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Div, Pixels, canvas, point, FontWeight, ObjectFit, Role, SharedString,
    div, img, prelude::*, px,
};
use patchwork_client::local::core::quilts::{Quilt, QuiltKind};

use super::patch::{Act, patch};
use super::layout::kind_icon;
use super::catalog::{QuiltsPage, Place};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{
    Theme, fs_lg, fs_md, fs_sm, fs_xxl, radius, radius_sm, tabular_figures, theme,
};
use patchwork_design_text::format_relative;
use patchwork_design_icons::icon;

/// A card's width; its picture is 16 by 10, as the pictures are taken.
const CARD_WIDTH: f32 = 320.;

/// The group a card's picture and its border hover as.
const PICTURE: &str = "quilt-picture";

/// How long a kind's quilts stay lit after its tile is picked.
const FLASH: Duration = Duration::from_secs(1);

/// The room left above the first of a kind's quilts when the gallery scrolls to it.
const SCROLL_MARGIN: f32 = 24.;

impl QuiltsPage {
    /// The title, the search, and the switch between cards and rows.
    fn top(&self, sad: bool, cx: &mut Context<Self>) -> Div {
        let grid = self.grid;
        let subtle = theme(cx).text_subtle;
        div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                patchwork_design_theme::button("quilts-patch")
                    .text()
                    .accessibility_label("Patch, wave hello")
                    .h_auto()
                    .p_0()
                    .flex_none()
                    .rounded(px(radius()))
                    .child(patch(self.patch, sad, 104.))
                    .on_click(cx.listener(|this, _, _, cx| this.play(Act::Wave, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(fs_xxl()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Quilts"),
            )
            .child(
                Input::new(&self.search)
                    .w_80()
                    .prefix(
                        div()
                            .text_color(subtle)
                            .child(icon(IconName::MagnifyingGlass, 14.)),
                    )
                    .aria_label("Search quilts"),
            )
            .child(
                patchwork_design_theme::button("quilts-layout")
                    .ghost()
                    .small()
                    .icon(if grid {
                        IconName::ListBullets
                    } else {
                        IconName::Square
                    })
                    .accessibility_label(if grid {
                        "Show as list"
                    } else {
                        "Show as cards"
                    })
                    .tooltip(if grid {
                        "Show as list"
                    } else {
                        "Show as cards"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_grid(!grid, cx))),
            )
    }

    /// A row of tabs named `name`, the one at `at` picked, each picking its value with `pick`.
    fn tab_row<T: Clone + 'static>(
        &self,
        name: &'static str,
        options: Vec<(String, T)>,
        at: usize,
        pick: fn(&mut Self, T, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> TabBar {
        let (labels, values): (Vec<String>, Vec<T>) = options.into_iter().unzip();
        TabBar::new(SharedString::from(format!("quilts-{name}")))
            .pill()
            .selected_index(at)
            .children(labels.into_iter().map(|label| Tab::new().label(label)))
            .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                if let Some(value) = values.get(*ix) {
                    pick(this, value.clone(), cx);
                }
            }))
    }

    /// All, then each kind there is a quilt of.
    fn filters(&self, cx: &mut Context<Self>) -> TabBar {
        let kinds: Vec<(String, Option<QuiltKind>)> = std::iter::once(("All".to_owned(), None))
            .chain(
                QuiltKind::ALL
                    .into_iter()
                    .filter(|k| self.list.iter().any(|a| a.kind == *k))
                    .map(|k| (k.label().to_owned(), Some(k))),
            )
            .collect();
        let at = kinds
            .iter()
            .position(|(_, k)| *k == self.filter)
            .unwrap_or(0);
        self.tab_row("Kinds", kinds, at, Self::set_filter, cx)
    }

    /// Everywhere, the chat open when the page opened, then each project there is a quilt
    /// from; None when there is only everywhere.
    fn places(&self, cx: &mut Context<Self>) -> Option<TabBar> {
        let mut places = vec![("Everywhere".to_owned(), Place::All)];
        if self
            .came_from
            .as_ref()
            .is_some_and(|c| self.list.iter().any(|a| &a.chat_id == c))
        {
            places.push(("This chat".to_owned(), Place::Chat));
        }
        let mut projects: Vec<(String, Place)> = Vec::new();
        for a in &self.list {
            if let Some((id, name)) = self.projects.get(&a.chat_id)
                && !projects
                    .iter()
                    .any(|(_, p)| *p == Place::Project(id.clone()))
            {
                projects.push((name.clone(), Place::Project(id.clone())));
            }
        }
        projects.sort_by_key(|(name, _)| name.to_lowercase());
        places.extend(projects);
        if places.len() < 2 {
            return None;
        }
        let at = places
            .iter()
            .position(|(_, p)| *p == self.place)
            .unwrap_or(0);
        Some(self.tab_row("Places", places, at, Self::set_place, cx))
    }

    /// The tiles for docs, decks, sheets, designs, dashboards and boards, each going to its
    /// quilts (`QuiltKind::tile`); one with none is dimmed and goes nowhere.
    fn kind_tiles(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let border = t.border;
        let tiles = QuiltKind::MADE_NEW.into_iter().map(|kind| {
            let count = self
                .list
                .iter()
                .filter(|a| a.kind.tile() == Some(kind))
                .count();
            let label = match count {
                0 => format!("{}, none yet", kind.label()),
                1 => format!("{}, 1 quilt", kind.label()),
                n => format!("{}, {n} quilts", kind.label()),
            };
            patchwork_design_theme::button(SharedString::from(format!(
                "quilts-kind-{}",
                kind.name()
            )))
            .ghost()
            .accessibility_label(label)
            .flex_1()
            .flex_shrink(1.)
            .min_w(px(150.))
            .h(px(120.))
            .p_0()
            .text_color(t.text)
            .rounded(px(radius()))
            .border_1()
            .border_color(border)
            .bg(t.bg_panel)
            .when(count == 0, |b| b.opacity(0.5))
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(
                        div()
                            .text_color(t.text_muted)
                            .child(icon(kind_icon(kind), 32.)),
                    )
                    .child(div().text_size(px(fs_lg())).child(kind.label())),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered {
                    this.play(Act::Sew, cx);
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.go_to_kind(kind, cx)))
        });
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .text_size(px(fs_lg()))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Jump to"),
            )
            .child(
                div()
                    .id("quilts-kinds")
                    .role(Role::Group)
                    .aria_label("Jump to a kind")
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .children(tiles),
            )
    }

    /// A quilt's picture for the theme's darkness, a skeleton while it is taken, or its kind's
    /// icon. A picture not taken yet for the theme is asked for, as when the theme changed.
    fn picture(&self, quilt: &Quilt, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let frame = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(t.text_subtle);
        let (id, n, dark) = (&quilt.id, quilt.versions, t.is_dark());
        let taken = self
            .thumbs
            .read(cx)
            .get(id, n, dark)
            .map(Option::<&std::path::PathBuf>::cloned);
        if taken.is_none() && quilt.kind.drawn() {
            self.thumbs
                .update(cx, |thumbs, cx| thumbs.want(id, n, dark, cx));
        }
        match taken {
            // The picture keeps the frame's corners, which clipping alone does not.
            Some(Some(path)) => img(path)
                .size_full()
                .rounded(px(radius()))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            // The picture is being taken: a placeholder of its shape stands in.
            None if quilt.kind.drawn() => Skeleton::new()
                .size_full()
                .rounded(px(radius()))
                .into_any_element(),
            _ => frame
                .child(icon(kind_icon(quilt.kind), 28.))
                .into_any_element(),
        }
    }

    /// A quilt as a card: its picture, title, kind and when it changed.
    fn card(&self, quilt: &Quilt, t: &Theme, cx: &mut Context<Self>) -> ContextMenu<Button> {
        let (hover, border) = (t.border_strong, t.border);
        let (lit, accent) = (self.lit(quilt), t.accent);
        let id = quilt.id.clone();
        patchwork_design_theme::button(SharedString::from(format!("quilt-{}", quilt.id)))
            .text()
            .accessibility_label(quilt.title.clone())
            .role(Role::ListItem)
            .relative()
            .child(spot(&self.spots, &quilt.id))
            .w(px(CARD_WIDTH))
            .h_auto()
            .p_0()
            .text_color(t.text)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .group(PICTURE)
                            .relative()
                            .w(px(CARD_WIDTH))
                            .h(px(CARD_WIDTH * 10. / 16.))
                            .overflow_hidden()
                            .rounded(px(radius()))
                            .bg(t.bg_editor)
                            .child(self.picture(quilt, t, cx))
                            // The border is drawn over the picture, so the picture's edge never shows past
                            // its curve at the corners.
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .rounded(px(radius()))
                                    .map(|d| {
                                        if lit {
                                            d.border_1().border_color(accent)
                                        } else {
                                            d.border_1()
                                                .border_color(border)
                                                .group_hover(PICTURE, move |s| {
                                                    s.border_color(hover)
                                                })
                                        }
                                    }),
                            )
                            .when(quilt.pinned, |d| {
                                d.child(pin_marker(t).absolute().top_2().right_2())
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(fs_lg()))
                                    .child(quilt.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(fs_md()))
                                    .text_color(t.text_muted)
                                    .font_features(tabular_figures())
                                    .child(format!(
                                        "{} · {}",
                                        quilt.kind.label(),
                                        format_relative(quilt.updated_at)
                                    )),
                            ),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
            .map(|b| self.with_menu(b, quilt, cx))
    }

    /// `item` with the quilt's menu on a right click, and its state said.
    fn with_menu(
        &self,
        item: Button,
        quilt: &Quilt,
        cx: &mut Context<Self>,
    ) -> ContextMenu<Button> {
        let (this, id, pinned) = (cx.entity().downgrade(), quilt.id.clone(), quilt.pinned);
        item.when(pinned, |b| {
            b.accessibility_label(format!("{}, pinned", quilt.title))
        })
        .context_menu(move |menu, _, _| Self::quilt_menu(&this, &id, pinned, menu))
    }

    /// A quilt as a row: its icon, title, kind, chat and when it changed.
    fn row(&self, quilt: &Quilt, t: &Theme, cx: &mut Context<Self>) -> ContextMenu<Button> {
        let lit = self.lit(quilt);
        let id = quilt.id.clone();
        let chat = self.chats.get(&quilt.chat_id).cloned().unwrap_or_default();
        let cell = |text: String, width: f32| {
            div()
                .flex_none()
                .w(px(width))
                .truncate()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(text)
        };
        patchwork_design_theme::button(SharedString::from(format!("quilt-{}", quilt.id)))
            .ghost()
            .accessibility_label(quilt.title.clone())
            .role(Role::ListItem)
            .relative()
            .child(spot(&self.spots, &quilt.id))
            .px_2p5()
            .h_10()
            .rounded(px(radius_sm()))
            .border_b_1()
            .border_color(t.border)
            .text_color(t.text)
            .when(lit, |d| d.bg(t.bg_selected_muted))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.text_muted)
                            .child(icon(kind_icon(quilt.kind), 16.)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .child(quilt.title.clone()),
                    )
                    .when(quilt.pinned, |d| d.child(pin_marker(t)))
                    .child(cell(quilt.kind.label().to_owned(), 90.))
                    .child(cell(chat, 200.))
                    .child(cell(format_relative(quilt.updated_at), 80.)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
            .map(|b| self.with_menu(b, quilt, cx))
    }

    /// Whether `quilt` is counted under the tile just picked.
    fn lit(&self, quilt: &Quilt) -> bool {
        self.flash
            .is_some_and(|(kind, _)| quilt.kind.tile() == Some(kind))
    }

    /// Scrolls to the first quilt shown under the tile `kind` and lights all of them for a
    /// moment; does nothing when none is shown.
    fn go_to_kind(&mut self, kind: QuiltKind, cx: &mut Context<Self>) {
        let first = self
            .sections(cx)
            .into_iter()
            .flat_map(|(_, list)| list)
            .find(|a| a.kind.tile() == Some(kind));
        let Some(first) = first else {
            return;
        };
        if let Some(spot) = self.spots.borrow().get(&first.id) {
            let scroll = &self.gallery_scroll;
            let (view, offset) = (scroll.bounds(), scroll.offset());
            let lowest = -scroll.max_offset().y;
            let y =
                (offset.y - (spot.top() - view.top()) + px(SCROLL_MARGIN)).clamp(lowest, px(0.));
            scroll.set_offset(point(offset.x, y));
        }
        let since = Instant::now();
        self.flash = Some((kind, since));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FLASH).await;
            let _ = this.update(cx, |this, cx| {
                if this.flash.is_some_and(|(_, at)| at == since) {
                    this.flash = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The quilts shown in groups, each with its heading: the pinned first, then each
    /// project's, then those from chats in no project.
    fn sections(&self, cx: &App) -> Vec<(String, Vec<Quilt>)> {
        let mut sections: Vec<(String, Vec<Quilt>)> = Vec::new();
        let mut put =
            |heading: &str, a: &Quilt| match sections.iter_mut().find(|(h, _)| h == heading) {
                Some((_, list)) => list.push(a.clone()),
                None => sections.push((heading.to_owned(), vec![a.clone()])),
            };
        let shown = self.matching(cx);
        for a in shown.iter().filter(|a| a.pinned) {
            put("Pinned", a);
        }
        for a in shown.iter().filter(|a| !a.pinned) {
            if let Some((_, name)) = self.projects.get(&a.chat_id) {
                put(name, a);
            }
        }
        for a in shown
            .iter()
            .filter(|a| !a.pinned && !self.projects.contains_key(&a.chat_id))
        {
            put("Other chats", a);
        }
        sections
    }

    /// The gallery: its top, the tiles, the filters, and the quilts.
    pub(super) fn gallery(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let sections = self.sections(cx);
        let headed = sections.len() > 1;
        let sad = sections.is_empty() && !self.list.is_empty();
        let body = if sections.is_empty() {
            Empty::new()
                .py_12()
                .header(
                    EmptyHeader::new()
                        .title(EmptyTitle::new().child(empty_title(self.list.is_empty()))),
                )
                .into_any_element()
        } else {
            let groups: Vec<Div> = sections
                .into_iter()
                .enumerate()
                .map(|(i, (heading, shown))| {
                    let items: Vec<ContextMenu<Button>> = shown
                        .iter()
                        .map(|a| {
                            if self.grid {
                                self.card(a, t, cx)
                            } else {
                                self.row(a, t, cx)
                            }
                        })
                        .collect();
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .when(headed, |d| {
                            d.child(
                                div()
                                    .id(("quilts-heading", i))
                                    .role(Role::Heading)
                                    .text_size(px(fs_lg()))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(heading.clone()),
                            )
                        })
                        .child(
                            div()
                                .id(("quilts-items", i))
                                .role(Role::List)
                                .aria_label(if headed { heading } else { "Quilts".to_owned() })
                                .flex()
                                .when(self.grid, |d| d.flex_wrap().gap_5())
                                .when(!self.grid, gpui::Styled::flex_col)
                                .children(items),
                        )
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_7()
                .children(groups)
                .into_any_element()
        };
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("quilts-gallery")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.gallery_scroll)
                    .child(
                        div()
                            .px_8()
                            .py_7()
                            .flex()
                            .flex_col()
                            .gap_6()
                            .child(self.top(sad, cx))
                            .child(self.kind_tiles(t, cx))
                            .when(!self.list.is_empty(), |d| {
                                d.child(self.filters(cx)).children(self.places(cx))
                            })
                            .child(body),
                    ),
            )
            .vertical_scrollbar(&self.gallery_scroll)
            .into_any_element()
    }
}

/// The gallery's placeholder when it shows no quilts: none made, or none match the filters.
fn empty_title(none_made: bool) -> &'static str {
    if none_made {
        "No quilts yet"
    } else {
        "No quilts match"
    }
}

/// Notes where the card or row it is put in was drawn, under `id` in `spots`.
fn spot(spots: &Rc<RefCell<HashMap<String, Bounds<Pixels>>>>, id: &str) -> impl IntoElement {
    let (spots, id) = (Rc::clone(spots), id.to_owned());
    canvas(
        move |bounds, _, _| {
            spots.borrow_mut().insert(id, bounds);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The mark of a pinned quilt.
fn pin_marker(t: &Theme) -> Div {
    div()
        .flex_none()
        .p_1()
        .rounded(px(radius_sm()))
        .bg(t.bg_panel)
        .text_color(t.text_muted)
        .child(icon(IconName::PushPin, 12.))
}

#[cfg(test)]
mod tests {
    use super::empty_title;

    #[test]
    fn the_empty_gallery_says_why() {
        assert_eq!(empty_title(true), "No quilts yet");
        assert_eq!(empty_title(false), "No quilts match");
    }
}
