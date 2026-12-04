//! An agent's details beside its conversation: its look and name, then the Details, Library and
//! Computer tabs.

// Rust guideline compliant 2026-11-29

use gpui::component::avatar::Avatar;
use gpui::component::button::ButtonVariants as _;
use gpui::component::button::{ButtonCustomVariant, Toggle, ToggleGroup, ToggleVariants as _};
use gpui::component::checkbox::Checkbox;
use gpui::component::empty::{Empty, EmptyHeader, EmptyTitle};
use gpui::component::input::Input;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_design_theme::icons::Spinner;
use gpui::component::tab::{self, TabBar};
use gpui::component::Sizable as _;
use gpui::{
    AnyElement, Div, ElementId, Focusable, FontWeight, KeyDownEvent, Role, SharedString, Stateful,
    Window, div, prelude::*, px,
};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xl, radius_sm, tabular_figures, theme};
use patchwork_design_theme::text::{display_title, format_relative, format_tokens};
use patchwork_design_theme::icons::icon;
use patchwork_model::permissions::PermissionKind;
use super::home::{AgentPage, Tab};
use crate::host::AgentEvent;

/// The width of the details.
const WIDTH: f32 = 320.;

/// A section's title over its controls.
pub(super) fn heading(text: &'static str, t: &Theme) -> Stateful<Div> {
    div()
        .id(text)
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(text)
        .pt_5()
        .pb_1p5()
        .text_size(px(fs_md()))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text)
        .child(text)
}

/// The choice a single-pick toggle group reports as picked, if any.
///
/// The group sends every toggle's new state; a click on the picked toggle clears it, which a
/// pick that always holds one value ignores.
pub(super) fn picked(checks: &[bool]) -> Option<usize> {
    checks.iter().position(|on| *on)
}

/// One pick of several as a row of outlined toggles, `picked` on.
pub(super) fn choice_group(
    id: impl Into<ElementId>,
    labels: impl IntoIterator<Item = (SharedString, SharedString)>,
    picked: Option<usize>,
) -> ToggleGroup {
    ToggleGroup::new(id)
        .single()
        .outline()
        .small()
        .flex_wrap()
        .gap_1p5()
        .children(
            labels
                .into_iter()
                .enumerate()
                .map(|(ix, (id, label))| Toggle::new(id).label(label).checked(picked == Some(ix))),
        )
}

