//! Settings → Projects: the projects Patchwork knows, whether checks run after every task in each,
//! and the conversations other agents saved that can be imported.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui::{Anchor, AnyElement, FontWeight, SharedString, Window, div, prelude::*, px};
use patchwork_domain::import::{ImportScan, ImportSource};
use patchwork_ui::logos::{agent_label, agent_logo};
use patchwork_ui::switch;

use crate::settings::controls::{Section, alert, empty, token_row};
use super::themes::project_look;
use crate::settings::{SettingsDialog, SettingsEvent};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, theme};

const KNOWLEDGE_FILES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    "README.md",
    "docs/architecture.md",
    ".github/copilot-instructions.md",
];

#[derive(Default)]
pub struct ProjectsState {
    error: Option<String>,
    /// What each source holds, once scanned.
    scans: Vec<ImportScan>,
    asked: bool,
    /// The source being imported.
    busy: Option<ImportSource>,
    import_error: Option<String>,
    knowledge: HashMap<String, Vec<String>>,
}

/// The name a source shows (`SOURCE_LABELS`): its agent's, but OpenCode's files are plain "OpenCode".
pub fn source_label(source: ImportSource) -> &'static str {
    match source {
        ImportSource::OpenCode => "OpenCode",
        _ => source.agent().map_or("", agent_label),
    }
}

impl SettingsDialog {
    fn scan_imports(&mut self, sources: Vec<ImportSource>, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        self.run(
            move || {
                sources
                    .into_iter()
                    .map(|s| core.scan_imports(s))
                    .collect::<Vec<_>>()
            },
            |d, scans, _| {
                d.projects
                    .scans
                    .retain(|s| !scans.iter().any(|n| n.kind == s.kind));
                d.projects.scans.extend(scans);
            },
            cx,
        );
    }

    fn import_from(&mut self, source: ImportSource, cx: &mut Context<Self>) {
        self.projects.busy = Some(source);
        self.projects.import_error = None;
        let core = Arc::clone(&self.core);
        self.run(
            move || core.import_chats(&[source]),
            move |d, out, cx| {
                d.projects.busy = None;
                if let Err(e) = out {
                    d.projects.import_error = Some(e.to_string());
                }
                // Importing adds projects and chats on the backend.
                d.settings = d.core.settings();
                cx.emit(SettingsEvent::Changed);
                cx.emit(SettingsEvent::ChatsChanged);
                d.scan_imports(vec![source], cx);
            },
            cx,
        );
    }

    fn remove_project(&mut self, id: String, cx: &mut Context<Self>) {
        self.projects.error = None;
        let core = Arc::clone(&self.core);
        self.run(
            move || core.remove_project(&id),
            |d, out, cx| {
                if let Err(e) = out {
                    d.projects.error = Some(e.to_string());
                }
                d.settings = d.core.settings();
                cx.emit(SettingsEvent::Changed);
                cx.emit(SettingsEvent::ChatsChanged);
            },
            cx,
        );
    }

    fn scan_knowledge(&mut self, projects: Vec<(String, String)>, cx: &mut Context<Self>) {
        self.run(
            move || {
                projects
                    .into_iter()
                    .map(|(id, path)| {
                        let root = Path::new(&path);
                        let found = KNOWLEDGE_FILES
                            .iter()
                            .filter(|rel| root.join(rel).is_file())
                            .map(|rel| (*rel).to_string())
                            .collect();
                        (id, found)
                    })
                    .collect::<HashMap<_, _>>()
            },
            |d, map, _| {
                d.projects.knowledge = map;
            },
            cx,
        );
    }

    fn open_project_knowledge(&mut self, root: String, rel: String, cx: &mut Context<Self>) {
        self.projects.error = None;
        self.run(
            move || {
                patchwork_services::platform::open_in_editor(&root, &rel, None)
                    .map_err(|e| e.to_string())
            },
            |d, out, _| {
                if let Err(e) = out {
                    d.projects.error = Some(e);
                }
            },
            cx,
        );
    }

