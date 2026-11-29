//! The composer's pickers: the buttons in its footer and workspace row, the menus they open, and
//! what a pick does.

// Rust guideline compliant 2026-10-09

use patchwork_client::AppState;
use std::sync::Arc;
use std::f32::consts::TAU;
use gpui::component::menu::PopupMenu;
use gpui::{
    Anchor, AnyElement, App, ClickEvent, DismissEvent, Div, Focusable, PathBuilder, Window,
    anchored, canvas, deferred, div, point, prelude::*, px,
};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_md};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_icons::icon;
use super::choices::{self, Choice};
use super::menus::{Menu, Pick};
use super::model_picker::rows::picker_agents;
use patchwork_client::local::core::settings::Settings;
use crate::host::ChatEvent;
use super::draft::{Composer, Picks, offered};

/// The height of a picker button in the footer, as the web composer's `h-8`.
pub(super) const TRIGGER_H: f32 = 32.;

impl Composer {
    /// A chip was clicked: opens its menu, or closes it if it is open. The press that just
    /// closed it from outside does not open it again.
    pub(super) fn toggle_menu(
        &mut self,
        menu: Menu,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let ClickEvent::Mouse(click) = event
            && self.dismissed.take() == Some((menu, click.down.position))
        {
            return;
        }
        if self.menu == Some(menu) {
            return self.close_menu(window, cx);
        }
        self.open_menu(menu, window, cx);
    }

