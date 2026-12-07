use std::collections::HashMap;

use patchwork_client::RemoteProjectsStore;
use patchwork_protocol::app::ProjectInfo;
use patchwork_protocol::chats::{Chat, ChatStatus};

use super::UNTITLED;

pub(crate) const OTHER_CHATS: &str = "Other chats";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum GroupKey {
    Project(Option<String>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Group<'a> {
    pub(crate) key: GroupKey,
    pub(crate) name: String,
    pub(crate) chats: Vec<&'a Chat>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Groups<'a> {
    pub(crate) chats: Vec<&'a Chat>,
    pub(crate) projects: Vec<Group<'a>>,
}

#[must_use]
pub(crate) fn groups<'a>(chats: &'a [Chat], projects: &[ProjectInfo]) -> Groups<'a> {
    let mut out = Groups::default();
    let mut listed: Vec<Group<'a>> = projects
        .iter()
        .map(|project| Group {
            key: GroupKey::Project(Some(project.id.clone())),
            name: project.name.clone(),
            chats: Vec::new(),
        })
        .collect();
    for chat in chats.iter().filter(|c| c.archived_at.is_none()) {
        if chat.project_id.is_none() {
            out.chats.push(chat);
            continue;
        }
        let own = chat.project_id.as_deref().and_then(|id| {
            listed
                .iter_mut()
                .find(|group| matches!(&group.key, GroupKey::Project(Some(known)) if known == id))
        });
        if let Some(own) = own {
            own.chats.push(chat);
        } else {
            out.chats.push(chat);
        }
    }
    out.chats
        .sort_by_key(|c| (!c.pinned, std::cmp::Reverse(c.updated_at)));
    for group in &mut listed {
        group
            .chats
            .sort_by_key(|c| (!c.pinned, std::cmp::Reverse(c.updated_at)));
    }
    out.projects = listed;
    out
}

#[must_use]
pub(crate) fn search_chats<'a>(chats: &'a [Chat], query: &str) -> Vec<&'a Chat> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = chats
        .iter()
        .filter(|c| {
            c.archived_at.is_none()
                && (query.is_empty()
                    || if c.title.trim().is_empty() {
                        UNTITLED.to_lowercase().contains(&query)
                    } else {
                        c.title.to_lowercase().contains(&query)
                    })
        })
        .collect();
    found.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    found
}

#[must_use]
pub(crate) fn archived(chats: &[Chat]) -> Vec<&Chat> {
    let mut list: Vec<_> = chats.iter().filter(|c| c.archived_at.is_some()).collect();
    list.sort_by_key(|c| std::cmp::Reverse(c.archived_at));
    list
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectRow {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) chats: usize,
    pub(crate) ids: Vec<String>,
    pub(crate) running: usize,
    pub(crate) latest: Option<(String, u64)>,
}

#[must_use]
pub(crate) fn project_rows(projects: &RemoteProjectsStore, chats: &[Chat]) -> Vec<ProjectRow> {
    let mut rows: Vec<_> = projects
        .list
        .iter()
        .map(|p| ProjectRow {
            id: Some(p.id.clone()),
            name: p.name.clone(),
            chats: 0,
            ids: Vec::new(),
            running: 0,
            latest: None,
        })
        .collect();
    let mut indexes: HashMap<&str, Vec<usize>> = HashMap::new();
    for (ix, project) in projects.list.iter().enumerate() {
        indexes.entry(&project.id).or_default().push(ix);
    }
    let mut loose = ProjectRow {
        id: None,
        name: OTHER_CHATS.into(),
        chats: 0,
        ids: Vec::new(),
        running: 0,
        latest: None,
    };
    let add = |row: &mut ProjectRow, chat: &Chat| {
        row.chats += 1;
        row.ids.push(chat.id.clone());
        row.running += usize::from(chat.status == ChatStatus::Running);
        if row
            .latest
            .as_ref()
            .is_none_or(|(_, at)| chat.updated_at >= *at)
        {
            row.latest = Some((super::title_of(chat), chat.updated_at));
        }
    };
    for chat in chats.iter().filter(|chat| chat.archived_at.is_none()) {
        if let Some(indices) = chat.project_id.as_deref().and_then(|id| indexes.get(id)) {
            for &ix in indices {
                add(&mut rows[ix], chat);
            }
        } else {
            add(&mut loose, chat);
        }
    }
    if loose.chats > 0 {
        rows.push(loose);
    }
    rows
}
