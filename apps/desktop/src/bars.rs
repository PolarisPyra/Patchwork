//! The bars around the window's content: the toolbar with the machine dropdown, the activity bar
//! that picks the sidebar's view, and the status bar.

// Rust guideline compliant 2026-11-28

use gpui::component::Sizable as _;
use gpui::component::Selectable as _;
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::status_bar::StatusBar;
use gpui::component::tag::Tag;
use gpui::component::toolbar::Toolbar;
use patchwork_design_icons::Spinner;
use patchwork_desktop_chat::prelude::*;
use patchwork_client::GitModel;
use patchwork_client::AppState;
use gpui::{App, FontWeight, Role, WeakEntity, Window, div, prelude::*, px};
use patchwork_platform::machine::device::Kind;

use crate::nav::{Page, View};
use patchwork_views_actions::{
    OpenSettings, ShowArchived, ShowChanges, ShowOrchestrator, ShowQuilts, ShowTasks,
};

use crate::window::Workspace;
use gpui::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{
    ACTIVITY_BAR_W, fs_md, fs_xs, radius, STATUSBAR_H, TOOLBAR_H, Theme, theme,
};
use patchwork_design_icons::icon;

use crate::machines::kind_icon;

/// The machine button's size, the same as the activity bar's buttons.
const MACHINE_BUTTON: f32 = 28.;

/// The toolbar's left padding, which puts the machine button's icon in the column of the activity
/// bar's icons: that bar's content, inside its 1px right border, centers 28px buttons.
const TOOLBAR_PL: f32 = (ACTIVITY_BAR_W - 1. - MACHINE_BUTTON) / 2.;

impl Workspace {
    /// The machine new projects open on: the SSH host picked, while the SSH config still lists
    /// it, or this computer.
    fn picked_machine(&self, cx: &App) -> Option<(String, Option<Kind>)> {
        let machines = self.devices_view.as_ref()?.read(cx).machines()?;
        let picked = AppState::get(cx).settings.window.default_machine.as_deref();
        machines
            .iter()
            .find(|(m, _)| !m.local && Some(m.name.as_str()) == picked)
            .or_else(|| machines.iter().find(|(m, _)| m.local))
            .map(|(m, kind)| (m.name.clone(), *kind))
    }

    /// The SSH host picked in the toolbar, by its alias; none is this computer. Until the machines
    /// are read, the host saved last.
    pub(crate) fn machine_host(&self, cx: &App) -> Option<String> {
        let listed = self
            .devices_view
            .as_ref()
            .and_then(|v| v.read(cx).machines().map(<[_]>::to_vec));
        let picked = AppState::get(cx).settings.window.default_machine.clone();
        match listed {
            Some(machines) => {
                picked.filter(|h| machines.iter().any(|(m, _)| !m.local && m.name == *h))
            }
            None => picked,
        }
    }

    /// Makes `host` the machine new projects open on and the sidebar lists; none is this
    /// computer. When the open chat is on another machine, the first project on this one opens.
    fn pick_machine(&mut self, host: Option<String>, cx: &mut Context<Self>) {
        AppState::update(cx, |state| {
            state
                .settings
                .make_mut()
                .window
                .default_machine
                .clone_from(&host);
        });
        let elsewhere = self
            .project(cx)
            .map_or(host.is_some(), |p| p.host() != host.as_deref());
        let first = AppState::get(cx)
            .settings
            .projects
            .iter()
            .find(|p| p.host() == host.as_deref())
            .map(|p| p.id.clone());
        if let Err(e) = self
            .core
            .update_settings(|s| s.window.default_machine = host)
        {
            log::warn!(error:% = e; "could not record the machine: {{error}}");
        }
        if elsewhere && let Some(id) = first {
            self.select_project(&id, cx);
        }
        self.sync_panel(cx);
        cx.notify();
    }

    /// The machine menu's rows: this computer and every SSH host, the picked one marked.
    fn machine_items(&self, this: &WeakEntity<Self>, cx: &App) -> Vec<PopupMenuItem> {
        let picked = self.picked_machine(cx).map(|(name, _)| name);
        let machines = self
            .devices_view
            .as_ref()
            .and_then(|v| v.read(cx).machines().map(<[_]>::to_vec))
            .unwrap_or_default();
        machines
            .into_iter()
            .map(|(m, kind)| {
                let host = (!m.local).then(|| m.name.clone());
                let this = this.clone();
                PopupMenuItem::new(machine_label(&m.name, m.local))
                    .icon(kind.map_or(IconName::HardDrives, kind_icon))
                    .checked(picked.as_ref() == Some(&m.name))
                    .on_click(move |_, _, cx| {
                        let _ = this.update(cx, |w, cx| w.pick_machine(host.clone(), cx));
                    })
            })
            .collect()
    }

