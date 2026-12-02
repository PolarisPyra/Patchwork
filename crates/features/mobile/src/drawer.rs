//! The app's menu, which slides in from the left over any first screen.
//!
//! It holds a search over every chat and project, the places to go, and the chats in sections as Claude's app lists them: running
//! now, pinned, then the recent ones.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::input::{Input, InputEvent, InputState};
use gpui::component::list::ListItem;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TextInputAction,
    Window, div, px,
};
use patchwork_client::{Features, Session};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::actions::{self, chat_key, project_key, title_of};
use crate::chats::{approval_badge, approval_counts, hold};
use crate::hold::{Hold, Run, on_hold};
use crate::overlay;
use crate::pull::{Pull, on_pull, pull_gap};
use crate::{CONTROL_RADIUS, TOUCH, field_box, live_dot, matches, round_button};

/// How many recent chats the menu lists.
const RECENTS: usize = 20;
/// The height of one row in the menu.
const ROW: f32 = 44.;

/// What the menu asks the app for. Each also shuts the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawerEvent {
    /// Start a chat in this project, or with `None` in no project.
    NewChat(Option<String>),
    /// Open this chat.
    OpenChat(String),
    /// Show this project's chats, or with `None` the chats in no project.
    OpenProject(Option<String>),
    /// Show the projects.
    ShowProjects,
    /// Show the approvals waiting.
    ShowApprovals,
    /// Show the archived chats.
    ShowArchived,
    /// Show the settings.
    ShowSettings,
}

/// The chats the menu lists when nothing is searched, each in one section only.
#[derive(Debug, Default, PartialEq)]
pub struct Sections<'a> {
    /// Chats running a turn now.
    pub running: Vec<&'a Chat>,
    /// Pinned chats that are not running.
    pub pinned: Vec<&'a Chat>,
    /// The rest, most recently changed first, up to [`RECENTS`].
    pub recents: Vec<&'a Chat>,
}

/// Sorts `chats` into the menu's sections; archived chats are in none.
#[must_use]
pub fn sections(chats: &[Chat]) -> Sections<'_> {
    let mut out = Sections::default();
    for chat in chats.iter().filter(|c| c.archived_at.is_none()) {
        if chat.status == ChatStatus::Running {
            out.running.push(chat);
        } else if chat.pinned {
            out.pinned.push(chat);
        } else {
            out.recents.push(chat);
        }
    }
    out.recents.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    out.recents.truncate(RECENTS);
    out
}

/// The chats that are not archived whose title holds `query`, most recently changed first.
#[must_use]
pub fn search_chats<'a>(chats: &'a [Chat], query: &str) -> Vec<&'a Chat> {
    let mut found: Vec<_> = chats
        .iter()
        .filter(|c| c.archived_at.is_none() && matches(&title_of(c), query))
        .collect();
    found.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    found
}

/// The app's menu, drawn from [`Session`].
pub struct DrawerScreen {
    /// The search field at the top.
    search: Entity<InputState>,
    /// The menu list's scroll position and pull to refresh.
    pull: Pull,
    /// Redraws the menu whenever the session changes, and as the search is typed in.
    _subscriptions: [Subscription; 2],
}

impl std::fmt::Debug for DrawerScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawerScreen").finish_non_exhaustive()
    }
}

impl DrawerScreen {
    /// Makes the menu, which draws again whenever the session changes.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search chats and projects")
                .input_action(TextInputAction::Search)
        });
        let typed = cx.subscribe_in(&search, window, |_, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => window.dismiss_virtual_keyboard(),
            InputEvent::Blur | InputEvent::Focus => {}
        });
        Self {
            search,
            pull: Pull::default(),
            _subscriptions: [cx.observe_global::<Session>(|_, cx| cx.notify()), typed],
        }
    }

    /// Clears the search, cancels any in-flight pull, and puts the keyboard away, as the menu
    /// shuts.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.pull.cancel();
        self.search
            .update(cx, |field, cx| field.set_value("", window, cx));
        if self.search.focus_handle(cx).is_focused(window) {
            window.blur(cx);
        }
        window.dismiss_virtual_keyboard();
    }
}

impl EventEmitter<DrawerEvent> for DrawerScreen {}

impl Focusable for DrawerScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

/// A section's quiet heading.
fn heading(text: &'static str, t: &Theme) -> impl IntoElement {
    div()
        .px_3()
        .pt_4()
        .pb_1()
        .text_size(px(fs_sm()))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text_muted)
        .child(text)
}

