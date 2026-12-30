//! The bars around the window's content: the toolbar with the machine dropdown, the activity bar
//! that picks the sidebar's view, and the status bar.

use quilt::Sizable as _;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::StatusBar;
use quilt::Toolbar;
use patchwork_ui::icons::Spinner;
use patchwork_client::GitModel;
use patchwork_client::AppState;
use gpui::{
    AnimationExt as _, App, FontWeight, Role, WeakEntity, Window, div, prelude::*, px, relative,
};
use patchwork_services::platform::machine::device::Kind;

use crate::nav::{Page, View};
use crate::sidebar::RowStatus;

use crate::window::Workspace;
use quilt::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use patchwork_ui::icons::IconName;
use patchwork_services::core::updates::UpdateState;
use patchwork_ui::{
    ACTIVITY_BAR_W, ICON_BUTTON_ICON, ICON_BUTTON_SIZE, STATUSBAR_H, TOOLBAR_H, activity_button,
    chrome_button_look, fs_md, fs_sm, fs_xs, icon_button, radius, theme,
};
use patchwork_ui::icons::icon;

use crate::machines::kind_icon;

/// Where the title bar's help button leads.
const BAR_MOTION: std::time::Duration = std::time::Duration::from_millis(900);
const BAR_ICON: f32 = 20.;

const HELP_URL: &str = "https://github.com/PolarisPyra/Patchwork";

/// The author's GitHub profile, which the About dialog links to.
const AUTHOR_URL: &str = "https://github.com/PolarisPyra";