impl AgentPage {
    /// The details: a close button, the agent's avatar and name, then the tabs and the open one.
    pub(super) fn details(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = *theme(cx);
        let body = match (self.drill, self.tab) {
            (Some(to), _) => self.drill_page(to, &t, cx),
            (None, Tab::Details) => self.details_tab(cx),
            (None, Tab::Library) => self.knowledge_tab(cx),
            (None, Tab::Computer) => self.access(cx),
        };
        let label = Tab::ALL
            .iter()
            .find(|(tab, _)| *tab == self.tab)
            .map_or("", |(_, label)| *label);
        div()
            .id("agent-details")
            .role(Role::Complementary)
            .aria_label("Agent details")
            .flex_none()
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .min_h_0()
            .border_l_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .px_2()
                    .pt_2()
                    .child(
                        patchwork_design_theme::button("agent-background")
                            .ghost()
                            .small()
                            .icon(IconName::Image)
                            .accessibility_label("Background")
                            .tooltip("Background")
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.emit(AgentEvent::EditBackground(this.agent.id.clone()));
                            })),
                    )
                    .child(
                        patchwork_design_theme::button("agent-details-close")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label("Close details")
                            .tooltip("Close details")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_details(cx))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .child(
                        Avatar::new()
                            .name(self.agent.name.clone())
                            .with_size(px(72.)),
                    )
                    .child(self.name_view(window, &t, cx))
                    .child(self.tabs(cx)),
            )
            .child(
                div()
                    .id("agent-tab-body")
                    .role(Role::TabPanel)
                    .aria_label(label)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px_4()
                    .pt_2()
                    .pb_6()
                    .child(body),
            )
    }

    /// The agent's name in bold, which turns into its field to rename it.
    fn name_view(&self, window: &mut Window, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        // The name is a field while it has the cursor.
        if self.name.read(cx).focus_handle(cx).is_focused(window) {
            return div()
                .id("agent-name-field")
                .w_full()
                .text_size(px(fs_md()))
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.cancel_name(window, cx);
                    }
                }))
                .child(Input::new(&self.name).xsmall().aria_label("Name"))
                .into_any_element();
        }
        patchwork_design_theme::button("agent-name")
            .custom(
                ButtonCustomVariant::new(cx)
                    .hover(t.bg_hover)
                    .active(t.bg_hover),
            )
            .accessibility_label(format!("Rename {}", self.agent.name))
            .max_w_full()
            .h_auto()
            .px_2()
            .py_0p5()
            .rounded(px(radius_sm()))
            .child(
                div()
                    .truncate()
                    .text_size(px(fs_xl()))
                    .font_weight(FontWeight::BOLD)
                    .child(self.agent.name.clone()),
            )
            .on_click(cx.listener(|this, _, window, cx| this.edit_name(window, cx)))
            .into_any_element()
    }

    /// The tabs as one segmented bar, the open one raised.
    fn tabs(&self, cx: &mut Context<Self>) -> TabBar {
        TabBar::new("agent-tabs")
            .segmented()
            .small()
            .selected_index(self.tab.index())
            .children(Tab::ALL.map(|(_, label)| tab::Tab::new().label(label).cursor_pointer()))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                if let Some(tab) = Tab::from_index(*ix) {
                    this.open_tab(tab, cx);
                }
            }))
    }

    /// The agent's conversations, the newest one's tools, and its routines. A chat app's agent
    /// keeps one conversation, which only its chat app starts, so it lists none.
    fn details_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let gateway = self.agent.chat_app.is_some();
        div()
            .flex()
            .flex_col()
            .when(!gateway, |d| {
                d.child(heading("Conversations", &t))
                    .child(self.conversations(&t, cx))
            })
            .children(self.this_conversation(&t, cx))
            .child(self.routines(&t, cx))
            .into_any_element()
    }

    /// New conversation, then each of the agent's runs, newest first.
    fn conversations(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let row = |id: SharedString, label: String, children: Vec<AnyElement>| {
            patchwork_design_theme::button(id)
                .ghost()
                .accessibility_label(label)
                .h_8()
                .px_2()
                // Its icon lines up with the first letter of the section's heading.
                .mx_neg_2()
                .rounded(px(radius_sm()))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(fs_md()))
                        .children(children),
                )
        };
        let new = row(
            "agent-new-conversation".into(),
            "New conversation".into(),
            vec![
                icon(IconName::NotePencil, 15.).into_any_element(),
                "New conversation".into_any_element(),
            ],
        )
        .text_color(t.text_muted)
        .on_click(cx.listener(|this, _, window, cx| {
            if let Some(editor) = this.host.composer_editor(cx) {
                editor.update(cx, |e, cx| e.clear(window, cx));
            }
            this.focus_composer(window, cx);
        }));
        let Some(usage) = &self.usage else {
            return div()
                .flex()
                .flex_col()
                .child(new)
                .child(
                    div()
                        .id("agent-runs-loading")
                        .role(Role::Status)
                        .aria_label("Loading conversations")
                        .p_2()
                        .child(Spinner::new().with_size(gpui::px(16.)).color(t.text_muted)),
                )
                .into_any_element();
        };
        let mut list = div()
            .id("agent-runs")
            .role(Role::List)
            .aria_label("Conversations")
            .flex()
            .flex_col();
        for run in &usage.runs {
            let id = run.chat_id.clone();
            let tokens =
                run.usage.input + run.usage.cache_read + run.usage.cache_write + run.usage.output;
            let title = display_title(&run.title);
            list = list.child(
                row(
                    SharedString::from(format!("agent-run-{}", run.chat_id)),
                    format!("Open {title}"),
                    vec![
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(title)
                            .into_any_element(),
                        div()
                            .flex_none()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .font_features(tabular_figures())
                            .child(format!(
                                "{} · {}",
                                format_tokens(tokens),
                                format_relative(run.started_at),
                            ))
                            .into_any_element(),
                    ],
                )
                .role(Role::ListItem)
                .on_click(cx.listener(move |this, _, _, cx| this.open_run(&id, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .child(new)
            .child(list)
            .into_any_element()
    }

    /// The files the agent knows, with Add and Remove.
    fn knowledge_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let mut list = div()
            .id("agent-files")
            .role(Role::List)
            .aria_label("Files")
            .flex()
            .flex_col()
            .gap_0p5();
        if self.knowledge.is_empty() {
            list = list.child(empty_state("No files yet"));
        }
        for file in &self.knowledge {
            let name = file.name.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("agent-file-{}", file.name)))
                    .role(Role::ListItem)
                    .aria_label(file.name.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .h_8()
                    .px_2()
                    .rounded(px(radius_sm()))
                    .hover(|s| s.bg(t.bg_hover))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_md()))
                            .child(file.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .font_features(tabular_figures())
                            .child(format_size(file.size)),
                    )
                    .child(
                        patchwork_design_theme::button(SharedString::from(format!(
                            "agent-file-remove-{}",
                            file.name
                        )))
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .accessibility_label(format!("Remove {}", file.name))
                        .tooltip(format!("Remove {}", file.name))
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_file(&name, cx))),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .child(
                div().pt_4().pb_2().child(
                    patchwork_design_theme::action_button("agent-add-files")
                        .label("Add files…")
                        .on_click(cx.listener(|this, _, _, cx| this.add_files(cx))),
                ),
            )
            .child(list)
            .into_any_element()
    }

    /// The projects the agent may work in.
    fn access(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let local: Vec<_> = self
            .core
            .settings()
            .projects
            .into_iter()
            .filter(|p| p.host().is_none())
            .collect();
        let mut projects = div()
            .id("agent-projects")
            .role(Role::Group)
            .aria_label("Projects")
            .flex()
            .flex_col()
            .gap_2();
        if local.is_empty() {
            projects = projects.child(empty_state("No projects yet"));
        }
        for project in local {
            let on = self.agent.projects.contains(&project.id);
            let click = project.id.clone();
            projects = projects.child(
                Checkbox::new(SharedString::from(format!("agent-project-{}", project.id)))
                    .label(project.name.clone())
                    .checked(on)
                    .text_size(px(fs_md()))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_project(&click, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .child(heading("Projects", &t))
            .child(projects)
            .child(heading("Tools", &t))
            .child(self.tools(cx))
            .into_any_element()
    }

    /// What the agent's runs may use: a box per kind of call and per MCP server, checked when
    /// allowed.
    fn tools(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut list = div()
            .id("agent-tools")
            .role(Role::Group)
            .aria_label("Tools")
            .flex()
            .flex_col()
            .gap_2();
        for (kind, label) in [
            (PermissionKind::Command, "Run commands"),
            (PermissionKind::Edit, "Edit files"),
            (PermissionKind::Web, "Fetch web pages"),
        ] {
            let on = !self.agent.blocked.kinds.contains(&kind);
            list = list.child(
                Checkbox::new(SharedString::from(format!("agent-tool-{label}")))
                    .label(label)
                    .checked(on)
                    .text_size(px(fs_md()))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_kind(kind, cx))),
            );
        }
        // A blocked server that is gone stays listed, so it can be let through again.
        let mut servers = self.servers.clone();
        for name in &self.agent.blocked.servers {
            if !servers.contains(name) {
                servers.push(name.clone());
            }
        }
        for name in servers {
            let on = !self.agent.blocked.servers.contains(&name);
            let click = name.clone();
            list = list.child(
                Checkbox::new(SharedString::from(format!("agent-mcp-{name}")))
                    .label(format!("MCP: {name}"))
                    .checked(on)
                    .text_size(px(fs_md()))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_server(&click, cx))),
            );
        }
        list
    }
}

/// A list's placeholder while it has nothing in it.
fn empty_state(title: &'static str) -> Empty {
    Empty::new()
        .p_4()
        .header(EmptyHeader::new().title(EmptyTitle::new().child(title)))
}

/// `bytes` as a person reads a file's size.
fn format_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

#[cfg(test)]
mod tests {
    use super::{Tab, picked};

    #[test]
    fn picked_is_the_checked_choice() {
        assert_eq!(picked(&[false, true, false]), Some(1));
        assert_eq!(picked(&[true]), Some(0));
        // A click on the picked toggle clears the group; the pick then stays as it was.
        assert_eq!(picked(&[false, false]), None);
        assert_eq!(picked(&[]), None);
    }

    #[test]
    fn tabs_round_trip_through_their_bar_index() {
        for (ix, (tab, _)) in Tab::ALL.into_iter().enumerate() {
            assert_eq!(tab.index(), ix);
            assert_eq!(Tab::from_index(ix), Some(tab));
        }
        assert_eq!(Tab::from_index(Tab::ALL.len()), None);
    }
}
