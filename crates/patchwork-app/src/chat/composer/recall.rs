//! Bringing back what was sent: Up on the first line shows this chat's earlier messages, newest
//! first, and Down on the last line steps back toward the draft that was being written.

use gpui::{Window, prelude::*};
use patchwork_domain::chats::{Attachment, Role};

use super::draft::Composer;

/// Where Up has stepped to among the sent messages.
pub(super) struct Recall {
    /// How far back, from 0 for the newest.
    index: usize,
    /// What was written and attached before the first Up, which Down past the newest brings back.
    draft: (String, Vec<Attachment>),
    /// The message shown, so an edit to it ends the stepping.
    shown: (String, Vec<Attachment>),
}

impl Composer {
    fn sent(&self, index: usize, cx: &Context<Self>) -> Option<(String, Vec<Attachment>)> {
        let mut previous = None;
        self.host
            .chat(cx)?
            .messages
            .iter()
            .rev()
            .filter(|message| {
                message.role == Role::User
                    && !patchwork_ui::chat::turns::is_goal_upkeep(&message.text)
                    && patchwork_client::local::core::orchestration::upkeep(&message.text)
                        != Some(patchwork_client::local::core::orchestration::Upkeep::Compact)
            })
            .filter_map(|message| {
                // What the app added to the text for the agent stays out, and the files it names
                // come back as attachments, as they went with the message.
                let (said, named) =
                    crate::chat::transcript::user_message::attached_for_agent(message);
                let text = patchwork_ui::chat::image_markdown::without_image_markdown(&said);
                let files: Vec<Attachment> =
                    message.attachments.iter().cloned().chain(named).collect();
                let entry = (text.trim().to_owned(), files);
                if (entry.0.is_empty() && entry.1.is_empty()) || previous.as_ref() == Some(&entry) {
                    return None;
                }
                previous = Some(entry);
                Some(())
            })
            .nth(index)?;
        previous
    }

    /// Up on the first line (`step` -1) or Down on the last (1).
    pub(super) fn recall(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.editor.read(cx).content.clone();
        let stepping = self
            .recalled
            .as_ref()
            .filter(|r| r.shown.0 == content && r.shown.1 == self.attachments);
        let (index, draft) = match (stepping, step < 0) {
            (Some(r), true) => (Some(r.index + 1), r.draft.clone()),
            (Some(r), false) => (r.index.checked_sub(1), r.draft.clone()),
            // Down with nothing brought back stays where it is.
            (None, false) => return,
            (None, true) => (Some(0), (content.clone(), self.attachments.clone())),
        };
        let (text, attachments) = match index {
            Some(i) => match self.sent(i, cx) {
                Some(message) => message,
                // Past the oldest, the oldest stays.
                None => return,
            },
            None => draft.clone(),
        };
        // Pictures and files come back with the message, as they went with it.
        self.attachments = attachments;
        let len = content.len();
        self.editor.update(cx, |e, cx| {
            e.replace(0..len, &text, window, cx);
            // Up again goes on back without walking through the message's lines first.
            if step < 0 {
                e.move_to(0, window, cx);
            }
        });
        self.inline.clear();
        self.adopt_inline(cx);
        self.recalled = index.map(|index| Recall {
            index,
            draft,
            shown: (text, self.attachments.clone()),
        });
        cx.notify();
    }
}