    fn create_project_agents_md(
        &mut self,
        project_id: String,
        root: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.projects.error = None;
        self.run(
            move || {
                let target = Path::new(&root).join("AGENTS.md");
                if !target.exists() {
                    let mut file = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)
                        .map_err(|e| e.to_string())?;
                    writeln!(file, "# {name}\n\n## Conventions\n\n## Commands")
                        .map_err(|e| e.to_string())?;
                }
                patchwork_services::platform::open_in_editor(&root, "AGENTS.md", None)
                    .map_err(|e| e.to_string())?;
                Ok::<String, String>(project_id)
            },
            |d, out, _| match out {
                Ok(id) => {
                    let files = d.projects.knowledge.entry(id).or_default();
                    if !files.iter().any(|f| f == "AGENTS.md") {
                        files.insert(0, "AGENTS.md".to_string());
                    }
                }
                Err(e) => d.projects.error = Some(e),
            },
            cx,
        );
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let sources = ImportSource::offered(&d.settings.agents);
    if !std::mem::replace(&mut d.projects.asked, true) {
        d.scan_imports(sources.clone(), cx);
        let local_projects: Vec<(String, String)> = d
            .settings
            .projects
            .iter()
            .filter(|p| p.host().is_none())
            .map(|p| (p.id.clone(), p.path.clone()))
            .collect();
        if !local_projects.is_empty() {
            d.scan_knowledge(local_projects, cx);
        }
    }
    let checks = d.settings.checks.clone();
    let after_every_task = checks.after_every_task;

    let default_row = token_row("Run checks after every task", &t).child(
        switch(
            "checks-default",
            "Run checks after every task",
            after_every_task,
            &t,
        )
        // In line with each project's switch, which has its remove button after it.
        .when(!d.settings.projects.is_empty(), gpui::Styled::mr_10)
        .on_click(cx.listener(move |d, _, _, cx| {
            d.update(|s| s.checks.after_every_task = !after_every_task, cx);
        })),
    );