fn place(
    id: &'static str,
    glyph: IconName,
    label: &'static str,
    count: usize,
    highlight: bool,
    t: &Theme,
) -> ListItem {
    let badge = (count > 0).then(|| {
        div()
            .flex_none()
            .min_w(px(22.))
            .h(px(22.))
            .px_1p5()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if highlight {
                t.warning_soft
            } else {
                t.bg_hover
            })
            .text_size(px(fs_sm()))
            .when(highlight, |d| d.font_weight(FontWeight::SEMIBOLD))
            .text_color(if highlight { t.warning } else { t.text_muted })
            .child(count.to_string())
    });
    ListItem::new(id)
        .h(px(ROW))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(icon(glyph, 20.).text_color(t.text_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(label),
                )
                .children(badge),
        )
}

impl DrawerScreen {
    fn chat_row(
        section: &'static str,
        chat: &Chat,
        open: Option<&str>,
        pending_approvals: usize,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let id = chat.id.clone();
        let live = chat.status == ChatStatus::Running;
        let key = ElementId::from(SharedString::from(format!("drawer.{section}:{id}")));
        let item = ListItem::new(key.clone())
            .h(px(ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .when(
                open == Some(id.as_str())
                    || overlay::held(cx).as_deref() == Some(chat_key(&id).as_str()),
                |item| item.bg(crate::lit(t)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(t.text)
                            .child(title_of(chat)),
                    )
                    .children((pending_approvals > 0).then(|| approval_badge(pending_approvals, t)))
                    .children((pending_approvals == 0 && live).then(|| live_dot(key, t))),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(DrawerEvent::OpenChat(id.clone()));
            }));
        div()
            .relative()
            .child(item)
            .child(on_hold(hold(chat)))
            .into_any_element()
    }

    /// A row for a project named `name`; a tap shows its chats and a long press opens its menu
    /// beside it, lit meanwhile.
    fn project_row(
        project: Option<String>,
        name: &str,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let key = SharedString::from(format!(
            "drawer.project:{}",
            project.as_deref().unwrap_or_default()
        ));
        let lit = project
            .as_deref()
            .is_some_and(|id| overlay::held(cx).as_deref() == Some(project_key(id).as_str()));
        let item = ListItem::new(key)
            .h(px(ROW))
            .px_3()
            .rounded(px(CONTROL_RADIUS))
            .when(lit, |item| item.bg(crate::lit(t)))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(icon(IconName::FolderSimple, 20.).text_color(t.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(t.text)
                            .child(name.to_string()),
                    ),
            )
            .on_click({
                let project = project.clone();
                cx.listener(move |_, _, _, cx| {
                    cx.emit(DrawerEvent::OpenProject(project.clone()));
                })
            });
        let hold = project.map(|project| {
            let (this, name) = (cx.entity().downgrade(), name.to_string());
            let hold: Hold = Rc::new(move |at, window, cx| {
                let (this, chat_in) = (this.clone(), project.clone());
                let new_chat: Run = Rc::new(move |_, cx| {
                    let _ = this.update(cx, |_, cx| {
                        cx.emit(DrawerEvent::NewChat(Some(chat_in.clone())));
                    });
                });
                actions::project_menu(project.clone(), &name, new_chat, at, window, cx);
            });
            on_hold(hold)
        });
        div()
            .relative()
            .child(item)
            .children(hold)
            .into_any_element()
    }

    /// The search field, with a clear button while it holds text.
    fn search_field(
        &self,
        window: &Window,
        t: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        let focused = self.search.focus_handle(cx).is_focused(window);
        let typed = !self.search.read(cx).value().is_empty();
        let field = self.search.clone();
        let clear = typed.then(|| {
            div()
                .id("drawer.search.clear")
                .flex_none()
                .size(px(TOUCH))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(IconName::X, 16.).text_color(t.text_muted))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.search
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    cx.notify();
                }))
        });
        field_box(focused, t)
            .id("drawer.search")
            .rounded_full()
            .gap_2()
            .pr_0()
            .child(icon(IconName::MagnifyingGlass, 18.).text_color(t.text_muted))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.search)
                        .appearance(false)
                        .px_0()
                        .text_size(px(fs_md()))
                        .text_color(t.text),
                ),
            )
            .children(clear)
            .on_click(move |_, window, cx| {
                field.update(cx, |field, cx| field.focus(window, cx));
                window.request_virtual_keyboard();
            })
    }
}