    /// Opens a chip's menu, as clicking it does.
    pub(super) fn open_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_none() {
            self.menu_came_from = window.focused(cx);
        }
        self.menu = Some(menu);
        self.context_menu = None;
        match menu {
            Menu::Model => {
                let picks = self.picks(cx);
                let agents = offered(self.host.as_ref(), picks.agent, cx);
                self.reload_bare_models(&picker_agents(&agents, picks.agent), cx);
            }
            Menu::Agent => self.load_roles(cx),
            _ => {}
        }
        // The menu is built where it is drawn, which has the theme and the picks in hand.
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.context_menu = None;
        self.restore_focus(window, cx);
        cx.notify();
    }

    /// The rows of the open menu, in order.
    fn menu_items(
        &self,
        menu: Menu,
        picks: &Picks,
        can_compact: bool,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Vec<Choice> {
        match menu {
            Menu::Model => {
                let agents = offered(self.host.as_ref(), picks.agent, cx);
                let current = (picks.agent, picks.model.as_deref(), picks.effort.as_deref());
                self.model_items(&agents, current, cx)
            }
            Menu::Agent => self.agent_items(picks.role.as_deref(), cx),
            Menu::Access => self.access_items(picks.access, cx),
            Menu::Project => {
                let current = self.host.project(cx).map(|p| p.id.clone());
                self.project_rows(&AppState::get(cx).settings, current.as_deref(), cx)
            }
            _ => self.rows(menu, picks, can_compact, t, cx),
        }
    }

    /// Opens a chip's rows in gpui-kit's menu, with the keys on it. It closes itself after a
    /// pick, on Escape or on a press outside it.
    fn open_context_menu(
        &mut self,
        menu: Menu,
        items: Vec<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let made_for = choices::shape(&items);
        let shown = PopupMenu::build(window, cx, move |m, window, cx| {
            choices::fill(
                m.min_w(px(200.)).max_h(px(420.)).scrollable(true),
                &items,
                window,
                cx,
            )
        });
        window.focus(&shown.focus_handle(cx), cx);
        cx.subscribe_in(
            &shown,
            window,
            move |this, from, _: &DismissEvent, window, cx| {
                // A pick closes the menu first, so only a press outside or Escape lands here.
                if this.context_menu.as_ref().is_none_or(|(m, _)| m != from) {
                    return;
                }
                this.context_menu = None;
                this.menu = None;
                this.dismissed = Some((menu, window.mouse_position()));
                this.restore_focus(window, cx);
                cx.notify();
            },
        )
        .detach();
        self.context_menu = Some((shown, made_for));
    }

    /// Gives the keys back to where they were before a menu opened, so a menu closed by a press
    /// outside it does not leave them on a menu that is gone.
    pub(super) fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Back to where the keys were: picking a model is not a wish to write a message.
        let back = self.menu_came_from.take().or_else(|| self.host.focus(cx));
        if let Some(back) = back {
            window.focus(&back, cx);
        }
    }

    /// Applies a menu's pick and closes the menu.
    pub(super) fn apply(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::SendMode(queue) => {
                self.queue_next = Some(queue);
                self.close_menu(window, cx);
            }
            Pick::Attach(folder) => {
                self.close_menu(window, cx);
                self.attach(folder, cx);
            }
            Pick::Format(before, after) => {
                self.close_menu(window, cx);
                self.format(before, after, window, cx);
            }
            Pick::Insert(text) => {
                self.close_menu(window, cx);
                window.focus(&self.editor.focus_handle(cx), cx);
                self.editor.update(cx, |e, cx| {
                    let at = e.caret().unwrap_or(e.content.len());
                    e.replace(at..at, text, window, cx);
                });
            }
            pick => {
                self.close_menu(window, cx);
                self.commit(pick, cx);
            }
        }
    }

    /// Puts Markdown marks around the selection, or `before` at the start of the line when
    /// there is nothing to put after it, and gives the keys back to the editor.
    pub(super) fn format(
        &mut self,
        before: &'static str,
        after: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.editor.focus_handle(cx), cx);
        self.editor.update(cx, |e, cx| {
            if after.is_empty() {
                e.prefix_line(before, window, cx);
            } else {
                e.surround(before, after, window, cx);
            }
        });
    }

    /// Changes what a pick changes, with the menu left as it is: the model picker stays open
    /// while a model and its effort are tried in turn.
    ///
    /// The picks go to the open chat, or to the draft of the next one.
    pub(super) fn commit(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if let Pick::Project(project) = pick {
            // As picking it in the sidebar does: its newest chat opens, or a new one in it.
            cx.emit(ChatEvent::SelectProject(project));
            return;
        }
        let chat = self.host.chat(cx).map(|t| t.id.clone());
        let Some(id) = chat else {
            match pick {
                Pick::Model(agent, model) => {
                    self.draft.agent = Some(agent);
                    self.draft.model = model;
                }
                Pick::Effort(effort) => self.draft.effort = effort,
                Pick::Compact(window) => self.draft.compact = window,
                Pick::Access(mode) => self.draft.access = mode,
                Pick::Role(role) => self.draft.role = role,
                Pick::CompactNow
                | Pick::SendMode(_)
                | Pick::Project(_)
                | Pick::Attach(_)
                | Pick::Format(..)
                | Pick::Insert(_) => {}
            }
            return cx.notify();
        };
        // New chats start with the access, effort and compact window last picked.
        match &pick {
            Pick::Effort(effort) => self.draft.effort.clone_from(effort),
            Pick::Compact(window) => self.draft.compact = *window,
            Pick::Access(mode) => self.draft.access = *mode,
            _ => {}
        }
        let core = Arc::clone(AppState::get(cx).core());
        let done = match pick {
            Pick::Model(agent, model) => core.chats().set_model(&id, agent, model),
            Pick::Effort(effort) => core.chats().set_effort(&id, effort.as_deref()),
            Pick::Compact(window) => core.set_chat_compact_window(&id, window),
            Pick::Access(mode) => core.chats().set_access_mode(&id, mode),
            Pick::Role(role) => core.set_chat_role(&id, role),
            Pick::CompactNow => {
                cx.emit(ChatEvent::Command("/compact"));
                Ok(())
            }
            Pick::SendMode(_)
            | Pick::Project(_)
            | Pick::Attach(_)
            | Pick::Format(..)
            | Pick::Insert(_) => Ok(()),
        };
        if let Err(e) = done {
            log::warn!(error:% = e; "could not change the chat: {{error}}");
        }
        cx.emit(ChatEvent::Reload);
    }

    /// A chip, with its menu open above it when it is the open one.
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub(super) fn chip_with_menu(
        &mut self,
        menu: Menu,
        chip: Button,
        picks: &Picks,
        can_compact: bool,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // The Orchestrator page's menus are drawn there.
        let open = self.menu == Some(menu);
        let hover = t.bg_hover;
        let chip = chip
            .aria_expanded(open)
            .when(open, |chip| chip.bg(hover))
            .on_click(
                cx.listener(move |this, e, window, cx| this.toggle_menu(menu, e, window, cx)),
            );
        let body = open.then(|| {
            // Built again when its rows change, as when the models or agents are listed.
            let items = self.menu_items(menu, picks, can_compact, t, cx);
            if self
                .context_menu
                .as_ref()
                .is_none_or(|(_, made_for)| *made_for != choices::shape(&items))
            {
                self.open_context_menu(menu, items, window, cx);
            }
            self.context_menu.as_ref().map(|(m, _)| m.clone())
        });
        div()
            .relative()
            .flex()
            .min_w_0()
            .child(chip)
            .when_some(body.flatten(), |d, body| {
                d.child(
                    div().absolute().top_0().left_0().child(
                        deferred(
                            anchored()
                                .anchor(Anchor::BottomLeft)
                                .offset(point(px(0.), px(-4.)))
                                .snap_to_window_with_margin(px(8.))
                                .child(body),
                        )
                        .with_priority(gpui::base::POPUP_PRIORITY),
                    ),
                )
            })
    }
}