    pub(crate) fn toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // The Devices view reads the machines and what each is; the toolbar shows the same list.
        self.devices_view(window, cx);
        let t = *theme(cx);
        let picked = self.picked_machine(cx);
        let name = picked
            .as_ref()
            .map_or_else(|| "This computer".to_string(), |(name, _)| name.clone());
        let mark = match picked.as_ref().map(|(_, kind)| *kind) {
            Some(Some(kind)) => icon(kind_icon(kind), 20.).into_any_element(),
            _ => Spinner::new()
                .with_size(gpui::px(16.))
                .color(t.text_muted)
                .into_any_element(),
        };
        let fg = t.text;
        let menu_open = self.dialogs.read(cx).machine_menu_open;
        let items_of = cx.entity().downgrade();
        let open_of = items_of.clone();
        // The banner holds gpui-kit's toolbar, whose arrow keys move between its controls.
        let controls = Toolbar::new("toolbar-controls")
            .size_full()
            .p_0()
            .gap_1p5()
            .pr_2()
            .pl(px(TOOLBAR_PL))
            .content(
                patchwork_design_theme::button("machine")
                    .ghost()
                    .accessibility_label(format!("Machine: {name}"))
                    .h(px(MACHINE_BUTTON))
                    .min_w(px(MACHINE_BUTTON))
                    .rounded(px(radius()))
                    .pl(px((MACHINE_BUTTON - 20.) / 2.))
                    .pr_1p5()
                    .text_color(t.text_muted)
                    .aria_expanded(menu_open)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(fs_md()))
                            .child(
                                div()
                                    .size_5()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(mark),
                            )
                            .child(
                                div()
                                    .max_w(px(180.))
                                    .truncate()
                                    .text_color(fg)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .child(icon(IconName::CaretDown, 14.)),
                    )
                    .dropdown_menu(move |menu, _, cx| {
                        let items = items_of
                            .upgrade()
                            .map(|w| w.read(cx).machine_items(&items_of, cx))
                            .unwrap_or_default();
                        items
                            .into_iter()
                            .fold(menu.min_w(px(180.)), PopupMenu::item)
                    })
                    .on_open_change(move |open, _, cx| {
                        let open = *open;
                        let _ = open_of.update(cx, |w, cx| {
                            w.dialogs_mut(cx, |d| d.machine_menu_open = open);
                        });
                    }),
            )
            .content(
                div()
                    .ml_auto()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(crate::hot_reload::bar(&t, cx))
                    .child(
                        div()
                            .px_1p5()
                            .text_size(px(fs_xs()))
                            .line_height(px(16.))
                            .text_color(t.text_subtle)
                            .child(patchwork_platform::VERSION),
                    ),
            );
        div()
            .id("toolbar")
            .role(Role::Banner)
            .h(px(TOOLBAR_H))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(t.border)
            .bg(t.bg_app)
            .child(controls)
    }

    /// Shows the orchestrator page. On the page, opens or closes its task list, as a view's icon
    /// does for the chats. The focus stays on the icon, so Space does the same again.
    fn toggle_orchestrator(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Orchestrator {
            self.orchestrator_tasks = !self.orchestrator_tasks;
        } else {
            self.page = Page::Orchestrator;
        }
        cx.notify();
    }

    pub(crate) fn activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let entry = |view: View, label: &'static str, name: IconName, cx: &mut Context<Self>| {
            let active = self.page == Page::Chats && self.sidebar_view() == Some(view);
            let count = GitModel::read(cx).changes.len();
            let shown = if view == View::Changes { count } else { 0 };
            let aria = if shown > 0 {
                format!("{label}, {count} changes")
            } else {
                label.to_string()
            };
            let action: &dyn gpui::Action = match view {
                View::Tasks => &ShowTasks,
                View::Changes => &ShowChanges,
                View::Archived => &ShowArchived,
            };
            let button = activity_button(label, aria, action, &t, active)
                .toggled(active)
                .child(icon(name, 20.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    // From the orchestrator page, a view's icon goes to that view.
                    this.view = if this.page == Page::Chats && this.sidebar_view() == Some(view) {
                        None
                    } else {
                        Some(view)
                    };
                    this.page = Page::Chats;
                    this.peeking = false;
                    cx.notify();
                }));
            // The count sits in the bar's bottom-right corner, outside the button, which clips
            // what it holds. It is pinned to the bar's edge and kept to four characters, so a
            // count of any size stays inside the bar.
            div()
                .relative()
                .w_full()
                .flex()
                .justify_center()
                .child(button)
                .when(shown > 0, |cell| {
                    cell.child(
                        Tag::custom(t.accent, t.text_on_accent, t.bg_app)
                            .rounded_full()
                            .absolute()
                            .right_0p5()
                            .bottom(px(-4.))
                            .min_w_4()
                            .h_4()
                            .px_1()
                            .py_0()
                            .justify_center()
                            .text_size(px(9.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(14.))
                            .font_features(patchwork_design_theme::tabular_figures())
                            .child(compact_count(shown)),
                    )
                })
        };
        // Lit while its page shows, with the task list open or closed. Toggled follows the list.
        let on_page = self.page == Page::Orchestrator;
        let orchestrating = on_page && self.orchestrator_tasks;
        let on_quilts = self.page == Page::Quilts;
        div()
            .id("activity-bar")
            .role(Role::Navigation)
            .aria_label("Views")
            .w(px(ACTIVITY_BAR_W))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .border_r_1()
            .border_color(t.border)
            .bg(t.bg_app)
            .py_1p5()
            .child(
                activity_button(
                    "Orchestrator",
                    "Orchestrator".into(),
                    &ShowOrchestrator,
                    &t,
                    on_page,
                )
                .toggled(orchestrating)
                .child(icon(IconName::Butterfly, 20.))
                .on_click(cx.listener(|this, e, window, cx| {
                    // A click leaves the focus on nothing, so typing goes to the pill and
                    // Space still opens and closes the list. A key press keeps it here.
                    if matches!(e, gpui::ClickEvent::Mouse(_)) {
                        window.focus(&this.focus, cx);
                    }
                    this.toggle_orchestrator(cx);
                })),
            )
            .child(entry(View::Tasks, "Tasks", IconName::Chats, cx))
            .child(entry(
                View::Changes,
                "Source control",
                IconName::GitDiff,
                cx,
            ))
            .child(
                activity_button("Quilts", "Quilts".into(), &ShowQuilts, &t, on_quilts)
                    .toggled(on_quilts)
                    .child(icon(IconName::CodeBlock, 20.))
                    .on_click(cx.listener(|this, _, _, cx| this.show_quilts_page(cx))),
            )
            .child(entry(View::Archived, "Archived", IconName::Archive, cx))
            .child(
                activity_button("Settings", "Settings".into(), &OpenSettings, &t, false)
                    .mt_auto()
                    .child(icon(IconName::GearSix, 20.))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_settings(None, window, cx)),
                    ),
            )
    }

    /// The status bar: the project and its branch at the left, and uncommitted changes at the right.
    pub(crate) fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_status_bar(cx)
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = *theme(cx);
        let project = self.project(cx);
        let place = project.map_or_else(|| "No project".into(), |p| p.name.clone());
        // A segment: its mark, then its words, cut short past 280px.
        let segment = |mark: IconName, text: String| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .child(div().flex_none().child(icon(mark, 12.)))
                .child(div().max_w(px(280.)).truncate().child(text))
        };
        let changes = GitModel::read(cx).changes.len();
        let changes = (changes > 0).then(|| {
            let label = if changes == 1 {
                "1 change".to_string()
            } else {
                format!("{changes} changes")
            };
            patchwork_design_theme::button("status-changes")
                .text()
                .accessibility_label(label.clone())
                .text_color(t.text_muted)
                .child(
                    segment(IconName::GitDiff, label)
                        .text_size(px(fs_xs()))
                        .line_height(px(16.)),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.view = Some(View::Changes);
                    this.page = Page::Chats;
                    this.peeking = false;
                    cx.notify();
                }))
        });
        // gpui-kit's status bar, in the window's own colours and height, inside the landmark that
        // names it for screen readers.
        let bar = StatusBar::new()
            .size_full()
            .py_0()
            .gap_3()
            .border_color(t.border)
            .bg(t.bg_app)
            .text_size(px(fs_xs()))
            .line_height(px(16.))
            .text_color(t.text_muted)
            .left(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(
                        segment(IconName::Desktop, place)
                            .when(project.is_none(), |s| s.text_color(t.text_subtle)),
                    )
                    .when_some(GitModel::read(cx).branch.clone(), |row, branch| {
                        row.child(segment(IconName::GitBranch, branch).text_color(t.text_muted))
                    }),
            )
            .right(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .whitespace_nowrap()
                    .children(changes),
            );
        div()
            .id("status-bar")
            .role(Role::ContentInfo)
            .aria_label("Status bar")
            .w_full()
            .h(px(STATUSBAR_H))
            .flex_none()
            .child(bar)
            .into_any_element()
    }
}