/// Where the About dialog sends someone who wants to support Patchwork.
const DONATE_URL: &str = "https://ko-fi.com/polarispyra";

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
    pub(crate) fn machine_host_str<'a>(&self, cx: &'a App) -> Option<&'a str> {
        let picked = AppState::get(cx)
            .settings
            .window
            .default_machine
            .as_deref()?;
        if let Some(view) = self.devices_view.as_ref()
            && let Some(machines) = view.read(cx).machines()
            && !machines.iter().any(|(m, _)| !m.local && m.name == picked)
        {
            return None;
        }
        Some(picked)
    }

    pub(crate) fn machine_host(&self, cx: &App) -> Option<String> {
        self.machine_host_str(cx).map(str::to_owned)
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
        let menu_open = self.dialogs.read(cx).machine_menu_open;
        let title_color = if cfg!(target_os = "windows") && !window.is_window_active() {
            t.text_muted
        } else {
            t.text
        };
        let items_of = cx.entity().downgrade();
        let open_of = items_of.clone();
        // Keep presses and double-clicks off the draggable title bar.
        let machine_control = div().flex().min_w_0().max_w_full().occlude().child(
            bare_button("machine", menu_open, cx)
                .accessibility_label(format!("Machine: {name}"))
                .h(px(MACHINE_BUTTON))
                .min_w_0()
                .max_w_full()
                .flex_shrink(1.)
                .rounded(px(radius()))
                .pl(px((MACHINE_BUTTON - 20.) / 2.))
                .pr_1p5()
                .aria_expanded(menu_open)
                .child(
                    div()
                        .min_w_0()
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
                                .min_w_0()
                                .max_w(px(180.))
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name),
                        )
                        .child(icon(IconName::CaretDown, 14.).flex_none()),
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
        );
        let actions_control = Toolbar::new("title-bar-actions")
            .flex_none()
            .p_0()
            .gap_1()
            .content(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .occlude()
                    .child(
                        icon_button(
                            "title-bar-inbox",
                            IconName::Bell,
                            "Inbox",
                            self.dialogs.read(cx).attention_inbox.is_some(),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_attention_inbox(window, cx);
                        })),
                    )
                    .child(
                        icon_button("title-bar-help", IconName::Question, "About", false, cx)
                            .on_click(|_, window, cx| open_about(window, cx)),
                    )
                    .children(patchwork_ui::actions::instance_label().map(|label| {
                        div()
                            .flex_none()
                            .px_1()
                            .text_size(px(fs_sm()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.warning)
                            .child(label)
                    }))
                    // The update button takes the last place only while an update is
                    // out; it keeps one size through download and restart, so the
                    // icons beside it hold still while it changes.
                    .children(self.update_button(cx)),
            );
        // The banner holds Quilt's toolbar, whose arrow keys move between its controls.
        let controls = div()
            .size_full()
            .cursor_default()
            .flex()
            .items_center()
            .gap_1p5()
            .pr_2()
            .pl(px(TOOLBAR_PL))
            .child(
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .flex()
                    .child(machine_control),
            )
            .child(
                div()
                    .flex_shrink(1.)
                    .max_w_1_2()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .text_color(title_color)
                            .child(self.title_bar_label()),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_1()
                    .child(actions_control)
                    .child(div().flex_none().w(px(1.)).h(px(20.)).ml_1().bg(t.border)),
            );
        div()
            .id("toolbar")
            .role(Role::Banner)
            .flex_none()
            .w_full()
            .child(
                crate::title_bar::TitleBar::new()
                    .h(px(TOOLBAR_H))
                    .bg(t.bg_app)
                    .border_color(t.border)
                    .child(controls),
            )
    }

    /// The title bar's middle: what fills the window, without the app's name before it.
    fn title_bar_label(&self) -> String {
        let prefix = format!("{} - ", patchwork_ui::actions::app_title());
        self.title
            .strip_prefix(&prefix)
            .map_or_else(|| self.title.clone(), String::from)
    }

    /// The title bar's update button, while a newer version is out to download, downloading, or
    /// ready to restart into. Updates download only when the user clicks it or asks in Settings.
    fn update_button(&self, cx: &mut Context<Self>) -> Option<quilt::button::Button> {
        if cfg!(debug_assertions) {
            return None;
        }
        let status = self.core.update_status();
        let (label, step) = match status.state {
            UpdateState::Ready { .. } => ("Restart to update", Some(UpdateStep::Restart)),
            UpdateState::Available { .. } if status.can_install => {
                ("Download update", Some(UpdateStep::Download))
            }
            UpdateState::Available { .. } => ("Download update", Some(UpdateStep::OpenPage)),
            UpdateState::Downloading { .. } => ("Downloading update", None),
            UpdateState::Idle
            | UpdateState::Checking
            | UpdateState::UpToDate
            | UpdateState::Failed { .. } => return None,
        };
        let t = *theme(cx);
        let ink = update_ink(t.bg_app, t.success);
        let button = title_button("title-bar-update", label, false, cx).text_color(ink);
        Some(match step {
            Some(step) => button
                .child(icon(IconName::DownloadSimple, TITLE_ICON))
                .on_click(cx.listener(move |this, _, window, cx| match step {
                    UpdateStep::Restart => {
                        crate::updates::restart_to_update(&this.core, window, cx);
                    }
                    UpdateStep::Download => std::sync::Arc::clone(&this.core).download_update(),
                    UpdateStep::OpenPage => {
                        patchwork_ui::open_url(this.core.update_download_url(), cx);
                    }
                })),
            // Lumina's spinner: the circle-notch glyph turning once a second.
            None => button.child(icon(IconName::CircleNotch, TITLE_ICON).with_animation(
                "title-bar-update-spin",
                gpui::Animation::new(std::time::Duration::from_secs(1)).repeat(),
                |glyph, delta| {
                    glyph.transform(gpui::Transformation::rotate(gpui::percentage(delta)))
                },
            )),
        })
    }

    /// Shows the orchestrator page, which never has the sidebar beside it.
    fn show_orchestrator(&mut self, cx: &mut Context<Self>) {
        self.set_page(Page::Orchestrator, cx);
        cx.notify();
    }

    /// The activity bar's icon `id`: the motion's own view while it is the last one clicked.
    fn bar_icon(&self, id: &'static str, name: IconName, cx: &App) -> gpui::AnyElement {
        if self.bar_motion.read(cx).plays(id) {
            return self.bar_motion.clone().into_any_element();
        }
        icon(name, BAR_ICON).into_any_element()
    }

    fn play_bar_motion(&mut self, id: &'static str, name: IconName, cx: &mut Context<Self>) {
        self.bar_motion.update(cx, |motion, cx| {
            motion.playing = Some((id, name, std::time::Instant::now()));
            cx.notify();
        });
    }

    /// Live chats or tasks on the picked machine that have an unread finished reply.
    fn ready_chat_count(&self, cx: &App) -> usize {
        let state = AppState::get(cx);
        let host = self.machine_host(cx);
        state
            .chats
            .iter()
            .filter(|th| {
                th.archived_at.is_none()
                    && th.parent.is_none()
                    && th.project_id.as_deref().map_or(host.is_none(), |id| {
                        state
                            .settings
                            .projects
                            .iter()
                            .any(|p| p.id == id && p.host() == host.as_deref())
                    })
                    && RowStatus::of(th, self.is_chat_visible(&th.id)) == RowStatus::Unread
            })
            .count()
    }

    pub(crate) fn activity_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let changes_count = GitModel::read(cx).changes.len();
        let ready_count = self.ready_chat_count(cx);
        let entry = |view: View,
                     label: &'static str,
                     name: IconName,
                     motion: &'static str,
                     cx: &mut Context<Self>| {
            let active = self.page == Page::Chats && self.sidebar_view() == Some(view);
            let has_changes = view == View::Changes && changes_count > 0;
            let has_ready = view == View::Tasks && ready_count > 0;
            let aria = if has_changes {
                format!("{label}, {changes_count} changes")
            } else if has_ready {
                format!("{label}, {ready_count} ready")
            } else {
                label.to_string()
            };
            activity_button(label, aria, &t, active, cx)
                .toggled(active)
                .when(has_changes, |btn| btn.text_color(t.warning))
                .when(has_ready, |btn| btn.text_color(t.success))
                .child(self.bar_icon(motion, name, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.play_bar_motion(motion, name, cx);
                    // From the orchestrator page, a view's icon goes to that view.
                    this.view = if this.page == Page::Chats && this.sidebar_view() == Some(view) {
                        None
                    } else {
                        Some(view)
                    };
                    this.show_chats_page(cx);
                    this.peeking = false;
                    cx.notify();
                }))
        };
        // Lit while its page shows.
        let on_page = self.page == Page::Orchestrator;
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
                activity_button("Board", "Board".into(), &t, on_page, cx)
                    .toggled(on_page)
                    .child(self.bar_icon("bar-board", IconName::ListChecks, cx))
                    .on_click(cx.listener(|this, e, window, cx| {
                        this.play_bar_motion("bar-board", IconName::ListChecks, cx);
                        // A click leaves the focus on nothing, so typing goes to the pill. A
                        // key press keeps it here.
                        if matches!(e, gpui::ClickEvent::Mouse(_)) {
                            window.focus(&this.focus, cx);
                        }
                        this.show_orchestrator(cx);
                    })),
            )
            .child(entry(
                View::Tasks,
                "Tasks",
                IconName::Chats,
                "bar-tasks",
                cx,
            ))
            .child(entry(
                View::Changes,
                "Source control",
                IconName::GitDiff,
                "bar-changes",
                cx,
            ))
            .child(entry(
                View::Archived,
                "Archived",
                IconName::Archive,
                "bar-archived",
                cx,
            ))
            .child(
                bare_button("Settings", self.dialogs.read(cx).settings.is_some(), cx)
                    .accessibility_label("Settings")
                    .size_7()
                    .p_0()
                    .mt_auto()
                    .child(self.bar_icon("bar-settings", IconName::GearSix, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.play_bar_motion("bar-settings", IconName::GearSix, cx);
                        this.open_settings(None, window, cx);
                    })),
            )
    }

    /// The status bar: the project and its branch at the left, and the terminal toggle at the right.
    pub(crate) fn status_bar(&self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = *theme(cx);
        let radii = quilt::window::window_corner_radii(window);
        let project = self.project(cx);
        let place = project.map_or_else(|| "No project".into(), |p| p.name.clone());
        // A segment: its mark, then its words, cut short past 280px.
        let segment = |mark: IconName, text: String| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(mark, 12.)),
                )
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(280.))
                        .truncate()
                        .line_height(relative(1.25))
                        .child(text),
                )
        };
        let git = (self.page != Page::Orchestrator).then(|| GitModel::read(cx));
        let branch = git.as_ref().and_then(|model| model.branch.clone());
        let dock = self.dock.read(cx);
        let terminal_open =
            self.page == Page::Chats && dock.visible && dock.tab == crate::dock::DockTab::Terminal;
        let terminal = status_button("status-terminal", terminal_open, cx)
            .toggled(terminal_open)
            .accessibility_label("Terminal")
            .child(segment(IconName::Terminal, "Terminal".into()).text_size(px(fs_xs())))
            .on_click(cx.listener(|this, _, window, cx| {
                let panel = this.dock.read(cx);
                let open = this.page == Page::Chats
                    && panel.visible
                    && panel.tab == crate::dock::DockTab::Terminal;
                if open {
                    this.close_panel(window, cx);
                } else {
                    this.show_chats_page(cx);
                    this.open_panel(crate::dock::DockTab::Terminal, cx);
                    this.dock.update(cx, |p, cx| p.focus_terminal(window, cx));
                }
            }));
        // Quilt's status bar, in the window's own colours and height, inside the landmark that
        // names it for screen readers.
        let bar = StatusBar::new()
            .size_full()
            .pt_0()
            .pb_0p5()
            .pl_3()
            .pr_1p5()
            .gap_3()
            .border_color(t.border)
            .bg(t.bg_app)
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .text_size(px(fs_xs()))
            .line_height(relative(1.25))
            .text_color(t.text_muted)
            .left(
                div()
                    .flex()
                    .h_full()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(
                        segment(IconName::Desktop, place)
                            .when(project.is_none(), |s| s.text_color(t.text_subtle)),
                    )
                    .when_some(branch, |row, branch| {
                        row.child(segment(IconName::GitBranch, branch).text_color(t.text_muted))
                    }),
            )
            .right(
                div()
                    .flex()
                    .h_full()
                    .min_w_0()
                    .items_center()
                    .gap_2p5()
                    .whitespace_nowrap()
                    .child(terminal),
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

fn open_about(window: &mut Window, cx: &mut App) {
    use quilt::overlay::DialogExt as _;
    window.open_dialog(cx, |dialog: quilt::overlay::Dialog, _, cx| {
        let t = *theme(cx);
        let link = |id: &'static str, label: &'static str, url: &'static str| {
            div()
                .id(id)
                .role(Role::Link)
                .aria_label(label)
                .flex_none()
                .text_color(t.accent_text)
                .cursor_pointer()
                .hover(Styled::underline)
                .child(label)
                .on_click(move |_, _, cx| patchwork_ui::open_url(url, cx))
        };
        let row = |label: &'static str| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(div().text_color(t.text_muted).child(label))
        };
        dialog
            .centered()
            .entrance(quilt::overlay::DialogEntrance::Fade)
            .w(px(480.))
            .p_6()
            .bg(t.bg_elevated)
            .rounded(px(patchwork_ui::radius_lg()))
            .title(
                patchwork_ui::dialog_title(patchwork_ui::actions::app_title())
                    .text_size(px(patchwork_ui::fs_xl()))
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pt_3()
                    .gap_4()
                    .text_size(px(fs_md()))
                    .text_color(t.text)
                    .child(
                        row("Version")
                            .font_features(patchwork_ui::tabular_figures())
                            .child(patchwork_services::platform::VERSION),
                    )
                    .child(row("Author").child(link("about-author", "PolarisPyra", AUTHOR_URL)))
                    .child(row("Source code").child(link("about-github", "GitHub", HELP_URL)))
                    .child(row("Support").child(link(
                        "about-donate",
                        "Donate on Ko-fi",
                        DONATE_URL,
                    ))),
            )
    });
}

