use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use patchwork_client::RemoteProjectsStore;
use patchwork_domain::projects::ProjectSort;
use patchwork_protocol::app::ProjectInfo;
use patchwork_protocol::chats::Chat;

use super::UNTITLED;

pub(crate) const OTHER_CHATS: &str = "Other chats";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Group<'a> {
    pub(crate) key: Option<String>,
    pub(crate) name: String,
    pub(crate) pinned: bool,
    pub(crate) chats: Vec<&'a Chat>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Groups<'a> {
    pub(crate) chats: Vec<&'a Chat>,
    pub(crate) projects: Vec<Group<'a>>,
}

#[must_use]
pub(crate) fn groups<'a>(
    chats: &'a [Chat],
    projects: &[ProjectInfo],
    sort: ProjectSort,
) -> Groups<'a> {
    let mut out = Groups::default();
    let archived_projects: HashSet<&str> = projects
        .iter()
        .filter(|p| p.archived_at.is_some())
        .map(|p| p.id.as_str())
        .collect();
    let mut listed: Vec<(usize, Group<'a>)> = projects
        .iter()
        .filter(|p| p.archived_at.is_none())
        .enumerate()
        .map(|(ix, project)| {
            (
                ix,
                Group {
                    key: Some(project.id.clone()),
                    name: project.name.clone(),
                    pinned: project.pinned,
                    chats: Vec::new(),
                },
            )
        })
        .collect();
    for chat in chats.iter().filter(|c| c.archived_at.is_none()) {
        if let Some(pid) = chat.project_id.as_deref() {
            if archived_projects.contains(pid) {
                continue;
            }
            if let Some((_, own)) = listed
                .iter_mut()
                .find(|(_, group)| group.key.as_deref() == Some(pid))
            {
                own.chats.push(chat);
                continue;
            }
        }
        out.chats.push(chat);
    }
    out.chats
        .sort_by_key(|c| (!c.pinned, c.position, Reverse(c.created_at)));
    for (_, group) in &mut listed {
        group
            .chats
            .sort_by_key(|c| (!c.pinned, c.position, Reverse(c.created_at)));
    }
    listed.sort_by(|(ia, a), (ib, b)| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| match sort {
                ProjectSort::Manual => std::cmp::Ordering::Equal,
                ProjectSort::Recent => {
                    let ta = a.chats.iter().map(|c| c.updated_at).max().unwrap_or(0);
                    let tb = b.chats.iter().map(|c| c.updated_at).max().unwrap_or(0);
                    tb.cmp(&ta)
                }
                ProjectSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            })
            .then_with(|| ia.cmp(ib))
    });
    out.projects = listed.into_iter().map(|(_, group)| group).collect();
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
    found.sort_by_key(|c| Reverse(c.updated_at));
    found
}

#[must_use]
pub(crate) fn archived(chats: &[Chat]) -> Vec<&Chat> {
    let mut list: Vec<_> = chats.iter().filter(|c| c.archived_at.is_some()).collect();
    list.sort_by_key(|c| Reverse(c.archived_at));
    list
}

#[must_use]
pub(crate) fn archived_projects(projects: &[ProjectInfo]) -> Vec<&ProjectInfo> {
    let mut list: Vec<_> = projects
        .iter()
        .filter(|p| p.archived_at.is_some())
        .collect();
    list.sort_by_key(|p| Reverse(p.archived_at));
    list
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectRow {
    pub(crate) id: Option<String>,
    pub(crate) name: String,
    pub(crate) pinned: bool,
    pub(crate) chats: usize,
    pub(crate) ids: Vec<String>,
    pub(crate) latest: Option<(String, u64)>,
}

#[must_use]
pub(crate) fn project_rows(
    projects: &RemoteProjectsStore,
    chats: &[Chat],
    sort: ProjectSort,
) -> Vec<ProjectRow> {
    let archived_ids: HashSet<&str> = projects
        .list
        .iter()
        .filter(|p| p.archived_at.is_some())
        .map(|p| p.id.as_str())
        .collect();
    let mut rows: Vec<(usize, ProjectRow)> = projects
        .list
        .iter()
        .filter(|p| p.archived_at.is_none())
        .enumerate()
        .map(|(ix, p)| {
            (
                ix,
                ProjectRow {
                    id: Some(p.id.clone()),
                    name: p.name.clone(),
                    pinned: p.pinned,
                    chats: 0,
                    ids: Vec::new(),
                    latest: None,
                },
            )
        })
        .collect();
    let mut indexes: HashMap<&str, Vec<usize>> = HashMap::new();
    for (ix, project) in projects
        .list
        .iter()
        .filter(|p| p.archived_at.is_none())
        .enumerate()
    {
        indexes.entry(&project.id).or_default().push(ix);
    }
    let mut loose = ProjectRow {
        id: None,
        name: OTHER_CHATS.into(),
        pinned: false,
        chats: 0,
        ids: Vec::new(),
        latest: None,
    };
    let add = |row: &mut ProjectRow, chat: &Chat| {
        row.chats += 1;
        row.ids.push(chat.id.clone());
        if row
            .latest
            .as_ref()
            .is_none_or(|(_, at)| chat.updated_at >= *at)
        {
            row.latest = Some((super::title_of(chat), chat.updated_at));
        }
    };
    for chat in chats.iter().filter(|chat| chat.archived_at.is_none()) {
        if let Some(pid) = chat.project_id.as_deref() {
            if archived_ids.contains(pid) {
                continue;
            }
            if let Some(indices) = indexes.get(pid) {
                for &ix in indices {
                    add(&mut rows[ix].1, chat);
                }
                continue;
            }
        }
        add(&mut loose, chat);
    }
    rows.sort_by(|(ia, a), (ib, b)| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| match sort {
                ProjectSort::Manual => std::cmp::Ordering::Equal,
                ProjectSort::Recent => {
                    let ta = a.latest.as_ref().map_or(0, |(_, at)| *at);
                    let tb = b.latest.as_ref().map_or(0, |(_, at)| *at);
                    tb.cmp(&ta)
                }
                ProjectSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            })
            .then_with(|| ia.cmp(ib))
    });
    let mut out: Vec<ProjectRow> = rows.into_iter().map(|(_, row)| row).collect();
    if loose.chats > 0 {
        out.push(loose);
    }
    out
}