/// An activity bar button named `id`, whose tooltip shows the keys of `action`, which does the
/// same.
fn activity_button(
    id: &'static str,
    label: String,
    action: &dyn gpui::Action,
    t: &Theme,
    active: bool,
) -> Button {
    let base = patchwork_design_theme::button(id)
        .ghost()
        .tooltip_with_action(id, action, None)
        .accessibility_label(label)
        .selected(active)
        .relative()
        .size_7()
        .p_0()
        .rounded(px(radius()));
    if active {
        base.bg(t.bg_selected).text_color(t.text)
    } else {
        base.text_color(t.text_muted)
    }
}

/// A count in at most four characters: `238`, `1.2k`, `12k`, `999k`, then `1M+`.
fn compact_count(n: usize) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 if n % 1_000 >= 100 => format!("{}.{}k", n / 1_000, n % 1_000 / 100),
        1_000..1_000_000 => format!("{}k", n / 1_000),
        _ => "1M+".into(),
    }
}

/// A machine's row in the machine menu, this computer named as such.
fn machine_label(name: &str, local: bool) -> String {
    if local {
        format!("{name} (this computer)")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_is_named_in_the_machine_menu() {
        assert_eq!(machine_label("polaris", true), "polaris (this computer)");
    }

    #[test]
    fn an_ssh_host_shows_by_its_name() {
        assert_eq!(machine_label("build-box", false), "build-box");
    }
}
