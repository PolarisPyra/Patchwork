use crate::window::Workspace;
use quilt::button::ButtonCustomVariant;
use quilt::button::ButtonVariants as _;
use quilt::tab::{Tab, TabBar};
use quilt::Sizable as _;
use patchwork_ui::icons::Spinner;
use patchwork_client::AppState;
use std::sync::Arc;
use patchwork_ui::logos::agent_logo;
use gpui::{
    AnyElement, Bounds, ClickEvent, DragMoveEvent, MouseButton, Pixels, Role, SharedString, Window,
    div, prelude::*, px,
};
use quilt::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use patchwork_client::local::core::chats::{ApprovalStatus, Chat};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_sm, radius};
use patchwork_ui::text::display_title;
use patchwork_ui::icons::icon;

use crate::chat::panes::{PaneId, TabDrag, Zone};
use crate::chat::window::MenuTarget as Target;
use patchwork_ui::chat::chat_drag::TAB_WIDTH;
use crate::chat::window::is_working;

/// The strip's height. Its tabs are 16px shorter, inset in it.
pub const STRIP_HEIGHT: f32 = 48.;

impl Workspace {
    /// Opens chat `id` in a new tab after the others.
    pub(crate) fn open_in_new_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        self.new_tab = true;
        self.open_chat(id, cx);
    }

    /// Starts a task in `project` in a new tab after the others.
    pub(crate) fn new_task_tab(
        &mut self,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_tab = true;
        self.new_chat_in(project, None, window, cx);
        self.new_tab = false;
    }

    /// Gives the open chat a tab in the focused pane when it has none. It takes over `replace`'s
    /// tab when that pane has it and it is not `new`, and else goes last.
    pub(crate) fn keep_tab(&mut self, replace: Option<&str>, new: bool) {
        let Some(open) = self.chat.as_ref() else {
            return;
        };
        let new = new
            || open.parent.is_some()
            || replace
                .and_then(|id| self.core.chat_as_held(id))
                .is_some_and(|(previous, _)| previous.project_id != open.project_id);
        let id = open.id.clone();
        let replace = replace.map(str::to_owned);
        let layout = self.layout_mut();
        if let Some(pane) = layout.pane_of(&id).and_then(|p| layout.pane_mut(p)) {
            pane.shown = Some(id);
            return;
        }
        let pane = layout.focused_pane();
        let slot = replace.and_then(|r| pane.tabs.iter().position(|t| *t == r));
        match slot {
            Some(at) if !new => pane.tabs[at].clone_from(&id),
            _ => pane.tabs.push(id.clone()),
        }
        pane.shown = Some(id);
    }

    /// Takes chat `id` out of the tabs. Its pane shows its neighbour instead, and a pane left with
    /// no tabs closes; the open chat's last tab closes the chat when no other pane is left.
    pub(crate) fn close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((key, pane_id)) = self
            .layouts
            .iter()
            .find_map(|(k, l)| l.pane_of(id).map(|p| (k.clone(), p)))
        else {
            return;
        };
        let open = self.chat.as_ref().is_some_and(|c| c.id == id);
        let Some(layout) = self.layouts.get(&key) else {
            return;
        };
        let Some(tabs) = layout.pane(pane_id).map(|p| p.tabs.clone()) else {
            return;
        };
        let focused = layout.focused == pane_id;
        let at = tabs.iter().position(|t| t == id).unwrap_or(0);
        // The tab after it, or else the one before, that is still in the task list.
        let next = {
            let (before, after) = tabs.split_at(at);
            after
                .iter()
                .skip(1)
                .chain(before.iter().rev())
                .find(|t| self.listed(t, cx))
                .cloned()
        };
        let Some(layout) = self.layouts.get_mut(&key) else {
            return;
        };
        let Some(pane) = layout.pane_mut(pane_id) else {
            return;
        };
        pane.tabs.remove(at);
        pane.pinned.remove(id);
        let closed = id.to_owned();
        if pane.shown.as_deref() == Some(id) {
            pane.shown.clone_from(&next);
            if pane.view.as_ref().and_then(|v| v.chat_id()) == Some(id) {
                pane.view = None;
            }
        }
        let empty = pane.tabs.is_empty() && layout.panes.len() > 1;
        if empty {
            layout.remove(pane_id);
        }
        self.remember_closed(&closed);
        if focused && (open || empty) {
            match next.filter(|_| !empty) {
                Some(next) => self.open_chat(&next, cx),
                None => self.show_focused_pane(cx),
            }
        }
        cx.notify();
    }

    pub(crate) fn show_focused_pane(&mut self, cx: &mut Context<Self>) {
        let pane = self.layout_mut().focused_pane();
        let (shown, slot) = (pane.shown.clone(), pane.view.take());
        match shown {
            Some(shown) => {
                self.open_chat(&shown, cx);
                if let Some(slot) = slot {
                    self.restore_view(slot);
                }
            }
            None => self.close_chat(cx),
        }
    }

    /// Whether chat `id` is in the task list and not archived.
    pub(crate) fn listed(&self, id: &str, cx: &gpui::App) -> bool {
        AppState::get(cx)
            .chats
            .iter()
            .any(|c| c.id == id && c.archived_at.is_none())
    }

    /// The project whose tabs show: the open chat's, or else the one picked for a new task.
    pub(crate) fn tabs_project(&self, cx: &gpui::App) -> Option<String> {
        match &self.chat {
            Some(chat) => chat.project_id.clone(),
            None => AppState::get(cx).settings.window.active_project_id.clone(),
        }
    }

    /// The chats of `tabs` still in the task list, in order.
    pub(crate) fn tab_chats<'a>(
        &'a self,
        tabs: &'a [String],
        chats: &'a [Arc<Chat>],
    ) -> impl Iterator<Item = &'a Chat> + 'a {
        tabs.iter()
            .filter_map(|id| chats.iter().find(|c| c.id == *id))
            .map(AsRef::as_ref)
            .filter(|c| c.archived_at.is_none())
    }

    /// The tasks of `project` in the task list that have no tab, in its order.
    pub(crate) fn untabbed_tasks<'a>(
        &'a self,
        project: Option<&str>,
        cx: &'a gpui::App,
    ) -> Vec<&'a Chat> {
        AppState::get(cx)
            .chats
            .iter()
            .map(AsRef::as_ref)
            .filter(|c| {
                c.archived_at.is_none()
                    && c.parent.is_none()
                    && c.project_id.as_deref() == project
                    && !self.has_tab(&c.id)
            })
            .collect()
    }
}

