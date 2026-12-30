//! Listing, opening and changing chats.

use std::sync::Arc;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::NoParams;
use patchwork_protocol::chats::{ArchiveParams, ChatParams, NewChatParams, UpdateChatParams};
use patchwork_protocol::methods::{ArchiveChat, CreateChat, DeleteChat, ListChats, UpdateChat};

use crate::session::{Loaded, Session, now_ms};

impl Session {
    /// Loads the chat list anew.
    pub fn reload_chats(cx: &mut App) {
        let target = Self::get(cx)
            .sync_target
            .as_ref()
            .map(|(generation, versions)| (generation.clone(), versions.chats));
        Self::load::<ListChats>(
            NoParams {},
            Loaded::Chats,
            cx,
            move |session, answer| match answer {
                Ok((mut chats, at)) => {
                    if at >= session.order.chats_at {
                        session.order.chats_at = at;
                        for chat in &mut chats {
                            session.drafts.keep_typed(chat);
                        }
                        session.chats.replace(chats);
                        session.prune_archived_approvals();
                    }
                    if let Some((generation, version)) = target {
                        session.commit_sync(&generation, |cp| cp.chats = Some(version));
                    }
                }
                Err(e) => session.connection.error = Some(e.short()),
            },
        );
    }

    /// Opens chat `chat_id` and loads its messages. Messages kept from an earlier visit, or
    /// fetched ahead, show at once while the Patchwork's answer brings them up to date.
    pub fn open(chat_id: String, cx: &mut App) {
        let (needs_load, was_unread) = cx.update_global::<Self, _>(|session, _| {
            session.chats.draft = None;
            let was = session.chats.open.replace(chat_id.clone());
            let already_open = was.as_deref() == Some(chat_id.as_str());
            let had_kept = already_open || session.messages.has_kept(&chat_id);
            if !already_open {
                session.messages.switch(was.as_deref(), Some(&chat_id));
            }
            session.messages.loading_older = session.order.older_loading.contains(&chat_id);
            let was_unread = session
                .chats
                .list
                .iter()
                .any(|c| c.id == chat_id && c.unread);
            if was_unread {
                session.chats.update(&chat_id, |c| c.unread = false);
            }
            (
                !(had_kept && session.order.messages_at.contains_key(&chat_id)),
                was_unread,
            )
        });
        Self::sync_chat_subscription(cx);
        if was_unread {
            Self::mark_read(chat_id.clone(), cx);
        }
        if needs_load {
            Self::load_messages(chat_id, cx);
        }
    }

    pub(crate) fn mark_read(chat_id: String, cx: &mut App) {
        let params = UpdateChatParams {
            chat_id,
            unread: Some(false),
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Fetches chat `chat_id`'s messages ahead of its opening, unless they are kept already, so
    /// it opens at once.
    pub fn prefetch(chat_id: String, cx: &mut App) {
        let session = Self::get(cx);
        if session.chats.is_open(&chat_id)
            || (session.messages.has_kept(&chat_id)
                && session.order.messages_at.contains_key(&chat_id))
        {
            return;
        }
        Self::load_messages(chat_id, cx);
    }

    pub fn prefetch_recent(cx: &mut App, count: usize) {
        let ids: Vec<String> = {
            let session = Self::get(cx);
            let mut active: Vec<_> = session
                .chats
                .list
                .iter()
                .filter(|c| c.archived_at.is_none())
                .collect();
            active.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
            active
                .into_iter()
                .filter(|c| {
                    let fresh = session.messages.has_kept(&c.id)
                        && session.order.messages_at.contains_key(&c.id);
                    !session.chats.is_open(&c.id) && !fresh
                })
                .take(count)
                .map(|c| c.id.clone())
                .collect()
        };
        for id in ids {
            Self::load_messages(id, cx);
        }
    }

    /// Makes a chat in project `project_id`, or in none, on the Patchwork's defaults, and opens
    /// it once made.
    pub fn create_chat(project_id: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.draft = None;
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
        });
        Self::sync_chat_subscription(cx);
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        let source = Arc::downgrade(&transport);
        let params = NewChatParams {
            project_id,
            ..NewChatParams::default()
        };
        let task = cx.background_spawn(async move { transport.call::<CreateChat>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                match answer {
                    Ok(chat) => {
                        cx.update_global::<Self, _>(|session, _| {
                            session.chats.open = Some(chat.id.clone());
                            session.chats.upsert(chat);
                        });
                        Self::sync_chat_subscription(cx);
                    }
                    Err(e) => cx.update_global::<Self, _>(|session, _| {
                        session.connection.error = Some(e.short());
                    }),
                }
            });
        })
        .detach();
    }

    /// Moves chat `chat_id` to the archive on the Patchwork, closing it when it is open. The list
    /// marks it archived at once; a failure loads the chats again, which brings it back.
    pub fn archive_chat(chat_id: String, cx: &mut App) {
        let closed_open = cx.update_global::<Self, _>(|session, _| {
            session.approvals.forget_chat(&chat_id);
            session.messages.forget(&chat_id);
            let closed = session.chats.close(&chat_id);
            if closed {
                session.messages.clear();
            }
            session
                .chats
                .update(&chat_id, |c| c.archived_at = Some(now_ms()));
            closed
        });
        if closed_open {
            Self::sync_chat_subscription(cx);
        }
        let params = ArchiveParams {
            chat_id,
            archived: true,
        };
        Self::change::<ArchiveChat>(params, cx);
    }

    /// Brings chat `chat_id` back from the archive, as an undo of [`Self::archive_chat`] does.
    pub fn unarchive_chat(chat_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.update(&chat_id, |c| c.archived_at = None);
        });
        let params = ArchiveParams {
            chat_id,
            archived: false,
        };
        Self::change::<ArchiveChat>(params, cx);
    }

    /// Renames chat `chat_id` to `title`, trimmed. An empty title changes nothing.
    pub fn rename_chat(chat_id: String, title: &str, cx: &mut App) {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        cx.update_global::<Self, _>(|session, _| {
            session
                .chats
                .update(&chat_id, |c| c.title.clone_from(&title));
        });
        let params = UpdateChatParams {
            chat_id,
            title: Some(title),
            pinned: None,
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Pins chat `chat_id` to the top of the lists, or unpins it. Only a chat in a project can
    /// be pinned; the Patchwork refuses the rest, and the list then shows it unpinned again.
    pub fn pin_chat(chat_id: String, pinned: bool, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.update(&chat_id, |c| c.pinned = pinned);
        });
        let params = UpdateChatParams {
            chat_id,
            title: None,
            pinned: Some(pinned),
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Deletes chat `chat_id` for good on the Patchwork. The list drops it at once; a failure
    /// loads the chats again, which brings it back.
    pub fn delete_chat(chat_id: String, cx: &mut App) {
        let closed_open = cx.update_global::<Self, _>(|session, _| {
            session.approvals.forget_chat(&chat_id);
            session.messages.forget(&chat_id);
            let closed = session.chats.remove(&chat_id);
            if closed {
                session.messages.clear();
            }
            closed
        });
        if closed_open {
            Self::sync_chat_subscription(cx);
        }
        Self::change::<DeleteChat>(ChatParams { chat_id }, cx);
    }
}