    let accent = t.accent_text;
    let named: Vec<_> = d
        .settings
        .projects
        .iter()
        .map(|p| (p.id.clone(), p.name.clone()))
        .collect();
    let mut looks: Vec<_> = named
        .iter()
        .map(|(id, name)| Some(project_look(d, id, name, window, cx)))
        .collect();
    let dialog = cx.entity();
    let projects = d.settings.projects.iter().zip(&mut looks).map(|(p, look)| {
        let own = checks.projects.get(&p.id).copied();
        let on = own.unwrap_or(after_every_task);
        let (follow, toggle, remove) = (p.id.clone(), p.id.clone(), p.id.clone());
        let knowledge_btn = p.host().is_none().then(|| {
            let files = d.projects.knowledge.get(&p.id).cloned().unwrap_or_default();
            let count = files.len();
            let tip = if count == 0 {
                format!("Knowledge files in {}", p.name)
            } else {
                format!("Knowledge files in {} ({count})", p.name)
            };
            let dialog = dialog.clone();
            let project_id = p.id.clone();
            let project_root = p.path.clone();
            let project_name = p.name.clone();
            patchwork_ui::button(SharedString::from(format!("project-knowledge-{}", p.id)))
                .ghost()
                .small()
                .icon(IconName::FileText)
                .accessibility_label(tip.clone())
                .tooltip(tip)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for rel in &files {
                        let dialog = dialog.clone();
                        let root = project_root.clone();
                        let rel_copy = rel.clone();
                        menu = menu.item(PopupMenuItem::new(format!("Open {rel}")).on_click(
                            move |_, _, cx| {
                                let root = root.clone();
                                let rel = rel_copy.clone();
                                dialog.update(cx, |d, cx| {
                                    d.open_project_knowledge(root, rel, cx);
                                });
                            },
                        ));
                    }
                    if !files.iter().any(|f| f == "AGENTS.md") {
                        let dialog = dialog.clone();
                        let id = project_id.clone();
                        let root = project_root.clone();
                        let name = project_name.clone();
                        menu = menu.item(PopupMenuItem::new("Create AGENTS.md").on_click(
                            move |_, _, cx| {
                                let id = id.clone();
                                let root = root.clone();
                                let name = name.clone();
                                dialog.update(cx, |d, cx| {
                                    d.create_project_agents_md(id, root, name, cx);
                                });
                            },
                        ));
                    }
                    menu.min_w(px(200.))
                })
        });
        div()
            .id(SharedString::from(format!("project-{}", p.id)))
            .role(gpui::Role::Group)
            .aria_label(SharedString::from(p.name.clone()))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2p5()
            .child(
                div().min_w_0().flex_1().child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(p.name.clone()),
                ),
            )
            .when(own.is_some(), |row| {
                row.child(
                    patchwork_ui::button(SharedString::from(format!("checks-follow-{}", p.id)))
                        .text()
                        .accessibility_label(format!(
                            "Use the default checks setting in {}",
                            p.name
                        ))
                        .group("checks-follow")
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_size(px(fs_sm()))
                                .text_color(accent)
                                .group_hover("checks-follow", gpui::Styled::underline)
                                .child("Use the default"),
                        )
                        .on_click(cx.listener(move |d, _, _, cx| {
                            let id = follow.clone();
                            d.update(
                                |s| {
                                    s.checks.projects.remove(&id);
                                },
                                cx,
                            );
                        })),
                )
            })
            .children(knowledge_btn)
            .children(look.take().into_iter().flatten())
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("Checks"),
            )
            .child(
                switch(
                    SharedString::from(format!("checks-{}", p.id)),
                    format!("Run checks after every task in {}", p.name),
                    on,
                    &t,
                )
                .on_click(cx.listener(move |d, _, _, cx| {
                    let id = toggle.clone();
                    d.update(
                        |s| {
                            s.checks.projects.insert(id, !on);
                        },
                        cx,
                    );
                })),
            )
            .child(
                patchwork_ui::button(SharedString::from(format!("project-remove-{}", p.id)))
                    .ghost()
                    .small()
                    .icon(IconName::Trash)
                    .accessibility_label(format!("Remove {}", p.name))
                    .tooltip(format!("Remove {}", p.name))
                    .on_click(cx.listener(move |d, _, _, cx| d.remove_project(remove.clone(), cx))),
            )
    });
    let projects: Vec<_> = projects.collect();
    let no_projects = projects.is_empty();

    let busy = d.projects.busy;
    let imports = sources.into_iter().filter_map(|source| {
        let agent = source.agent()?;
        let scan = d.projects.scans.iter().find(|s| s.kind == source);
        let disabled = busy.is_some() || scan.is_none_or(|s| s.new == 0);
        let label = source_label(source);
        Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2p5()
                .child(agent_logo(agent, None, 20.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label)),
                )
                .child(
                    patchwork_ui::action_button(SharedString::from(format!("import-{label}")))
                        .disabled(disabled)
                        .accessibility_label(format!("Import from {label}"))
                        .loading(busy == Some(source))
                        .label("Import")
                        .when(!disabled, |b| {
                            b.on_click(cx.listener(move |d, _, _, cx| d.import_from(source, cx)))
                        }),
                ),
        )
    });
    let imports: Vec<_> = imports.collect();

    let run_setup = patchwork_ui::action_button("run-setup")
        .label("Run setup again")
        .on_click(cx.listener(|d, _, _, cx| d.update(|s| s.onboarded = false, cx)));
    div()
        .flex()
        .flex_col()
        .children(
            d.projects
                .error
                .clone()
                .map(|e| alert("projects-error", e).pt_0().pb_3()),
        )
        .child(
            Section::new("Projects")
                .action(run_setup)
                .child(default_row)
                .when(no_projects, |col| col.child(empty("No projects yet", &t)))
                .children(projects),
        )
        .child(
            Section::new("Imports").children(imports).children(
                d.projects
                    .import_error
                    .clone()
                    .map(|e| alert("imports-error", e).px_4().pb_2p5()),
            ),
        )
        .into_any_element()
}
