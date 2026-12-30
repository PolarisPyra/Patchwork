use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::{fs_lg, fs_md, radius_lg, theme};
use crate::shared::{Haptic, haptic};

use super::Sheet;
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon, row, scroll, text};

const ROW: f32 = 48.0;
const LIST_MOST: f32 = 400.0;

pub(super) fn location(cx: &App) -> Option<(Option<String>, Option<String>)> {
    let session = Session::get(cx);
    if session.chats.open.is_some() {
        return None;
    }
    let draft = session.chats.draft.as_ref()?;
    Some((draft.project_id.clone(), draft.folder_id.clone()))
}

pub(super) fn label(cx: &App) -> Option<String> {
    let (project_id, folder_id) = location(cx)?;
    let Some(pid) = project_id else {
        return Some("No project".to_string());
    };
    let session = Session::get(cx);
    let Some(project) = session.projects.find(&pid) else {
        return Some("No project".to_string());
    };
    if let Some(fid) = folder_id
        && let Some(folder) = project.folders.iter().find(|f| f.id == fid)
    {
        return Some(format!("{} / {}", project.name, folder.name));
    }
    Some(project.name.clone())
}

pub(super) fn open(shell: &mut Shell, cx: &mut Cx<'_>) {
    if location(cx).is_none() {
        return;
    }
    loom_android::call("keyboard_hide", "");
    Session::load_projects(cx);
    shell.screens.chat.closing = false;
    shell.screens.chat.sheet = Some(Sheet::Project);
    shell.refresh();
}

fn pick(shell: &mut Shell, project_id: Option<String>, folder_id: Option<String>, cx: &mut Cx<'_>) {
    haptic(Haptic::VirtualKey, cx);
    Session::pick_draft_location(project_id, folder_id, cx);
    super::close_sheet(shell);
}

fn target_row(
    key: String,
    name: String,
    chosen: bool,
    target: (Option<String>, Option<String>),
    cx: &App,
) -> Element {
    let t = theme(cx);
    let glyph = if target.0.is_some() {
        "folder-simple"
    } else {
        "chat-circle"
    };
    let indent = if target.1.is_some() { 24.0 } else { 0.0 };
    let (project_id, folder_id) = target;
    let label = if chosen {
        format!("{name}, selected")
    } else {
        name.clone()
    };
    let mut line = row()
        .with_key(key)
        .h(ROW)
        .pad_left(20.0 + indent)
        .pad_right(20.0)
        .gap(12.0)
        .press(t.bg_hover)
        .label(&label)
        .with_child(icon(glyph, 18.0, t.text_muted))
        .with_child(text(name).size(fs_md()).fg(t.text).lines(1).grow(1.0));
    if chosen {
        line = line.with_child(icon("check", 20.0, t.text));
    }
    line.tap(move |shell, cx| pick(shell, project_id.clone(), folder_id.clone(), cx))
}

pub(super) fn rows(cx: &App) -> Vec<Element> {
    let t = theme(cx);
    let Some((picked_project, picked_folder)) = location(cx) else {
        return Vec::new();
    };
    let session = Session::get(cx);
    let mut list = col();
    list = list.with_child(target_row(
        "project-none".to_string(),
        "No project".to_string(),
        picked_project.is_none(),
        (None, None),
        cx,
    ));
    if !session.projects.loaded {
        list = list.with_child(
            text("Loading projects")
                .size(fs_md())
                .fg(t.text_muted)
                .pad_h(20.0)
                .pad_v(14.0),
        );
    }
    let mut active_projects: Vec<_> = session
        .projects
        .list
        .iter()
        .filter(|p| p.archived_at.is_none())
        .collect();
    active_projects.sort_by_key(|p| !p.pinned);
    for project in active_projects {
        let on_root =
            picked_project.as_deref() == Some(project.id.as_str()) && picked_folder.is_none();
        list = list.with_child(target_row(
            format!("project-{}", project.id),
            project.name.clone(),
            on_root,
            (Some(project.id.clone()), None),
            cx,
        ));
        for folder in &project.folders {
            let on_folder = picked_project.as_deref() == Some(project.id.as_str())
                && picked_folder.as_deref() == Some(folder.id.as_str());
            list = list.with_child(target_row(
                format!("folder-{}", folder.id),
                folder.name.clone(),
                on_folder,
                (Some(project.id.clone()), Some(folder.id.clone())),
                cx,
            ));
        }
    }
    vec![
        text("Project")
            .with_key("projects-sheet-title")
            .size(fs_lg())
            .bold()
            .fg(t.text)
            .pad_h(20.0)
            .pad_v(8.0),
        scroll()
            .with_key("projects-sheet-list")
            .prop("grow", 0.0_f32)
            .max_h(LIST_MOST)
            .radius(radius_lg())
            .with_child(list),
    ]
}