/// A button of the title bar's right end, named by its accessibility label.
/// What the title bar's update button does when clicked.
#[derive(Debug, Clone, Copy)]
enum UpdateStep {
    Restart,
    /// Downloads and installs the update, then restarts into it.
    Download,
    /// Opens the release page, for a copy that cannot install updates itself.
    OpenPage,
}

/// The side of a square title bar button, in pixels.
const TITLE_BUTTON: f32 = ICON_BUTTON_SIZE;
/// The side of a title bar button's icon, in pixels.
const TITLE_ICON: f32 = ICON_BUTTON_ICON;

/// The update button's green: brighter than the theme's success green on a dark shell, where
/// that one reads as muddy at icon size.
fn update_ink(shell: gpui::Hsla, success: gpui::Hsla) -> gpui::Hsla {
    if shell.l < 0.5 {
        gpui::rgb(0x004a_de80).into()
    } else {
        success
    }
}

/// A square icon button in the title bar: bare at rest, on the hover fill under the pointer.
fn title_button(
    id: &'static str,
    label: &'static str,
    open: bool,
    cx: &App,
) -> quilt::button::Button {
    patchwork_ui::button(id)
        .custom(chrome_button_look(open, cx))
        .cursor_pointer()
        .w(px(TITLE_BUTTON))
        .h(px(TITLE_BUTTON))
        .p_0()
        .rounded(px(radius()))
        .accessibility_label(label)
}

