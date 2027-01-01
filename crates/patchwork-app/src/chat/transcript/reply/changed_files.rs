//! What a reply's files look like now, and the two lists under a reply that show them: its produced
//! files and its changed files.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use crate::nav::View;
use crate::window::Workspace;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::Sizable as _;

use gpui::{Div, ObjectFit, Role, SharedString, div, img, prelude::*, px};
use patchwork_client::local::core::orchestration::changes::checkpoint;
use patchwork_client::local::core::orchestration::changes::turn_files::{
    TurnFile, TurnFileState, turns_files_with_sizes,
};
use patchwork_client::local::core::chats::{Message, Role as MessageRole, TurnTrees};
use patchwork_client::local::core::{
    source_control::FileChange,
    projects::{
        FileMedia, MAX_MEDIA_PATHS, PreviewKind, file_media, missing_files_with_sizes,
        remote_file_media_from_sizes, remote_file_sizes,
    },
};

use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, fs_xs, radius, radius_sm, Theme};
use patchwork_ui::text::{base_name, dir_name};
use patchwork_ui::icons::icon;
use patchwork_client::{GitModel, ReplyFiles};

/// Most files the summary lists; the rest are in the Changes view.
const SUMMARY_FILES: usize = 5;
/// Most files the cards show, as the summary lists most of its files.
const SHOWN_CARDS: usize = 3;
const BYTE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
/// Replies whose files are kept, across the chats opened; past it, those of chats no pane shows
/// are let go, and read again if their chat is opened again.
const KEPT_REPLY_FILES: usize = 400;
/// Recent messages always kept warm alongside the scrolled viewport, matching the initial open hold.
const RECENT_REPLIES: usize = 10;
/// Rows padded before and after the transcript scroll top when deciding which replies are in view.
const VIEWPORT_BEFORE: usize = 12;
const VIEWPORT_AFTER: usize = 48;
/// Debounce window before re-reading already-loaded replies after a file-watcher burst.
const REPLY_FILES_DEBOUNCE: Duration = Duration::from_millis(500);

/// A reply whose files are to be read.
struct StaleReply {
    id: String,
    files: Vec<String>,
    turn: Option<TurnTrees>,
    /// The message that asked for a reply still running, whose turn has no end snapshot yet.
    asked: Option<String>,
}

/// What was read of a reply's files, to keep in its [`ReplyFiles`].
struct ReadReply {
    id: String,
    turn_files: Option<Vec<TurnFile>>,
    missing: HashSet<String>,
    media: Option<Vec<FileMedia>>,
}

/// Reads the files of `replies` in the project at `root`, together: a chat of many replies names
/// the same files over and over, and a `git` command for each would fill every core.
fn read_reply_files(root: &str, chat_id: &str, replies: Vec<StaleReply>) -> Vec<ReadReply> {
    let mut at = Vec::new();
    let mut turns = Vec::new();
    for (index, reply) in replies.iter().enumerate() {
        let turn = reply.turn.clone().or_else(|| {
            let asked = reply.asked.as_ref()?;
            checkpoint::turn_so_far(root, chat_id, asked, &reply.files)
        });
        if let Some(turn) = turn {
            at.push(index);
            turns.push((turn, reply.files.clone()));
        }
    }
    let paths: Vec<String> = replies
        .iter()
        .flat_map(|reply| &reply.files)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .cloned()
        .collect();
    let remote_sizes = remote_file_sizes(root, &paths);
    let read = turns_files_with_sizes(root, &turns, remote_sizes.as_ref()).unwrap_or_else(|e| {
        log::warn!(
            error:% = e;
            "could not read the turns' files: {{error}}"
        );
        Vec::new()
    });
    let mut turn_files: HashMap<usize, Vec<TurnFile>> = at
        .into_iter()
        .zip(read)
        .filter_map(|(index, files)| Some((index, files?)))
        .collect();
    let missing: HashSet<String> = missing_files_with_sizes(root, &paths, remote_sizes.as_ref())
        .into_iter()
        .collect();
    let media: Option<HashMap<String, FileMedia>> = match &remote_sizes {
        Some(Ok(sizes)) => Some(
            remote_file_media_from_sizes(root, &paths, sizes)
                .into_iter()
                .map(|file| (file.path.clone(), file))
                .collect(),
        ),
        Some(Err(e)) => {
            log::warn!(
                error:% = e;
                "could not read the replies' files: {{error}}"
            );
            None
        }
        None => paths
            .chunks(MAX_MEDIA_PATHS)
            .map(|paths| file_media(root, paths))
            .collect::<Result<Vec<_>, _>>()
            .inspect_err(|e| {
                log::warn!(
                    error:% = e;
                    "could not read the replies' files: {{error}}"
                );
            })
            .ok()
            .map(|media| {
                media
                    .into_iter()
                    .flatten()
                    .map(|file| (file.path.clone(), file))
                    .collect()
            }),
    };
    replies
        .into_iter()
        .enumerate()
        .map(|(index, reply)| {
            let of_reply = |media: &HashMap<String, FileMedia>| {
                let files = reply.files.iter().take(MAX_MEDIA_PATHS);
                files.filter_map(|path| media.get(path).cloned()).collect()
            };
            ReadReply {
                turn_files: turn_files.remove(&index),
                missing: reply
                    .files
                    .iter()
                    .filter(|path| missing.contains(*path))
                    .cloned()
                    .collect(),
                media: media.as_ref().map(of_reply),
                id: reply.id,
            }
        })
        .collect()
}