/// The tab right-clicked this frame.
type Pressed = Rc<RefCell<Option<String>>>;
/// Where a strip lay at the last move of a drag over it.
type StripBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

/// In a single open chat the strip can sit beside the cached chat view. GPUI
/// refreshes all nested views when a cached ancestor redraws, even on a text delta.
pub(crate) fn separate_strip(w: &Workspace) -> bool {
    w.chat.is_some()
        && w.layouts
            .get(&None)
            .is_none_or(|layout| layout.panes.len() == 1)
}

pub(crate) fn panel_strip(
    w: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let pane = w.shown_layout(cx).focused;
    let scheme = super::backdrop::chat_scheme(w, cx);
    let _scope = scheme.map(patchwork_ui::InScheme::enter);
    let t = *patchwork_ui::theme(cx);
    let strip = div()
        .w_full()
        .min_w_0()
        .children(tab_strip(w, pane, &t, cx));
    match scheme {
        Some(scheme) => patchwork_ui::in_scheme(scheme, strip).into_any_element(),
        None => strip.into_any_element(),
    }
}

/// The strip of pane `pane`'s tabs: Quilt's tab bar, with the button that adds one before them.
///
/// A pane alone shows it while a chat is open or it has tabs; one of several always does. The
/// top-right pane's ends with the layout button.
pub fn tab_strip(
    w: &Workspace,
    pane: PaneId,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let layout = w.layouts.get(&None)?;
    let (focused, alone) = (layout.focused == pane, layout.panes.len() == 1);
    let corner = layout.maximized.unwrap_or_else(|| layout.root.top_right()) == pane;
    let ids = &layout.pane(pane)?.tabs;
    let pinned_tabs = &layout.pane(pane)?.pinned;
    let chats = Arc::clone(&AppState::get(cx).chats);
    let project = layout
        .pane(pane)
        .and_then(|p| p.shown.as_ref())
        .and_then(|id| chats.iter().find(|c| c.id == *id))
        .map_or_else(|| w.tabs_project(cx), |c| c.project_id.clone());
    let tabs: Vec<&Chat> = w.tab_chats(ids, &chats).collect();
    if alone && w.chat.is_none() && tabs.is_empty() {
        return None;
    }
    let open = if focused {
        w.chat.as_ref().map(|c| c.id.clone())
    } else {
        layout.pane(pane).and_then(|p| p.shown.clone())
    };
    let count = tabs.len();
    let selected = tabs
        .iter()
        .position(|c| open.as_deref() == Some(c.id.as_str()));
    let broadcast = focused && w.broadcasting && !alone;
    let maximized = layout.maximized.is_some();
    let add = patchwork_ui::button(SharedString::from(format!("chat-tab-add-{pane}")))
        // As tall as a tab, quiet until pointed at, and never lit in the accent while its menu
        // is open.
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(t.text_muted)
                .hover_foreground(t.text)
                .hover(t.bg_hover)
                .active(t.bg_hover),
        )
        .with_size(quilt::Size::Medium)
        .icon(IconName::Plus)
        .accessibility_label("Add a tab")
        .dropdown_menu(pick_menu(menu_of(Target::Tabs(project), cx)));
    // The tab right-clicked this frame, which the strip's menu is for; none for the strip itself.
    let pressed: Pressed = Rc::default();
    // Where the strip lay at the last move of a drag, so the last tab knows the empty stretch
    // after it.
    let strip_bounds: StripBounds = Rc::default();
    let bar = TabBar::new(SharedString::from(format!("chat-tabs-{pane}")))
        .with_size(quilt::Size::Size(px(STRIP_HEIGHT)))
        .max_width(px(TAB_WIDTH))
        // The box around it paints the bar, so a tab held over it can light it up.
        .bg(gpui::transparent_black())
        .cards()
        .pl_2()
        .when_some(selected, TabBar::selected_index)
        .children(tabs.into_iter().enumerate().map(|(i, chat)| {
            // The side of this tab a dragged one would land on, if it is over it.
            let drop_here = w
                .tab_drop
                .as_ref()
                .filter(|(id, _)| cx.has_active_drag() && *id == chat.id)
                .map(|(_, after)| *after);
            let on = selected == Some(i);
            let pinned = pinned_tabs.contains(&chat.id);
            tab(
                chat,
                (on, drop_here, pinned),
                (i, count),
                (&pressed, &strip_bounds),
                t,
                cx,
            )
        }))
        .prefix(div().flex_none().child(add))
        .suffix(
            div()
                .flex()
                .min_w_0()
                .flex_shrink(1.)
                .items_center()
                .gap_1()
                .px_2()
                .when(broadcast, |s| s.child(broadcast_pill(t, cx)))
                .when(corner && maximized, |s| s.child(restore_button(cx)))
                .when(corner, |s| s.child(layouts_button(cx))),
        );
    // The app's own surface, as the title bar above is: solid over a backdrop, and dark enough
    // that the shown tab's card and the titles read clearly on it.
    let strip_bg = t.bg_app;
    let drop_bg = strip_bg.blend(t.bg_hover);
    let strip = div()
        .id(SharedString::from(format!("chat-tab-strip-{pane}")))
        .flex_none()
        .min_w_0()
        .overflow_hidden()
        .bg(strip_bg)
        .border_b_1()
        .border_color(t.border)
        .drag_over::<TabDrag>(move |s, _, _, _| s.bg(drop_bg))
        .on_drag_move::<TabDrag>(move |e, _, _| strip_bounds.set(Some(e.bounds)))
        .on_drop(cx.listener(move |w, drag: &TabDrag, _, cx| {
            // Past the last tab, it lands where the line showed.
            match w.tab_drop.take() {
                Some((onto, after)) => w.drop_tab_beside(&drag.chat, &onto, after, cx),
                None => w.dock_tab(&drag.chat, pane, Zone::Middle, cx),
            }
        }))
        .child(bar);
    let this = cx.weak_entity();
    let strip = strip.context_menu(move |menu, window, cx| {
        let target = strip_target(pane, pressed.borrow_mut().take());
        match this.upgrade() {
            Some(this) => Workspace::context_menu(&this, target, menu, window, cx),
            None => menu,
        }
    });
    Some(strip.into_any_element())
}