/// A text-and-icon button in the status bar, matching [`title_button`]'s hover surface and radius.
fn status_button(id: &'static str, open: bool, cx: &App) -> quilt::button::Button {
    patchwork_ui::button(id)
        .custom(chrome_button_look(open, cx))
        .cursor_pointer()
        .h(px(20.))
        .px_1p5()
        .py_0()
        .rounded(px(radius()))
}

/// A machine's row in the machine menu, this computer named as such.
fn machine_label(name: &str, local: bool) -> String {
    if local {
        format!("{name} (this computer)")
    } else {
        name.to_string()
    }
}

fn bare_button(id: &'static str, open: bool, cx: &App) -> quilt::button::Button {
    let t = *theme(cx);
    let rest = if open { t.text } else { t.text_muted };
    patchwork_ui::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(rest)
                .hover_foreground(t.text),
        )
        .active(move |s| s.text_color(t.text))
}

/// The activity bar icon clicked last, and its motion while it plays.
///
/// A view of its own so that each frame of the motion draws only this icon. A frame asked for
/// from the workspace's render notifies the workspace, and the chat, its backdrop and the
/// status bar observe it, so every frame drew the whole open chat again; with a long chat
/// open that took long enough to drop the motion to a few frames a second.
#[derive(Debug, Default)]
pub(crate) struct BarMotion {
    playing: Option<(&'static str, IconName, std::time::Instant)>,
}

impl BarMotion {
    /// Whether the icon `id` is the one this view draws.
    fn plays(&self, id: &str) -> bool {
        self.playing.is_some_and(|(playing, _, _)| playing == id)
    }
}

impl Render for BarMotion {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let Some((id, name, start)) = self.playing else {
            return div().into_any_element();
        };
        let p = start.elapsed().as_secs_f32() / BAR_MOTION.as_secs_f32();
        let parts = if cx.reduce_motion() || p >= 1. {
            Vec::new()
        } else {
            crate::settings::nav_motion::parts(id, p, BAR_ICON)
        };
        if parts.is_empty() {
            return icon(name, BAR_ICON).into_any_element();
        }
        window.request_animation_frame();
        div()
            .relative()
            .flex_none()
            .size(px(BAR_ICON))
            .children(parts.into_iter().map(|(path, moved)| {
                quilt::Icon::empty()
                    .path(path)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(BAR_ICON))
                    .transform(moved)
            }))
            .into_any_element()
    }
}