impl Workspace {
    /// Loads the files of every reply in the open chat whose state is missing or out of date.
    pub(crate) fn load_reply_files(&mut self, cx: &mut Context<Self>) {
        self.watch_outside(cx);
        let folder = self.chat_folder();
        self.load_reply_files_in(folder, cx);
    }

    /// Loads the reply files as [`Self::load_reply_files`] does, read in `folder`, the open
    /// chat's worktree, or in its project's folder when it has none.
    pub(crate) fn load_reply_files_in(&mut self, folder: Option<String>, cx: &mut Context<Self>) {
        let (Some(chat), Some(project)) = (&self.chat, self.project(cx)) else {
            return;
        };
        let root = folder.unwrap_or_else(|| project.path.clone());
        if GitModel::read(cx).reply_files.len() > KEPT_REPLY_FILES {
            // Every pane's, so panes drawn in turn don't let go of each other's and read them
            // again on every frame.
            let shown = self.shown_message_ids();
            // Read while the window draws, so its observers aren't told: nothing drawn changes.
            GitModel::entity(cx).update(cx, |git, _| {
                git.reply_files
                    .retain(|id, files| files.loading || shown.contains(id.as_str()));
            });
        }
        let git = GitModel::read(cx);
        let generation = git.changes_generation;
        let chat_id = chat.id.clone();
        let focus_message = git
            .change_focus
            .as_ref()
            .filter(|(c, _)| c == &chat.id)
            .map(|(_, m)| m.as_str());
        let mut visible_ids: HashSet<&str> = HashSet::new();
        if self.transcript.rows.0.as_deref() == Some(chat.id.as_str()) {
            let rows = &self.transcript.rows.1;
            if !rows.is_empty() {
                let top = self
                    .transcript
                    .list
                    .logical_scroll_top()
                    .item_ix
                    .min(rows.len().saturating_sub(1));
                let start = top.saturating_sub(VIEWPORT_BEFORE);
                let end = (top + VIEWPORT_AFTER).min(rows.len());
                for row in &rows[start..end] {
                    visible_ids.insert(row.id.as_str());
                }
            }
        }
        let recent_start = chat.messages.len().saturating_sub(RECENT_REPLIES);
        let burst_remaining = git
            .last_burst_at
            .and_then(|at| REPLY_FILES_DEBOUNCE.checked_sub(at.elapsed()));
        let mut deferred_for_burst = false;
        let stale: Vec<_> = chat
            .messages
            .iter()
            .enumerate()
            .filter(|(at, m)| {
                !m.files.is_empty()
                    && (m.is_streaming()
                        || *at >= recent_start
                        || focus_message == Some(m.id.as_str())
                        || visible_ids.contains(m.id.as_str()))
            })
            .filter(|(_, m)| match git.reply_files.get(&m.id) {
                None => true,
                Some(loaded) => {
                    if !git.reply_is_stale(&m.files, loaded) {
                        return false;
                    }
                    // First loads and newly added files run immediately; only watcher-triggered
                    // refreshes of already-loaded replies wait for rapid saves to settle.
                    if loaded.loaded_for.0 == m.files && burst_remaining.is_some() {
                        deferred_for_burst = true;
                        return false;
                    }
                    true
                }
            })
            .map(|(at, m)| {
                // A reply still running has no end snapshot yet: it is compared with the files
                // now, from the snapshot before its turn, kept under the message that asked.
                let asked = (m.turn.is_none() && m.is_streaming())
                    .then(|| {
                        chat.messages[..at]
                            .iter()
                            .rev()
                            // A steer carries the turn on, so its snapshot is the one before
                            // the message it steered.
                            .find(|u| u.role == MessageRole::User && !u.queued && !u.steer)
                            .map(|u| u.id.clone())
                    })
                    .flatten();
                StaleReply {
                    id: m.id.clone(),
                    files: m.files.clone(),
                    turn: m.turn.clone(),
                    asked,
                }
            })
            .collect();
        if deferred_for_burst
            && let Some(wait) = burst_remaining
            && git.reply_files_debounce_gen != Some(generation)
        {
            GitModel::entity(cx).update(cx, |git, _| {
                git.reply_files_debounce_gen = Some(generation);
            });
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(wait).await;
                cx.update(|cx| {
                    GitModel::update(cx, |git, _| {
                        if git.reply_files_debounce_gen == Some(generation) {
                            git.reply_files_debounce_gen = None;
                        }
                    });
                });
            })
            .detach();
        }
        if stale.is_empty() {
            return;
        }
        // Read while the window draws, so its observers aren't told: the files' own load tells
        // them when it ends.
        GitModel::entity(cx).update(cx, |git, _| {
            for reply in &stale {
                let entry = git.reply_files.entry(reply.id.clone()).or_default();
                entry.loaded_for = (reply.files.clone(), generation);
                entry.loading = true;
            }
        });
        let load = cx.background_spawn(async move { read_reply_files(&root, &chat_id, stale) });
        cx.spawn(async move |this, cx| {
            let read = load.await;
            let _ = this.update(cx, |_, cx| {
                GitModel::entity(cx).update(cx, |git, cx| {
                    for reply in read {
                        if let Some(files) = git.reply_files.get_mut(&reply.id) {
                            files.turn_files = reply.turn_files;
                            files.missing = reply.missing;
                            files.media = reply.media;
                            files.loading = false;
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// Opens a file of the reply `message_id` names: a reply with snapshots keeps its turn's diff,
    /// even once committed, and a file with nothing left to diff opens on its contents.
    ///
    /// The reply is found as it is clicked, so its buttons don't each hold a copy of it on every
    /// frame.
    pub(crate) fn open_reply_file(
        &mut self,
        path: &str,
        message_id: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let message = self
            .chat
            .as_ref()
            .and_then(|c| c.messages.iter().find(|m| m.id == message_id))
            .map(|m| Message::clone(m));
        let diff = message.as_ref().is_some_and(|m| m.turn.is_some())
            || GitModel::read(cx).changes.iter().any(|c| c.path == path);
        self.open_canvas(
            path,
            message,
            if diff {
                crate::canvas::CanvasTab::Diff
            } else {
                crate::canvas::CanvasTab::Code
            },
            window,
            cx,
        );
    }

    /// "Show changes": the reply's files lead the Changes view.
    pub(crate) fn show_changes(&mut self, message_id: &str, cx: &mut Context<Self>) {
        if let Some(chat) = &self.chat {
            let focus = Some((chat.id.clone(), message_id.to_string()));
            GitModel::update(cx, |git, _| git.change_focus = focus);
        }
        self.view = Some(View::Changes);
        cx.notify();
    }
}

/// The produced files and the changed files under a reply, or nothing for a reply without files.
pub fn reply_files(w: &Workspace, m: &Message, t: &Theme, cx: &Context<Workspace>) -> Option<Div> {
    if m.files.is_empty() || w.project(cx).is_none() {
        return None;
    }
    let empty = ReplyFiles::default();
    let files = GitModel::read(cx).reply_files.get(&m.id).unwrap_or(&empty);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .children(file_cards(w, m, files, t, cx))
            .child(change_summary(m, files, t, cx)),
    )
}

/// The reply's produced files, one row each with its type and size, and a small thumbnail for an
/// image. Text files get no row; the summary below still lists every file.
fn file_cards(
    w: &Workspace,
    m: &Message,
    files: &ReplyFiles,
    t: &Theme,
    cx: &Context<Workspace>,
) -> Option<gpui::Stateful<Div>> {
    let cards: Vec<&FileMedia> = files
        .media
        .iter()
        .flatten()
        .filter(|f| !matches!(f.kind, PreviewKind::Text))
        .collect();
    if cards.is_empty() {
        return None;
    }
    // One file over the limit is shown rather than hidden behind "1 more".
    let shown = if cards.len() > SHOWN_CARDS + 1 {
        SHOWN_CARDS
    } else {
        cards.len()
    };
    let more = cards.len() - shown;
    let rows = cards
        .into_iter()
        .take(shown)
        .map(|file| {
            let deleted = files
                .turn_files
                .iter()
                .flatten()
                .any(|f| f.path == file.path && matches!(f.state, TurnFileState::Deleted))
                || GitModel::read(cx)
                    .changes
                    .iter()
                    .any(|c| c.path == file.path && c.status == "deleted")
                || files.missing.contains(&file.path);
            produced_file(w, m, file, deleted, t, cx)
        })
        .collect::<Vec<_>>();
    Some(
        div()
            .id(SharedString::from(format!("cards-{}", m.id)))
            .role(gpui::Role::List)
            .aria_label("Files from this reply")
            .flex()
            .flex_col()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .px_3()
            .py_2()
            .text_size(px(fs_sm()))
            .children(rows)
            .when(more > 0, |d| {
                d.child(more_button(format!("cards-more-{}", m.id), more, m, t, cx))
            }),
    )
}

/// One produced file, opened in the canvas on click. An image shows a small thumbnail; a file the
/// turn deleted, or that is gone, shows `Deleted` and never a broken image.
fn produced_file(
    w: &Workspace,
    m: &Message,
    file: &FileMedia,
    deleted: bool,
    t: &Theme,
    cx: &Context<Workspace>,
) -> impl IntoElement {
    let name = base_name(&file.path).to_string();
    let kind = name
        .rfind('.')
        .map(|dot| name[dot + 1..].to_lowercase())
        .unwrap_or_default();
    let thumb = if matches!(file.kind, PreviewKind::Image) && !deleted {
        // A neutral backing keeps a transparent image visible on both themes.
        img(patchwork_ui::thumbnails::thumbnail(
            &file.absolute,
            patchwork_ui::thumbnails::Fit::Box {
                width: 24.,
                height: 24.,
            },
        ))
        .size_6()
        .aspect_square()
        .rounded(px(radius_sm()))
        .bg(t.bg_hover)
        .object_fit(ObjectFit::Cover)
        .into_any_element()
    } else {
        div()
            .size_6()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(IconName::File, 15.).text_color(t.text_muted))
            .into_any_element()
    };
    let hover = t.bg_hover;
    let path = file.path.clone();
    let message = m.id.clone();
    // A deleted file can't open, so it has no hover fill.
    let look = ButtonCustomVariant::new(cx).foreground(t.text);
    let look = if deleted {
        look
    } else {
        look.hover(hover).active(hover)
    };
    let mut open = patchwork_ui::button(SharedString::from(format!("card-{}-{}", m.id, file.path)))
        .custom(look)
        .accessibility_label(name.clone())
        .flex_1()
        .min_w_0()
        .min_h_8()
        .h_auto()
        .px_2()
        .rounded(px(radius_sm()))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .child(thumb)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(if deleted { t.text_muted } else { t.text })
                        .when(deleted, gpui::Styled::line_through)
                        .child(name.clone()),
                )
                .when(!kind.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .max_w_20()
                            .truncate()
                            .rounded(px(radius_sm()))
                            .bg(t.bg_hover)
                            .px_1()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .child(kind),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .min_w(px(52.))
                        .flex()
                        .justify_end()
                        .whitespace_nowrap()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(if deleted {
                            "Deleted".to_string()
                        } else {
                            format_bytes(file.size)
                        }),
                ),
        );
    if !deleted {
        open = open.on_click(
            cx.listener(move |w, _, window, cx| w.open_reply_file(&path, &message, window, cx)),
        );
    }
    let (root, rel) = (w.project(cx).map(|p| p.path.clone()), file.path.clone());
    div()
        .id(SharedString::from(format!(
            "card-row-{}-{}",
            m.id, file.path
        )))
        .role(Role::ListItem)
        .flex()
        .items_center()
        .gap_2()
        .child(open)
        // The last column keeps its width on a deleted file, which has no button.
        .child(
            div()
                .flex_none()
                .size_6()
                // A file of a project on an SSH host has no copy here for an app to open.
                .children(
                    root.filter(|r| !deleted && !patchwork_services::platform::ssh::is_remote(r))
                        .map(|root| {
                            patchwork_ui::button(SharedString::from(format!(
                                "card-app-{}-{}",
                                m.id, file.path
                            )))
                    .ghost()
                    .small()
                    .icon(IconName::ArrowSquareOut)
                    .accessibility_label(format!("Open {name} in its app"))
                    .rounded(px(radius_sm()))
                    .text_color(t.text_muted)
                    .on_click(move |_, _, cx| {
                        match patchwork_client::local::core::projects::resolve_inside(&root, &rel) {
                            Ok(file) => patchwork_ui::open_with_system(&file, cx),
                            Err(e) => {
                                log::warn!(rel:%, error:% = e; "could not open {{rel}}: {{error}}");
                            }
                        }
                    })
                        }),
                ),
        )
}

/// The files a reply touched, each opening its diff. A reply with snapshots of its turn keeps what
/// the turn did, line counts included, once its changes are committed or edited again, and notes
/// where each file stands now; a reply still running shows what its turn has done so far. Older
/// replies show the files' uncommitted changes.
fn change_summary(m: &Message, files: &ReplyFiles, t: &Theme, cx: &Context<Workspace>) -> Div {
    let paths = &m.files;
    let running = m.is_streaming();
    let (additions, deletions) = match &files.turn_files {
        Some(found) => found
            .iter()
            .fold((0, 0), |(a, d), f| (a + f.additions, d + f.deletions)),
        None => GitModel::read(cx)
            .changes
            .iter()
            .filter(|c| paths.contains(&c.path))
            .fold((0, 0), |(a, d), c| (a + c.additions, d + c.deletions)),
    };
    let listed = if paths.len() > SUMMARY_FILES + 1 {
        SUMMARY_FILES
    } else {
        paths.len()
    };
    let rows = paths
        .iter()
        .take(listed)
        .map(|path| {
            if m.turn.is_some() || files.turn_files.is_some() {
                let file = files.turn_files.iter().flatten().find(|f| &f.path == path);
                // A running turn names a file as it starts writing it, before the write lands.
                let note = file
                    .filter(|f| !(running && f.state == TurnFileState::Unchanged))
                    .and_then(|f| turn_note(f.state));
                let lines = file.map(|f| (f.additions, f.deletions));
                let deleted = file.is_some_and(|f| matches!(f.state, TurnFileState::Deleted));
                changed_file(m, path, note, lines, deleted, t, cx)
            } else {
                let change: Option<&FileChange> =
                    GitModel::read(cx).changes.iter().find(|c| &c.path == path);
                let deleted =
                    files.missing.contains(path) || change.is_some_and(|c| c.status == "deleted");
                let note = if deleted {
                    Some("Deleted")
                } else if change.is_some() || running {
                    None
                } else {
                    Some("No changes")
                };
                changed_file(m, path, note, None, deleted, t, cx)
            }
        })
        .collect::<Vec<_>>();
    let id = m.id.clone();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .px_3()
        .py_2()
        .text_size(px(fs_sm()))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .pl_2()
                .child(
                    icon(IconName::GitDiff, 14.)
                        .flex_none()
                        .text_color(t.text_muted),
                )
                .child(div().whitespace_nowrap().child(format!(
                    "{} {} changed",
                    paths.len(),
                    if paths.len() == 1 { "file" } else { "files" }
                )))
                .when(additions + deletions > 0, |d| {
                    d.child(div().text_color(t.success).child(format!("+{additions}")))
                        .child(div().text_color(t.danger).child(format!("−{deletions}")))
                })
                .child(div().flex_1())
                .child(
                    patchwork_ui::button(SharedString::from(format!("show-changes-{}", m.id)))
                        .text()
                        .small()
                        .text_color(t.text_muted)
                        .label("Show changes")
                        .on_click(cx.listener(move |w, _, _, cx| w.show_changes(&id, cx))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .children(rows)
                .when(listed < paths.len(), |d| {
                    d.child(more_button(
                        format!("summary-more-{}", m.id),
                        paths.len() - listed,
                        m,
                        t,
                        cx,
                    ))
                }),
        )
}

/// How a file the turn changed stands now, when that is worth a note.
fn turn_note(state: TurnFileState) -> Option<&'static str> {
    match state {
        TurnFileState::Uncommitted => None,
        TurnFileState::Committed => Some("Committed"),
        TurnFileState::Reverted => Some("Reverted"),
        TurnFileState::Deleted => Some("Deleted"),
        TurnFileState::Unchanged => Some("No changes"),
    }
}

/// One touched file: its name, struck through once deleted, then its folder, and a note on where
/// it stands, such as "Committed".
fn changed_file(
    m: &Message,
    path: &str,
    note: Option<&'static str>,
    lines: Option<(u32, u32)>,
    deleted: bool,
    t: &Theme,
    cx: &Context<Workspace>,
) -> impl IntoElement {
    let counted = lines.filter(|(a, d)| a + d > 0);
    let hover = t.bg_hover;
    let (rel, message) = (path.to_string(), m.id.clone());
    patchwork_ui::button(SharedString::from(format!("changed-{}-{path}", m.id)))
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(t.text)
                .hover(hover)
                .active(hover),
        )
        .accessibility_label(path.to_string())
        .min_h_7()
        .min_w_0()
        .h_auto()
        .px_2()
        .rounded(px(radius_sm()))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .child(
                    div()
                        .flex_none()
                        .max_w(gpui::relative(0.6))
                        .truncate()
                        .text_color(if deleted { t.text_muted } else { t.text })
                        .when(deleted, gpui::Styled::line_through)
                        .child(base_name(path).to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_subtle)
                        .child(dir_name(path).to_string()),
                )
                .children(note.map(|note| {
                    div()
                        .flex_none()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(note)
                }))
                .children(counted.map(|(a, d)| {
                    div()
                        .flex_none()
                        .flex()
                        .gap_2()
                        .text_size(px(fs_xs()))
                        .child(
                            div()
                                .min_w_7()
                                .flex()
                                .justify_end()
                                .text_color(t.success)
                                .child(format!("+{a}")),
                        )
                        .child(
                            div()
                                .min_w_7()
                                .flex()
                                .justify_end()
                                .text_color(t.danger)
                                .child(format!("−{d}")),
                        )
                })),
        )
        .on_click(
            cx.listener(move |w, _, window, cx| w.open_reply_file(&rel, &message, window, cx)),
        )
}

/// "N more", which opens the Changes view, where the rest are.
fn more_button(
    id: String,
    more: usize,
    m: &Message,
    t: &Theme,
    cx: &Context<Workspace>,
) -> impl IntoElement {
    let label = format!("{more} more");
    let message_id = m.id.clone();
    patchwork_ui::button(SharedString::from(id))
        .ghost()
        .small()
        .accessibility_label(label.clone())
        .w_full()
        .h_auto()
        .min_h_7()
        .px_2()
        .rounded(px(radius_sm()))
        .text_color(t.text_muted)
        .child(div().flex_1().text_size(px(fs_sm())).child(label))
        .on_click(cx.listener(move |w, _, _, cx| w.show_changes(&message_id, cx)))
}

/// `formatBytes`: a size in decimal units, one decimal under 100.
fn format_bytes(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000. && unit < BYTE_UNITS.len() - 1 {
        value /= 1000.;
        unit += 1;
    }
    if unit == 0 {
        return format!("{bytes} B");
    }
    if value < 100. {
        format!("{value:.1} {}", BYTE_UNITS[unit])
    } else {
        format!("{} {}", value.round(), BYTE_UNITS[unit])
    }
}