/// A picker's button in the footer: its icon, the value chosen and a caret, quiet until hovered,
/// as the web composer's `PickerTrigger`. A press on it leaves the keys where they are.
pub(super) fn chip(
    id: &'static str,
    aria: String,
    lead: AnyElement,
    label: String,
    t: &Theme,
    cx: &App,
) -> Button {
    trigger(
        id,
        aria,
        div()
            .child(div().flex_none().child(lead))
            .child(div().min_w_0().max_w(px(180.)).truncate().child(label))
            .child(
                icon(IconName::CaretDown, 12.)
                    .flex_none()
                    .text_color(t.text_muted),
            ),
        t,
        cx,
    )
}

/// The bare button a picker opens from, holding `row`, which it lays out as a row.
pub(super) fn trigger(id: &'static str, aria: String, row: Div, t: &Theme, cx: &App) -> Button {
    let hover = t.bg_hover;
    patchwork_design_theme::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(t.text)
                .hover(hover)
                .active(hover),
        )
        .accessibility_label(aria)
        .h(px(TRIGGER_H))
        .flex_none()
        .min_w_0()
        .pl_2p5()
        .pr_2()
        .rounded(px(10.))
        .text_color(t.text)
        .child(
            row.size_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_md())),
        )
}

/// How full the context is against where it compacts, as a ring that turns the warning colour
/// once compacting is near.
pub(super) fn fill_ring(fill: f32, t: &Theme) -> AnyElement {
    let color = if fill >= 0.85 {
        t.warning
    } else {
        t.text_muted
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window: &mut Window, _| {
            let c = bounds.center();
            let r = 5.5;
            let at = |turn: f32| {
                let a = (turn - 0.25) * TAU;
                point(c.x + px(r * a.cos()), c.y + px(r * a.sin()))
            };
            let radii = point(px(r), px(r));
            let mut ring = PathBuilder::stroke(px(2.));
            ring.move_to(at(0.));
            ring.arc_to(radii, px(0.), false, true, at(0.5));
            ring.arc_to(radii, px(0.), false, true, at(0.));
            if let Ok(path) = ring.build() {
                window.paint_path(path, color.opacity(0.25));
            }
            let fill = fill.min(1.);
            if fill > 0. {
                let mut arc = PathBuilder::stroke(px(2.));
                arc.move_to(at(0.));
                arc.arc_to(radii, px(0.), fill > 0.5, true, at(fill.min(0.9999)));
                if let Ok(path) = arc.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size_3p5()
    .flex_none()
    .into_any_element()
}

impl Composer {
    /// The project menu's rows, as the web composer's `ProjectSelector`: the projects under a
    /// "Projects" heading, then "No project" below a line.
    fn project_rows(
        &self,
        settings: &Settings,
        current: Option<&str>,
        cx: &Context<Self>,
    ) -> Vec<Choice> {
        let row = |id: Option<String>, name: &str, glyph: IconName| {
            let checked = current == id.as_deref();
            self.pick_row(Pick::Project(id), name.to_string(), cx)
                .icon(glyph)
                .radio(checked)
        };
        let mut rows: Vec<Choice> = settings
            .projects
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let row = row(Some(p.id.clone()), &p.name, IconName::Folder);
                if i == 0 { row.heading("Projects") } else { row }
            })
            .collect();
        let none = row(None, "No project", IconName::ChatCircle);
        rows.push(if rows.is_empty() {
            none
        } else {
            none.separated()
        });
        rows
    }
}
