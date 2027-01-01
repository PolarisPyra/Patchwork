//! The composer's pickers: the buttons in its footer and workspace row, the menus they open, and
//! what a pick does.

use patchwork_client::AppState;
use std::sync::Arc;
use quilt::menu::PopupMenu;
use quilt::ProgressCircle;
use quilt::overlay::Popup;
use gpui::{
    Anchor, AnyElement, App, ClickEvent, DismissEvent, Div, Focusable, Window, div, prelude::*, px,
};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_md, fs_sm, radius_lg};
use quilt::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::icons::icon;
use patchwork_ui::{Choice, fill_menu, menu_shape};
use super::menus::{Menu, Pick};
use patchwork_client::local::core::settings::Settings;
use crate::chat::host::ChatEvent;
use super::draft::{Composer, Picks, offered};
use super::account_picker::AccountSwitch;

/// The gap between a chip and the menu open above it.
const MENU_GAP: f32 = 4.;

/// The height of a picker button in the footer, as the web composer's `h-8`.
pub(super) const TRIGGER_H: f32 = 32.;
/// The compact height used in narrow composer panes, matching the 28px send/stop discs.
pub(super) const TRIGGER_H_DENSE: f32 = 28.;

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
                let agents = offered(picks.agent, cx);
                self.reload_bare_models(&agents, cx);
            }
            Menu::Attach => self.load_prompts(cx),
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
                let agents = offered(picks.agent, cx);
                let current = (picks.agent, picks.model.as_deref(), picks.effort.as_deref());
                self.model_items(&agents, current, None, cx)
            }
            Menu::Agent => self.agent_items(picks.role.as_deref(), cx),
            Menu::Access => self.access_items(picks.access, cx),
            Menu::Account => self.account_items(picks.agent, picks.account.as_deref(), cx),
            Menu::Project => {
                let current = self.host.project(cx).map(|p| p.id.clone());
                self.project_rows(&AppState::get(cx).settings, current.as_deref(), cx)
            }
            _ => self.rows(menu, picks, can_compact, t, cx),
        }
    }

    /// Opens a chip's rows in Quilt’s menu, with the keys on it. It closes itself after a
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
                self.attach(super::send::AttachTo::Draft, folder, cx);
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
            Pick::Account(account) => {
                self.close_menu(window, cx);
                self.commit_account(account.as_deref(), window, cx);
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
            let agent = self.picks(cx).agent;
            if let Some(id) = &chat {
                match core.account_switch_confirmation(id, account.as_deref()) {
                    Ok(Some(reason)) => {
                        self.account_switch = Some(AccountSwitch {
                            chat_id: id.clone(),
                            account,
                            reason,
                        });
                        cx.notify();
                        return;
                    }
                    Ok(None) => {
                        if let Err(e) = core.set_chat_account(id, account.as_deref(), false) {
                            AppState::set_error(cx, Some(e.to_string()));
                        }
                    }
                    Err(e) => AppState::set_error(cx, Some(e.to_string())),
                }
            } else {
                // A draft has no chat to keep it: the project's new tasks, else new chats, start
                // on it.
                let project = self.host.project(cx).map(|project| project.id.clone());
                let done = match project {
                    Some(project) => core.set_project_account(&project, agent, account.as_deref()),
                    None => core.set_default_account(agent, account.as_deref()),
                };
                if let Err(e) = done {
                    AppState::set_error(cx, Some(e.to_string()));
                }
            }
            // The button is drawn from these, and must name the account the next chat runs on.
            AppState::update(cx, AppState::reload_settings);
            cx.emit(ChatEvent::Reload);
            return cx.notify();
        }
        let Some(id) = chat else {
            match pick {
                Pick::Model(agent, model) => {
                    // Draft picks only affect this draft; global defaults are updated only via
                    // Settings or explicit "Make default".
                    self.draft.agent = Some(agent);
                    self.draft.model = model;
                    self.draft.model_picked = true;
                    self.draft.effort = None;
                    self.draft.effort_picked = false;
                    self.draft.compact = None;
                }
                Pick::Effort(effort) => {
                    self.draft.effort = effort;
                    self.draft.effort_picked = true;
                }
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
        // New chats inherit the access mode and effort last picked, but not a per-chat compact
        // window override (e.g. a lowered window for a local model).
        match &pick {
            Pick::Effort(effort) => self.draft.effort.clone_from(effort),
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
    /// Quilt's `Popup` measures the chip and places the menu over it, kept inside the window.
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

/// `chip` with `body`, its open menu, above it: Quilt's `Popup` measures the chip and keeps the
/// menu inside the window.
fn over_chip(menu: Menu, chip: impl IntoElement, body: Option<impl IntoElement>) -> Popup {
    Popup::new(("composer-menu", menu as usize), chip)
        .anchor(Anchor::BottomLeft)
        .offset(px(MENU_GAP))
        .relative()
        .flex()
        .min_w_0()
        .max_w_full()
        .when_some(body, Popup::content)
}

/// A picker's button in the footer: its icon, the value chosen and a caret, quiet until hovered,
/// as the web composer's `PickerTrigger`. A press on it leaves the keys where they are.
pub(super) fn chip(
    id: &'static str,
    aria: String,
    lead: AnyElement,
    label: String,
    dense: bool,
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
        dense,
        t,
        cx,
    )
}

/// The bare button a picker opens from, holding `row`, which it lays out as a row.
pub(super) fn trigger(
    id: &'static str,
    aria: String,
    row: Div,
    dense: bool,
    t: &Theme,
    cx: &App,
) -> Button {
    let hover = t.bg_hover;
    let height = if dense { TRIGGER_H_DENSE } else { TRIGGER_H };
    let text_size = if dense { fs_sm() } else { fs_md() };
    patchwork_ui::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(t.text)
                .hover(hover)
                .active(hover),
        )
        .accessibility_label(aria)
        .h(px(height))
        .flex_none()
        .min_w_0()
        .max_w_full()
        .when(dense, gpui::Styled::px_1p5)
        .when(!dense, |b| b.pl_2p5().pr_2())
        .rounded(px(radius_lg()))
        .text_color(t.text)
        .child(
            row.size_full()
                .min_w_0()
                .flex()
                .items_center()
                .when(dense, gpui::Styled::gap_1)
                .when(!dense, gpui::Styled::gap_1p5)
                .text_size(px(text_size)),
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

use patchwork_client::local::core::chats::AgentPick;
impl Composer {
    pub(crate) fn board_picker(
        entity: &gpui::Entity<Self>,
        current: AgentPick,
        inherit: Option<bool>,
        save: impl Fn(Option<AgentPick>, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        use quilt::menu::DropdownMenu as _;
        use std::rc::Rc;
        let c = entity.read(cx);
        let agent = current.agent;
        let model = current.model.as_deref();
        let (label, effort) = c.model_caption(agent, model, current.effort.as_deref());
        let button = super::footer::model_trigger_sized(
            agent,
            model,
            &label,
            effort.as_deref(),
            false,
            true,
            patchwork_ui::theme(cx),
            cx,
        );
        let entity = entity.clone();
        let save = Rc::new(save);
        button
            .tooltip(if inherit.is_some() {
                "Task model and effort"
            } else {
                "Board default model and effort"
            })
            .dropdown_menu(move |menu, window, cx| {
                let mut items = entity.update(cx, |c, cx| {
                    let agents = offered(agent, cx);
                    c.reload_bare_models(&agents, cx);
                    let save = Rc::clone(&save);
                    let previous = current.clone();
                    let entity_for_pick = cx.entity();
                    let select: super::model_picker::layout::Selection =
                        Rc::new(move |choice: Pick, cx: &mut App| {
                            let next = match choice {
                                Pick::Model(agent, model) => {
                                    let composer = entity_for_pick.read(cx);
                                    let levels = agent
                                        .model_efforts(model.as_deref(), composer.models_of(agent));
                                    let effort = previous
                                        .effort
                                        .clone()
                                        .filter(|level| levels.contains(level))
                                        .or_else(|| {
                                            AppState::get(cx)
                                                .settings
                                                .tokens
                                                .default_effort(
                                                    agent,
                                                    composer.runs_on(agent, model.as_deref()),
                                                )
                                                .filter(|e| levels.iter().any(|l| l == e))
                                                .map(str::to_owned)
                                        });
                                    AgentPick {
                                        agent,
                                        model,
                                        effort,
                                    }
                                }
                                Pick::Effort(effort) => AgentPick {
                                    effort,
                                    ..previous.clone()
                                },
                                _ => return,
                            };
                            save(Some(next), cx);
                        });
                    c.model_items(
                        &agents,
                        (agent, current.model.as_deref(), current.effort.as_deref()),
                        Some(&select),
                        cx,
                    )
                });
                if let Some(inherited) = inherit {
                    let save = Rc::clone(&save);
                    items.push(
                        Choice::new("Use board default", move |_, cx| save(None, cx))
                            .radio(inherited)
                            .separated(),
                    );
                }
                fill_menu(
                    menu.min_w(px(200.)).max_h(px(420.)).scrollable(true),
                    &items,
                    window,
                    cx,
                )
            })
            .into_any_element()
    }
}
