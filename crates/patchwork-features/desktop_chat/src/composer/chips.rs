//! The composer's pickers: the buttons in its footer and workspace row, the menus they open, and
//! what a pick does.

// Rust guideline compliant 2026-11-29

use patchwork_client::AppState;
use std::sync::Arc;
use gpui::component::menu::PopupMenu;
use gpui::component::progress::ProgressCircle;
use gpui::base::Popup;
use gpui::{
    Anchor, AnyElement, App, ClickEvent, DismissEvent, Div, Focusable, Window, div, prelude::*, px,
};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_md};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_theme::icons::icon;
use patchwork_design_theme::{Choice, fill_menu, menu_shape};
use super::menus::{Menu, Pick};
use super::model_picker::rows::picker_agents;
use patchwork_client::local::core::settings::Settings;
use crate::host::ChatEvent;
use super::draft::{Composer, Picks, offered};

/// The gap between a chip and the menu open above it.
const MENU_GAP: f32 = 4.;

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
            Menu::Account => self.account_items(picks.account.as_deref(), cx),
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
        let made_for = menu_shape(&items);
        let shown = PopupMenu::build(window, cx, move |m, window, cx| {
            fill_menu(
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
        if let (Some(id), Pick::Invite(account)) = (&chat, &pick) {
            let core = Arc::clone(AppState::get(cx).core());
            if let Err(e) = core.invite_account(id, account.as_deref()) {
                AppState::set_error(cx, Some(e.to_string()));
            }
            cx.emit(ChatEvent::Reload);
            return cx.notify();
        }
        if let Pick::Account(account) = pick {
            let core = Arc::clone(AppState::get(cx).core());
            // A draft has no chat to keep it, so it is what new chats start on.
            let done = match &chat {
                Some(id) => core.set_chat_account(id, account.as_deref()),
                None => core.set_default_claude_account(account.as_deref()),
            };
            if let Err(e) = done {
                AppState::set_error(cx, Some(e.to_string()));
            }
            // The button is drawn from these, and must name the account the next chat runs on.
            AppState::update(cx, AppState::reload_settings);
            cx.emit(ChatEvent::Reload);
            return cx.notify();
        }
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
                | Pick::Account(_)
                | Pick::Invite(_)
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
            | Pick::Account(_)
            | Pick::Invite(_)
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
    ///
    /// gpui-kit's `Popup` measures the chip and places the menu over it, kept inside the window.
    /// The composer keeps the open state itself: a command opens the model menu with no press on
    /// its chip, and an open menu is built again when its rows change, neither of which the kit's
    /// `DropdownMenu` can do.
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
    ) -> Popup {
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
                .is_none_or(|(_, made_for)| *made_for != menu_shape(&items))
            {
                self.open_context_menu(menu, items, window, cx);
            }
            self.context_menu.as_ref().map(|(m, _)| m.clone())
        });
        over_chip(menu, chip, body.flatten())
    }
}

/// `chip` with `body`, its open menu, above it: gpui-kit's `Popup` measures the chip and keeps the
/// menu inside the window.
fn over_chip(menu: Menu, chip: impl IntoElement, body: Option<impl IntoElement>) -> Popup {
    Popup::new(("composer-menu", menu as usize), chip)
        .anchor(Anchor::BottomLeft)
        .offset(px(MENU_GAP))
        .relative()
        .flex()
        .min_w_0()
        .when_some(body, Popup::content)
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
    ProgressCircle::new("context-fill")
        .value(fill * 100.)
        .color(color)
        .accessibility_label("Context used")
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

#[cfg(test)]
mod tests {
    use super::{MENU_GAP, Menu, fill_ring, over_chip};
    use gpui::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui::{Pixels, Role, TestAppContext, Window, div, prelude::*, px, size};
    use patchwork_design_theme::Theme;

    /// The context ring beside a count, as the footer draws it.
    struct Ring(f32);

    impl Render for Ring {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().flex().items_center().child(
                div()
                    .id("ring")
                    .test_support()
                    .child(fill_ring(self.0, &Theme::dark())),
            )
        }
    }

    #[gpui::test]
    fn the_context_ring_keeps_its_size_and_is_a_named_progress_indicator(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        // Past full, as a context over its compact window is.
        for fill in [0., 0.5, 1.4] {
            let (_, cx) = cx.add_window_view(move |_, _| Ring(fill));
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find("ring").bounds().size, size(px(14.), px(14.)));
                let ring = gpui::base::test_support::snapshots(window)
                    .into_iter()
                    .find(|s| s.role() == Some(Role::ProgressIndicator))
                    .expect("the ring is a progress indicator");
                assert_eq!(ring.label(), Some("Context used"));
            });
        }
    }
    /// A chip at the foot of the window, `left` from its side, with a menu open over it.
    struct Open(Pixels);

    impl Render for Open {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let chip = div().id("chip").test_support().w_16().h_8();
            let body = div().id("body").test_support().w(px(240.)).h(px(120.));
            div()
                .size_full()
                .flex()
                .items_end()
                .pl(self.0)
                .child(over_chip(Menu::Model, chip, Some(body)))
        }
    }

    #[gpui::test]
    fn an_open_menu_sits_over_its_chip_inside_the_window(cx: &mut TestAppContext) {
        cx.update(gpui::init);
        let (_, cx) = cx.add_window_view(|_, _| Open(px(24.)));
        cx.update(|window, cx| {
            // The chip is measured on one frame and the menu placed on the next.
            window.render_frame(cx);
            window.render_frame(cx);
            let (chip, body) = (window.find("chip").bounds(), window.find("body").bounds());
            assert_eq!(body.left(), chip.left());
            assert_eq!(body.bottom(), chip.top() - px(MENU_GAP));
        });
        // A chip at the right edge keeps its menu in the window.
        let (_, cx) = cx.add_window_view(|window, _| Open(window.viewport_size().width - px(64.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let (chip, body) = (window.find("chip").bounds(), window.find("body").bounds());
            assert!(body.right() <= window.viewport_size().width, "{body:?}");
            assert!(body.left() < chip.left(), "{body:?} over {chip:?}");
            assert_eq!(body.bottom(), chip.top() - px(MENU_GAP));
        });
    }
}
