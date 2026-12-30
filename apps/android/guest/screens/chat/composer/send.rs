use std::cell::{Cell, RefCell};
use std::rc::Rc;

use patchwork_client::{Features, SendIntent, Session};
use crate::shared::{Haptic, haptic};
use crate::screens::chat::{Picked, commands, gate, mention, running, talk};
use crate::shell::{Shell};
use crate::ui::Cx;

struct FailedSend {
    target_chat: Option<String>,
    draft: String,
    files: Vec<Picked>,
    picked_chats: Vec<(String, String)>,
}

fn restore_failed(shell: &mut Shell, failed: FailedSend) {
    let state = &mut shell.screens.chat;
    if state.chat == failed.target_chat {
        if state.draft.trim().is_empty() && !failed.draft.trim().is_empty() {
            state.draft = failed.draft;
            state.synced.clear();
            state.seq += 1;
        }
        if state.picked_chats.is_empty() {
            state.picked_chats = failed.picked_chats;
        }
        if !failed.files.is_empty() {
            let mut merged = failed.files;
            merged.append(&mut state.files);
            state.files = merged;
        }
    } else {
        let saved = state.drafts.entry(failed.target_chat).or_default();
        if saved.draft.trim().is_empty() && !failed.draft.trim().is_empty() {
            saved.draft = failed.draft;
        }
        if saved.picked_chats.is_empty() {
            saved.picked_chats = failed.picked_chats;
        }
        if !failed.files.is_empty() {
            let mut merged = failed.files;
            merged.append(&mut saved.files);
            saved.files = merged;
        }
    }
}

/// Sends the draft and the files that can be sent, queued when a turn runs, and shows the
/// newest message. Files that can't be sent stay behind, so their rows say why.
pub(in crate::screens::chat) fn send(shell: &mut Shell, cx: &mut Cx<'_>) {
    // A chat brought in goes as its brief, so the message waits until each is written.
    if mention::hold(shell, cx) {
        return;
    }
    let state = &shell.screens.chat;
    let text = state.draft.trim().to_string();
    let context = mention::chat_context(&state.draft, &state.picked_chats, cx);
    let ready = state.files.iter().any(|file| file.data.is_ok()) || !context.is_empty();
    let Some(intent) = SendIntent::for_draft(&text, ready, running(cx), true) else {
        return;
    };
    if !ready && commands::run_command(shell, &text.to_ascii_lowercase(), cx) {
        return;
    }
    let queuing = intent == SendIntent::Queue;
    let mut required = Features::CHATS | Features::STREAMING;
    if ready {
        required |= Features::ATTACHMENTS;
    }
    if queuing {
        required |= Features::TURN_QUEUE;
    }
    let action = if ready {
        "send attachments"
    } else if queuing {
        "queue messages"
    } else {
        "send messages"
    };
    if !Session::get(cx).connection.is_online() {
        shell.toast(
            "Not connected to Patchwork. Your message is kept; send it once you reconnect",
            None,
            cx,
        );
        return;
    }
    if !gate(shell, action, required, cx) {
        return;
    }
    haptic(Haptic::VirtualKey, cx);
    let state = &mut shell.screens.chat;
    let target_chat = state.chat.clone();
    let raw_draft = state.draft.clone();
    let (ready, kept): (Vec<Picked>, Vec<Picked>) = std::mem::take(&mut state.files)
        .into_iter()
        .partition(|file| file.data.is_ok());
    state.files = kept;
    let restore_picked = ready;
    let mut files: Vec<(String, Vec<u8>)> = restore_picked
        .iter()
        .filter_map(|file| {
            file.data
                .as_ref()
                .ok()
                .map(|data| (file.name.clone(), data.clone()))
        })
        .collect();
    files.extend(context);
    let restore_chats = std::mem::take(&mut state.picked_chats);
    let failed = Rc::new(RefCell::new(Some(FailedSend {
        target_chat,
        draft: raw_draft,
        files: restore_picked,
        picked_chats: restore_chats,
    })));
    let handled = Rc::new(Cell::new(false));
    let sync_error = Rc::new(RefCell::new(None));
    let weak = cx.entity().downgrade();
    // Typed during a call: the agent takes the turn, and the call goes on.
    let in_call = (shell.screens.chat.talk.is_some() && !queuing).then(|| talk::last_reply_id(cx));
    let failed_on_fail = Rc::clone(&failed);
    let handled_on_fail = Rc::clone(&handled);
    let error_on_fail = Rc::clone(&sync_error);
    let sent = Session::send_checked(text, files, queuing, cx, move |err, cx| {
        *error_on_fail.borrow_mut() = Some(err.clone());
        let _ = weak.update(cx, |shell, cx| {
            if let Some(failed) = failed_on_fail.borrow_mut().take() {
                restore_failed(shell, failed);
                handled_on_fail.set(true);
            }
            shell.toast(format!("Couldn't send: {err}"), None, cx);
            shell.refresh();
        });
    });
    if !sent {
        if !handled.get()
            && let Some(failed) = failed.borrow_mut().take()
        {
            restore_failed(shell, failed);
            let err = sync_error
                .borrow()
                .clone()
                .unwrap_or_else(|| "Could not send".to_string());
            shell.toast(format!("Couldn't send: {err}"), None, cx);
            shell.refresh();
        }
        return;
    }
    let state = &mut shell.screens.chat;
    talk::stop_dictation(state, cx);
    state
        .pending_dictations
        .retain(|_, pending| pending.origin_chat != state.chat);
    if let Some(after) = in_call {
        talk::typed(state, after, cx);
    }
    state.draft.clear();
    state.synced.clear();
    state.seq += 1;
    state.show_newest();
    shell.refresh();
}

/// Takes queued message `id` back out of the queue, its text onto the end of the draft.
pub(super) fn pull_queued_to_draft(shell: &mut Shell, id: String, text: &str, cx: &mut Cx<'_>) {
    if !gate(shell, "unqueue messages", Features::TURN_QUEUE, cx) {
        return;
    }
    haptic(Haptic::VirtualKey, cx);
    Session::unqueue(id, cx);
    let text = text.trim();
    if !text.is_empty() {
        let state = &mut shell.screens.chat;
        state.draft = patchwork_domain::composer::join_draft_paragraphs(&state.draft, text);
        state.seq += 1;
    }
    shell.refresh();
}
