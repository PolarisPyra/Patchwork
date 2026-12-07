use patchwork_client::{Features, Session};
use crate::shared::{Haptic, haptic};
use crate::screens::chat::{Picked, gate, mention, models, running};
use crate::shell::{Shell};
use crate::ui::Cx;

/// Sends the draft and the files that can be sent, queued when a turn runs, and shows the
/// newest message. Files that can't be sent stay behind, so their rows say why.
pub(super) fn send(shell: &mut Shell, cx: &mut Cx<'_>) {
    let state = &shell.screens.chat;
    let text = state.draft.trim().to_string();
    let context = mention::chat_context(&state.draft, &state.picked_chats, cx);
    let ready = state.files.iter().any(|file| file.data.is_ok()) || !context.is_empty();
    if text.is_empty() && !ready {
        return;
    }
    if !ready {
        match text.to_ascii_lowercase().as_str() {
            "/new" | "/clear" => {
                haptic(Haptic::VirtualKey, cx);
                let session = Session::get(cx);
                let (project, folder) = if let Some(chat) = session.chats.open_chat() {
                    (chat.project_id.clone(), chat.folder_id.clone())
                } else if let Some(draft) = session.chats.draft.as_ref() {
                    (draft.project_id.clone(), draft.folder_id.clone())
                } else {
                    (None, None)
                };
                let state = &mut shell.screens.chat;
                state.draft.clear();
                state.seq += 1;
                shell.new_chat(project, folder, false, cx);
                return;
            }
            "/model" => {
                haptic(Haptic::VirtualKey, cx);
                let state = &mut shell.screens.chat;
                state.draft.clear();
                state.seq += 1;
                models::open(shell, cx);
                return;
            }
            _ => {}
        }
    }
    let queuing = running(cx);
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
        shell.toast("Not connected to Patchwork", None, cx);
        return;
    }
    if !gate(shell, action, required, cx) {
        return;
    }
    haptic(Haptic::VirtualKey, cx);
    let state = &mut shell.screens.chat;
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
    let weak = cx.entity().downgrade();
    let sent = Session::send_checked(text, files, queuing, cx, move |err, cx| {
        let _ = weak.update(cx, |shell, cx| {
            let state = &mut shell.screens.chat;
            if state.draft.trim().is_empty() && !raw_draft.trim().is_empty() {
                state.draft = raw_draft;
                state.seq += 1;
            }
            if state.picked_chats.is_empty() {
                state.picked_chats = restore_chats;
            }
            if !restore_picked.is_empty() {
                let mut merged = restore_picked;
                merged.append(&mut state.files);
                state.files = merged;
            }
            shell.toast(format!("Couldn't send: {err}"), None, cx);
            shell.refresh();
        });
    });
    if !sent {
        return;
    }
    let state = &mut shell.screens.chat;
    state.draft.clear();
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
        state.draft = if state.draft.trim().is_empty() {
            text.to_string()
        } else {
            format!("{}\n\n{text}", state.draft.trim_end())
        };
        state.seq += 1;
    }
    shell.refresh();
}