/// What a right-click on pane `pane`'s strip is about: the tab it pressed, else the pane.
fn strip_target(pane: PaneId, tab: Option<String>) -> Target {
    tab.map_or(Target::Pane(pane), Target::Chat)
}

/// A menu builder that fills the kit's menu with `target`'s items from window `W`.
fn menu_of(
    target: Target,
    cx: &Context<Workspace>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let this = cx.weak_entity();
    move |menu, window, cx| match this.upgrade() {
        Some(this) => Workspace::context_menu(&this, target.clone(), menu, window, cx),
        None => menu,
    }
}

/// `build`'s menu with the roomy rows and the height of Settings' pickers, for a long list to
/// pick from.
fn pick_menu(
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    // After `build`, whose own width would otherwise win.
    move |menu, window, cx| {
        build(menu, window, cx)
            .min_w(px(260.))
            .max_w(px(380.))
            .max_h(px(360.))
            .scrollable(true)
    }
}

/// The button at the right of the top-right pane's tabs that lays the panes out as a preset.
fn layouts_button(cx: &mut Context<Workspace>) -> impl IntoElement {
    patchwork_ui::button("chat-layouts")
        .ghost()
        .with_size(quilt::Size::Medium)
        .icon(IconName::SquareGridFour)
        .accessibility_label("Layouts")
        .dropdown_menu(menu_of(Target::Layouts, cx))
}

