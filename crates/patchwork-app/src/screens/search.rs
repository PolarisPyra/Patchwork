//! What search lists, from the window's state: actions, then every chat and task by project,
//! then the projects.

use patchwork_client::AppState;
use patchwork_services::core::chats::Role as MessageRole;
use crate::search::{Action, Item};
use crate::settings::{key_label, page_commands};
use patchwork_ui::text::display_title;

use crate::chat::panes::Preset;
use crate::window::Workspace;
use crate::sidebar::RowStatus;

/// What search lists: actions, then every chat and task by project, then the projects.
pub(crate) fn items(w: &Workspace, cx: &gpui::App) -> Vec<Item> {
    let item = |group: &str, label: String, hint: Option<String>, action| Item {
        group: group.into(),
        label,
        hint,
        action,
    };
    let new_key = key_label(&w.core, "chat.new");
    let project = w.project(cx);
    let mut items = vec![item(
        "Actions",
        "New chat".into(),
        new_key.clone().filter(|_| project.is_none()),
        Action::NewChat,
    )];
    if let Some(project) = project {
        items.push(item(
            "Actions",
            format!("New task in {}", project.name),
            new_key,
            Action::NewTask(project.id.clone()),
        ));
        items.push(item(
            "Actions",
            format!("New task in a worktree of {}", project.name),
            None,
            Action::NewWorktreeTask(project.id.clone()),
        ));
        items.push(item(
            "Actions",
            "Switch Git branch".into(),
            key_label(&w.core, "git.switchBranch"),
            Action::SwitchBranch,
        ));
    }
    let chat = w.chat.as_ref();
    // The reply the checks are for: the last one the open task got.
    let checkable = chat.filter(|_| project.is_some()).and_then(|t| {
        t.messages
            .iter()
            .rev()
            .find(|m| m.role == MessageRole::Assistant && !m.is_streaming())
    });
    if let Some(reply) = checkable {
        items.push(item(
            "Actions",
            "Run checks for the open task".into(),
            None,
            Action::RunChecks(reply.id.clone()),
        ));
    }
    if let Some(chat) = chat {
        items.push(item(
            "Actions",
            "Conversation outline".into(),
            key_label(&w.core, "chat.outline"),
            Action::ChatOutline,
        ));
        items.push(item(
            "Actions",
            "Copy chat as Markdown".into(),
            None,
            Action::CopyChatMarkdown(chat.id.clone()),
        ));
        items.push(item(
            "Actions",
            "Export chat as Markdown…".into(),
            None,
            Action::ExportChatMarkdown(chat.id.clone()),
        ));
    }
    if let Some(chat) = chat.filter(|t| t.parent.is_none()) {
        if !chat.messages.is_empty() {
            items.push(item(
                "Actions",
                "Prepare task handoff…".into(),
                None,
                Action::PrepareHandoff,
            ));
            items.push(item(
                "Actions",
                "Task activity timeline…".into(),
                None,
                Action::ActivityReplay,
            ));
        }
        items.push(item(
            "Actions",
            "Change this chat’s background".into(),
            None,
            Action::ChatBackground(chat.id.clone()),
        ));
    }
    items.push(item(
        "Actions",
        "Needs attention".into(),
        key_label(&w.core, "chat.attentionInbox"),
        Action::AttentionInbox,
    ));
    items.push(item(
        "Actions",
        "Switch model".into(),
        key_label(&w.core, "chat.switchModel"),
        Action::SwitchModel,
    ));
    items.push(item(
        "Actions",
        if AppState::get(cx).settings.compact_tools {
            "Disable compact tool activity".into()
        } else {
            "Enable compact tool activity".into()
        },
        None,
        Action::ToggleCompactTools,
    ));
    items.push(item(
        "Actions",
        "Prompt templates…".into(),
        None,
        Action::PromptTemplates,
    ));
    items.push(item(
        "Actions",
        "Run workflow template…".into(),
        None,
        Action::Workflows,
    ));
    items.push(item(
        "Actions",
        "Toggle focus mode".into(),
        key_label(&w.core, "view.focusMode"),
        Action::Command("view.focusMode"),
    ));
    items.push(item(
        "Actions",
        "Toggle theme".into(),
        None,
        Action::ToggleTheme,
    ));
    items.push(item(
        "Actions",
        "Search prompt history".into(),
        key_label(&w.core, "chat.promptHistory"),
        Action::PromptHistory,
    ));
    items.push(item(
        "Actions",
        "Open settings".into(),
        key_label(&w.core, "settings.open"),
        Action::OpenSettings,
    ));
    items.push(item(
        "Actions",
        "Open folder…".into(),
        None,
        Action::OpenFolder,
    ));
    pane_items(w, &mut items);
    let projects = &AppState::get(cx).settings.projects;
    items.extend(
        AppState::get(cx)
            .chats
            .iter()
            .filter(|t| t.archived_at.is_none() && t.parent.is_none())
            .map(|t| {
                let project = t
                    .project_id
                    .as_ref()
                    .and_then(|id| projects.iter().find(|p| &p.id == id));
                let group = project.map_or("Chats", |p| p.name.as_str());
                item(
                    group,
                    display_title(&t.title),
                    match RowStatus::of(t, false) {
                        RowStatus::Waiting => Some("Needs approval".into()),
                        RowStatus::Working => Some("Running".into()),
                        RowStatus::Failed => Some("Failed".into()),
                        RowStatus::Unread => Some("Unread".into()),
                        RowStatus::Idle => None,
                    },
                    Action::OpenChat(t.id.clone()),
                )
            }),
    );
    items.extend(
        projects
            .iter()
            .filter(|p| p.archived_at.is_none())
            .map(|p| {
                item(
                    "Projects",
                    p.name.clone(),
                    Some(p.path.clone()),
                    Action::OpenProject(p.id.clone()),
                )
            }),
    );
    items.extend(crate::settings::destinations().map(|hit| {
        let (name, section) = hit.labels();
        item(
            "Settings",
            name.into(),
            Some(section.into()),
            Action::Setting(hit),
        )
    }));
    items
}

/// The pane commands with their keys, the layouts to lay the panes out as, and saving the
/// current layout.
fn pane_items(w: &Workspace, items: &mut Vec<Item>) {
    let item = |label: String, hint: Option<String>, action| Item {
        group: "Panes".into(),
        label,
        hint,
        action,
    };
    for (id, title) in page_commands("Panes") {
        items.push(item(
            title.into(),
            key_label(&w.core, id),
            Action::Command(id),
        ));
    }
    for (at, preset) in Preset::ALL.iter().enumerate() {
        items.push(item(
            format!("Layout: {}", preset.label()),
            None,
            Action::Preset(at),
        ));
    }
    for (name, _) in &w.named_layouts {
        items.push(item(
            format!("Layout: {name}"),
            None,
            Action::Layout(name.clone()),
        ));
    }
    for (name, _) in &w.named_layouts {
        items.push(item(
            format!("Remove layout \u{201c}{name}\u{201d}"),
            None,
            Action::RemoveLayout(name.clone()),
        ));
    }
    items.push(item(
        "Save layout…".into(),
        None,
        Action::SaveLayout(String::new()),
    ));
}