impl Render for DrawerScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let gap = pull_gap(&mut self.pull, &t, window);
        let session = Session::get(cx);
        let query = self.search.read(cx).value().to_string();
        let chats = session.chats.list.clone();
        let open = session.chats.open.clone();
        let projects: Vec<(String, String)> = session
            .projects
            .list
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let waiting = session.approvals.list.len();
        let pending = approval_counts(&session.approvals.list);
        let archived = chats.iter().filter(|c| c.archived_at.is_some()).count();
        let loaded = session.projects.loaded;
        let mut body: Vec<AnyElement> = Vec::new();
        if query.trim().is_empty() {
            let places = [
                place(
                    "drawer.projects",
                    IconName::FolderSimple,
                    "Projects",
                    0,
                    false,
                    &t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowProjects))),
                place(
                    "drawer.approvals",
                    IconName::Bell,
                    "Approvals",
                    waiting,
                    waiting > 0,
                    &t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowApprovals))),
                place(
                    "drawer.archived",
                    IconName::Archive,
                    "Archived",
                    archived,
                    false,
                    &t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowArchived))),
            ];
            body.extend(places.into_iter().map(IntoElement::into_any_element));
            let parts = sections(&chats);
            for (name, label, list) in [
                ("running", "Running", &parts.running),
                ("pinned", "Pinned", &parts.pinned),
                ("recents", "Recents", &parts.recents),
            ] {
                if list.is_empty() {
                    continue;
                }
                body.push(heading(label, &t).into_any_element());
                for chat in list {
                    let count = pending.get(&chat.id).copied().unwrap_or(0);
                    body.push(Self::chat_row(name, chat, open.as_deref(), count, &t, cx));
                }
            }
            if chats.iter().all(|c| c.archived_at.is_some()) && loaded {
                body.push(
                    div()
                        .px_3()
                        .pt_4()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child("Your chats show here once you start one.")
                        .into_any_element(),
                );
            }
        } else {
            let found = search_chats(&chats, &query);
            let places: Vec<_> = projects
                .iter()
                .filter(|(_, name)| matches(name, &query))
                .collect();
            if !found.is_empty() {
                body.push(heading("Chats", &t).into_any_element());
                for chat in found {
                    let count = pending.get(&chat.id).copied().unwrap_or(0);
                    body.push(Self::chat_row(
                        "found",
                        chat,
                        open.as_deref(),
                        count,
                        &t,
                        cx,
                    ));
                }
            }
            if !places.is_empty() {
                body.push(heading("Projects", &t).into_any_element());
                for (id, name) in places {
                    body.push(Self::project_row(Some(id.clone()), name, &t, cx));
                }
            }
            if body.is_empty() {
                body.push(
                    div()
                        .px_3()
                        .pt_4()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child("Nothing matches.")
                        .into_any_element(),
                );
            }
        }
        let settings = round_button("drawer.settings", IconName::GearSix, "Settings", &t, cx)
            .debug_selector(|| "drawer.settings".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::ShowSettings)));
        let usage = round_button("drawer.usage", IconName::Gauge, "Usage", &t, cx)
            .debug_selector(|| "drawer.usage".into())
            .on_click(cx.listener(|_, _, window, cx| {
                if crate::compat::gate("check usage limits", Features::USAGE, window, cx) {
                    overlay::usage(window, cx);
                }
            }));
        let new_chat = Button::new("drawer.new")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(t.text)
                    .foreground(t.bg_app)
                    .hover(t.text)
                    .active(t.text_muted),
            )
            .icon(IconName::Plus)
            .label("New chat")
            .h(px(TOUCH))
            .px_4()
            .rounded_full()
            .debug_selector(|| "drawer.new".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DrawerEvent::NewChat(None))));
        let search = self.search_field(window, &t, cx);
        v_flex()
            .size_full()
            // The pull opens above the search field, so the whole menu slides down with the finger.
            .child(gap)
            .child(div().flex_none().px_3().pt_3().pb_2().child(search))
            .child(
                div()
                    .id("drawer.list")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .on_scroll(on_pull(
                        |this: &mut Self| &mut this.pull,
                        Session::reload,
                        cx,
                    ))
                    .child(
                        div()
                            .id("drawer.rows")
                            .flex_1()
                            .min_h_0()
                            .px_2()
                            .pb_2()
                            .track_scroll(self.pull.scroll())
                            .overflow_y_scroll()
                            .child(v_flex().w_full().min_h_full().children(body)),
                    )
                    .vertical_scrollbar(self.pull.scroll()),
            )
            .child(
                // Round Settings and Usage buttons on the left, and the New chat pill across from
                // them.
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_3()
                    .items_center()
                    .gap_2()
                    .child(settings)
                    .child(usage)
                    .children(crate::dev_tag(&t))
                    .child(div().flex_1())
                    .child(new_chat),
            )
    }
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};

    use super::{RECENTS, search_chats, sections};

    fn chat(id: &str, updated_at: u64) -> Chat {
        Chat {
            id: id.to_string(),
            project_id: Some("p".to_string()),
            title: id.to_string(),
            agent: "claude".to_string(),
            model: None,
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status: ChatStatus::Idle,
            position: 0,
            created_at: 0,
            updated_at,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
        }
    }

    fn ids(list: &[&Chat]) -> Vec<String> {
        list.iter().map(|c| c.id.clone()).collect()
    }

    #[test]
    fn each_chat_is_in_one_section_and_archived_ones_in_none() {
        let mut running = chat("running", 1);
        running.status = ChatStatus::Running;
        running.pinned = true;
        let mut pinned = chat("pinned", 2);
        pinned.pinned = true;
        let mut gone = chat("gone", 9);
        gone.archived_at = Some(10);
        let chats = vec![running, pinned, chat("old", 3), chat("new", 8), gone];
        let parts = sections(&chats);
        assert_eq!(ids(&parts.running), ["running"]);
        assert_eq!(ids(&parts.pinned), ["pinned"]);
        assert_eq!(ids(&parts.recents), ["new", "old"]);
    }

    #[test]
    fn recents_stop_at_their_limit() {
        let chats: Vec<_> = (0..RECENTS as u64 + 5)
            .map(|n| chat(&n.to_string(), n))
            .collect();
        assert_eq!(sections(&chats).recents.len(), RECENTS);
    }

    #[test]
    fn search_finds_titles_in_any_case_and_skips_the_archive() {
        let mut gone = chat("Fix build", 5);
        gone.archived_at = Some(6);
        let chats = vec![chat("Fix tests", 1), chat("Write docs", 2), gone];
        assert_eq!(ids(&search_chats(&chats, "fix")), ["Fix tests"]);
    }

    #[gpui::test]
    fn pulling_down_in_the_sidebar_opens_the_gap_and_refreshes(cx: &mut gpui::TestAppContext) {
        use gpui::{
            AppContext as _, Bounds, InputEvent as _, Modifiers, Point, ScrollDelta, ScrollEvent,
            ScrollSource, TouchPhase, WindowBounds, WindowOptions, point, px, size,
        };
        use patchwork_client::Session;
        use patchwork_design_theme::Theme;

        use super::DrawerScreen;

        let (window, drawer) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(700.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                cx.new(|cx| DrawerScreen::new(window, cx))
            })
            .expect("a test window")
        });
        let draw = |cx: &mut gpui::TestAppContext| {
            cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
                .expect("the window is open");
            cx.run_until_parked();
        };
        let scroll = |cx: &mut gpui::TestAppContext, phase: TouchPhase, dy: f32| {
            cx.update_window(window, |_, window, cx| {
                let event = ScrollEvent {
                    position: point(px(160.), px(260.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    modifiers: Modifiers::none(),
                    touch_phase: phase,
                    source: ScrollSource::Touch,
                };
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .expect("the window is open");
            draw(cx);
        };

        draw(cx);
        assert_eq!(drawer.read_with(cx, |d, _| d.pull.shown()), 0.);
        assert!(!drawer.read_with(cx, |d, _| d.pull.is_refreshing()));

        // A pull interrupted by closing the drawer cancels without starting a refresh.
        scroll(cx, TouchPhase::Started, 0.);
        scroll(cx, TouchPhase::Moved, 80.);
        assert!(drawer.read_with(cx, |d, _| d.pull.shown()) > 0.);
        cx.update_window(window, |_, window, cx| {
            drawer.update(cx, |d, cx| d.reset(window, cx));
        })
        .expect("the window is open");
        assert!(!drawer.read_with(cx, |d, _| d.pull.is_refreshing()));

        // A full pull down past the top even with no chats loaded opens the gap and refreshes.
        scroll(cx, TouchPhase::Started, 0.);
        scroll(cx, TouchPhase::Moved, 180.);
        assert!(drawer.read_with(cx, |d, _| d.pull.shown()) >= 64.);
        scroll(cx, TouchPhase::Ended, 0.);
        assert!(drawer.read_with(cx, |d, _| d.pull.is_refreshing()));
    }
}