/// The mark on the focused pane's tabs while each message goes to every pane, that turns it off.
fn broadcast_pill(t: &Theme, cx: &mut Context<Workspace>) -> impl IntoElement {
    // Outlined in the accent, the hover fill on hover.
    let look = ButtonCustomVariant::new(cx)
        .color(t.accent)
        .foreground(t.accent_text)
        .hover(t.bg_hover)
        .active(t.bg_hover);
    patchwork_ui::button("chat-broadcast")
        .custom(look)
        .accessibility_label("Sending to every pane. Stop")
        .min_w_0()
        .flex_shrink(1.)
        .h_6()
        .px_2()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.accent)
        .bg(gpui::transparent_black())
        .text_color(t.accent_text)
        .child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_sm()))
                .child(icon(IconName::PaperPlaneRight, 12.).flex_none())
                .child(div().min_w_0().truncate().child("To every pane"))
                .child(icon(IconName::X, 10.).flex_none()),
        )
        .on_click(cx.listener(|w, _, _, cx| w.toggle_broadcast(cx)))
}

/// The button beside the layout button while one pane shows alone, that shows every pane again.
fn restore_button(cx: &mut Context<Workspace>) -> impl IntoElement {
    patchwork_ui::button("chat-restore-panes")
        .ghost()
        .with_size(quilt::Size::Medium)
        .icon(IconName::ArrowsInSimple)
        .accessibility_label("Show all panes")
        .flex_none()
        .on_click(cx.listener(|w, _, _, cx| w.toggle_maximized(cx)))
}

/// One tab: the agent's logo, a spinner while it replies, or a shield while it waits for an
/// answer, the title, and its close button.
///
/// Right-click opens the chat's menu, as on its row in the task list, and a double-click shows
/// its pane alone. A tab dropped on it goes before it; one held over it a moment shows it.
///
/// `on` is whether it is its pane's shown tab, and `drop_here` whether a dragged tab would land
/// before it; `i` of `count` is its place.
fn tab(
    chat: &Chat,
    (on, drop_here, pinned): (bool, Option<bool>, bool),
    (i, count): (usize, usize),
    (pressed, strip_bounds): (&Pressed, &StripBounds),
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Tab {
    let title = display_title(&chat.title);
    let title = if title.trim().is_empty() {
        "New chat".to_owned()
    } else {
        title
    };
    let (id, close_id, menu_id) = (chat.id.clone(), chat.id.clone(), chat.id.clone());
    let pressed = Rc::clone(pressed);
    let strip_bounds = Rc::clone(strip_bounds);
    let last = i + 1 == count;
    let (onto, hover_id, accent) = (chat.id.clone(), chat.id.clone(), t.accent_text);
    let waiting = chat.messages.last().is_some_and(|m| {
        m.approvals
            .iter()
            .any(|a| a.status == ApprovalStatus::Pending)
    });
    let mark = if waiting {
        div()
            .id("tab-waiting")
            .role(Role::Status)
            .aria_label("Waiting for you")
            .child(icon(IconName::ShieldWarning, 13.).text_color(t.warning))
            .into_any_element()
    } else if is_working(chat) {
        div()
            .id("tab-busy")
            .role(Role::Status)
            .aria_label("Working")
            .child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
            .into_any_element()
    } else if let live @ 1.. = chat.live_background() {
        // The turn ended; tasks it left running are shown apart from a reply at work.
        div()
            .id("tab-background")
            .role(Role::Status)
            .aria_label(format!("{live} running in background"))
            .child(icon(IconName::Terminal, 12.).text_color(t.text_muted))
            .into_any_element()
    } else {
        agent_logo(chat.agent, chat.model.as_deref(), 12.).into_any_element()
    };
    let lead = div()
        .flex_none()
        .size_3p5()
        .flex()
        .items_center()
        .justify_center()
        .child(mark);
    // Where a dragged tab lands: a line at the edge of the tab it would go beside.
    // It is thin, shorter than the tab, and sits in the gap between tabs, clear of both.
    // Only built while a tab is dragged over this one; at rest it would draw nothing.
    let drop_line = drop_here.map(|after| {
        div()
            .absolute()
            .top_1p5()
            .bottom_1p5()
            .w_px()
            .bg(accent)
            .map(|l| {
                if after {
                    l.right(gpui::rems(-0.25))
                } else {
                    l.left(gpui::rems(-0.25))
                }
            })
    });
    let middle_close_id = chat.id.clone();
    let suffix = if pinned {
        patchwork_ui::button(SharedString::from(format!("chat-tab-unpin-{}", chat.id)))
            .ghost()
            .xsmall()
            .icon(IconName::PushPinFill)
            .accessibility_label(format!("Unpin tab {title}"))
            .flex_none()
            .on_click(cx.listener(move |w, _, _, cx| {
                cx.stop_propagation();
                w.set_tab_pinned(&close_id, false, cx);
            }))
    } else {
        patchwork_ui::button(SharedString::from(format!("chat-tab-close-{}", chat.id)))
            .ghost()
            .xsmall()
            .icon(IconName::X)
            .accessibility_label(format!("Close tab {title}"))
            .flex_none()
            .when(!on, |b| {
                b.opacity(0.)
                    .group_hover("chat-tab", |s| s.opacity(1.))
                    .focus(|s| s.opacity(1.))
            })
            .on_click(cx.listener(move |w, _, _, cx| {
                cx.stop_propagation();
                w.close_tab(&close_id, cx);
            }))
    };
    // The mark sits at the tab's start, set apart from the title; the close button at its end.
    quilt::tab::tab(("chat", i))
        .relative()
        .pl_2()
        .pr_0p5()
        .gap_2()
        .cursor_pointer()
        .aria_label(format!("{title}, tab {} of {count}", i + 1))
        .child(lead)
        .child(div().flex_1().min_w_0().truncate().child(title.clone()))
        .child(suffix)
        .children(drop_line)
        .group("chat-tab")
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |w, _, _, cx| {
                if !pinned {
                    cx.stop_propagation();
                    w.close_tab(&middle_close_id, cx);
                }
            }),
        )
        .on_mouse_down(MouseButton::Right, move |_, _, _| {
            pressed.replace(Some(menu_id.clone()));
        })
        .on_drop(cx.listener(move |w, drag: &TabDrag, _, cx| {
            if let Some((_, after)) = w.tab_drop.take().filter(|(id, _)| *id == onto) {
                w.drop_tab_beside(&drag.chat, &onto, after, cx);
            }
        }))
        .on_drag_move::<TabDrag>(
            cx.listener(move |w, e: &DragMoveEvent<TabDrag>, window, cx| {
                let at = e.event.position;
                let on_tab = e.bounds.contains(&at);
                // The empty stretch of the strip after the last tab counts as its far side.
                let past_end = last
                    && at.x > e.bounds.right()
                    && strip_bounds.get().is_some_and(|b| b.contains(&at));
                // Split the card row's gap_2 evenly, keeping the marker and hit area fixed.
                let half_gap = window.rem_size() * 0.25;
                let in_row = strip_bounds.get().map_or_else(
                    || at.y >= e.bounds.top() && at.y < e.bounds.bottom(),
                    |b| b.contains(&at),
                );
                let in_gap = in_row
                    && at.x >= e.bounds.left() - half_gap
                    && at.x < e.bounds.right() + half_gap;
                let here = w.tab_drop.as_ref().is_some_and(|(id, _)| *id == hover_id);
                // The half of the tab the pointer is in picks the side.
                let after = past_end || at.x > e.bounds.center().x;
                if on_tab || in_gap || past_end {
                    let side = Some((hover_id.clone(), after));
                    if w.tab_drop != side {
                        w.tab_drop = side;
                        cx.notify();
                    }
                    if on_tab && e.drag(cx).chat != hover_id {
                        w.hold_tab_over(&hover_id, e.bounds, window, cx);
                    }
                } else if here {
                    w.tab_drop = None;
                    cx.notify();
                }
            }),
        )
        .on_drag(
            TabDrag {
                chat: chat.id.clone(),
                title: title.clone().into(),
            },
            |drag, grabbed, _, cx| {
                let title = drag.title.clone();
                // Below the pointer, so the tabs it is dragged over stay in view.
                cx.new(|_| TabGhost::new(title).below_pointer(grabbed))
            },
        )
        .on_click(cx.listener(move |w, e: &ClickEvent, _, cx| {
            if e.click_count() == 2 {
                w.toggle_maximized(cx);
            } else {
                w.open_chat(&id, cx);
            }
        }))
}

/// What follows the pointer while a tab, or a task from the sidebar, is dragged: its title in a
/// tab's shape.
pub use patchwork_ui::chat::chat_drag::ChatGhost as TabGhost;
