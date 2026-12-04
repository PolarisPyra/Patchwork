//! What the server pushes to open sockets when a chat changes.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};

use crate::chats::Chat;
use crate::messages::{Message, Part};

/// One change a client is told about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Push {
    /// `chat.upserted`: a chat was made or changed.
    ChatUpserted(Chat),
    /// `message.upserted`: a message was added or changed.
    MessageUpserted(Message),
    /// `message.appended`: a streaming message's text grew. Sent in place of
    /// `message.upserted` to a client that advertises `Features::DELTAS`.
    MessageAppended(MessageAppended),
    /// `message.deleted`: a message left its chat.
    MessageDeleted(MessageGone),
    /// `chat.deleted`: a chat was deleted.
    ChatDeleted(ChatGone),
}

impl Push {
    /// The push's name, as a frame's `push` field has it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::ChatUpserted(_) => "chat.upserted",
            Self::MessageUpserted(_) => "message.upserted",
            Self::MessageAppended(_) => "message.appended",
            Self::MessageDeleted(_) => "message.deleted",
            Self::ChatDeleted(_) => "chat.deleted",
        }
    }

    /// The push's `data`.
    ///
    /// # Errors
    ///
    /// Returns the serializer's message; these types always serialize.
    pub fn data(&self) -> Result<serde_json::Value, serde_json::Error> {
        match self {
            Self::ChatUpserted(chat) => serde_json::to_value(chat),
            Self::MessageUpserted(message) => serde_json::to_value(message),
            Self::MessageAppended(appended) => serde_json::to_value(appended),
            Self::MessageDeleted(gone) => serde_json::to_value(gone),
            Self::ChatDeleted(gone) => serde_json::to_value(gone),
        }
    }

    /// Reads a push from its name and `data`, as a client gets them in a [`PushFrame`].
    ///
    /// Returns `None` for a push this build does not know, which a client skips.
    ///
    /// # Errors
    ///
    /// Returns the deserializer's message when `data` is not the named push's.
    ///
    /// [`PushFrame`]: crate::frames::PushFrame
    pub fn from_frame(
        name: &str,
        data: serde_json::Value,
    ) -> Result<Option<Self>, serde_json::Error> {
        Ok(Some(match name {
            "chat.upserted" => Self::ChatUpserted(serde_json::from_value(data)?),
            "message.upserted" => Self::MessageUpserted(serde_json::from_value(data)?),
            "message.appended" => Self::MessageAppended(serde_json::from_value(data)?),
            "message.deleted" => Self::MessageDeleted(serde_json::from_value(data)?),
            "chat.deleted" => Self::ChatDeleted(serde_json::from_value(data)?),
            _ => return Ok(None),
        }))
    }

    /// The push's `data` as the JSON text a frame carries.
    ///
    /// # Errors
    ///
    /// Returns the serializer's message; these types always serialize.
    pub fn data_json(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::ChatUpserted(chat) => serde_json::to_string(chat),
            Self::MessageUpserted(message) => serde_json::to_string(message),
            Self::MessageAppended(appended) => serde_json::to_string(appended),
            Self::MessageDeleted(gone) => serde_json::to_string(gone),
            Self::ChatDeleted(gone) => serde_json::to_string(gone),
        }
    }

    /// Reads a push from its name and the JSON text of its `data`, in one pass over the text.
    ///
    /// Returns `None` for a push this build does not know, which a client skips.
    ///
    /// # Errors
    ///
    /// Returns the deserializer's message when `data` is not the named push's.
    pub fn from_json(name: &str, data: &str) -> Result<Option<Self>, serde_json::Error> {
        Ok(Some(match name {
            "chat.upserted" => Self::ChatUpserted(serde_json::from_str(data)?),
            "message.upserted" => Self::MessageUpserted(serde_json::from_str(data)?),
            "message.appended" => Self::MessageAppended(serde_json::from_str(data)?),
            "message.deleted" => Self::MessageDeleted(serde_json::from_str(data)?),
            "chat.deleted" => Self::ChatDeleted(serde_json::from_str(data)?),
            _ => return Ok(None),
        }))
    }
}

/// The data of `message.appended`: the text a streaming message's part gained.
///
/// A client that does not hold the part with exactly `at` bytes of text has missed something,
/// and loads the chat's messages again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageAppended {
    pub chat_id: String,
    pub id: String,
    /// Which of the message's parts grew, counted from zero.
    pub part: usize,
    /// How many bytes of text the part had before.
    pub at: usize,
    /// The text added at its end.
    pub text: String,
}

/// What adding a [`MessageAppended`] to a message did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appended {
    /// The text was added.
    Added,
    /// The message had the text already, as one loaded after the text was sent has.
    Had,
    /// The message is not the one the text was added to: a change in between was missed.
    Missed,
}

impl MessageAppended {
    /// What `new` has over `old`, when all that changed is that its last part, text or
    /// reasoning, gained text at its end.
    #[must_use]
    pub fn between(old: &Message, new: &Message) -> Option<Self> {
        let Message {
            id,
            chat_id,
            role,
            parts,
            status,
            files,
            attachments,
            created_at,
            ended_at,
            usage,
            interrupted,
            background,
        } = old;
        let same = *id == new.id
            && *chat_id == new.chat_id
            && *role == new.role
            && *status == new.status
            && *files == new.files
            && *attachments == new.attachments
            && *created_at == new.created_at
            && *ended_at == new.ended_at
            && *usage == new.usage
            && *interrupted == new.interrupted
            && *background == new.background
            && parts.len() == new.parts.len();
        if !same {
            return None;
        }
        let (last, before) = parts.split_last()?;
        let (new_last, new_before) = new.parts.split_last()?;
        if before != new_before {
            return None;
        }
        let ((Part::Text { text: had }, Part::Text { text: has })
        | (Part::Reasoning { text: had }, Part::Reasoning { text: has })) = (last, new_last)
        else {
            return None;
        };
        let added = has
            .strip_prefix(had.as_str())
            .filter(|added| !added.is_empty())?;
        Some(Self {
            chat_id: new.chat_id.clone(),
            id: new.id.clone(),
            part: before.len(),
            at: had.len(),
            text: added.to_string(),
        })
    }

    /// Adds the text to `message`, which must hold the part with exactly the text it had before.
    pub fn apply(&self, message: &mut Message) -> Appended {
        let (Some(Part::Text { text } | Part::Reasoning { text }), true) =
            (message.parts.get_mut(self.part), message.id == self.id)
        else {
            return Appended::Missed;
        };
        if text.len() == self.at {
            text.push_str(&self.text);
            Appended::Added
        } else if text
            .get(self.at..)
            .is_some_and(|rest| rest.starts_with(self.text.as_str()))
        {
            Appended::Had
        } else {
            Appended::Missed
        }
    }
}

/// The data of `message.deleted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageGone {
    pub chat_id: String,
    pub id: String,
}

/// The data of `chat.deleted`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatGone {
    pub id: String,
}

#[cfg(test)]
mod tests {
    use super::{Appended, MessageAppended, Push};
    use crate::messages::{Message, MessageStatus, Part, Role, ToolStatus};

    fn streaming(parts: Vec<Part>) -> Message {
        Message {
            id: "m".into(),
            chat_id: "c".into(),
            role: Role::Assistant,
            parts,
            status: MessageStatus::Streaming,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 1,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        }
    }

    fn text(text: &str) -> Part {
        Part::Text { text: text.into() }
    }

    #[test]
    fn text_added_to_the_last_part_is_all_that_is_sent() {
        let old = streaming(vec![text("first"), text("Hel")]);
        let new = streaming(vec![text("first"), text("Hello é")]);
        let appended = MessageAppended::between(&old, &new).expect("only text was added");
        assert_eq!((appended.part, appended.at), (1, 3));
        assert_eq!(appended.text, "lo é");
        let mut kept = old;
        assert_eq!(appended.apply(&mut kept), Appended::Added);
        assert_eq!(kept, new);
    }

    #[test]
    fn any_other_change_sends_the_whole_message() {
        let old = streaming(vec![text("Hel")]);
        let mut ended = streaming(vec![text("Hello")]);
        ended.status = MessageStatus::Complete;
        assert_eq!(MessageAppended::between(&old, &ended), None);
        let rewritten = streaming(vec![text("Hey")]);
        assert_eq!(MessageAppended::between(&old, &rewritten), None);
        let another_part = streaming(vec![text("Hel"), text("lo")]);
        assert_eq!(MessageAppended::between(&old, &another_part), None);
        let earlier_part = streaming(vec![text("x"), text("b")]);
        let earlier_grew = streaming(vec![text("xy"), text("bc")]);
        assert_eq!(MessageAppended::between(&earlier_part, &earlier_grew), None);
        assert_eq!(MessageAppended::between(&old, &old), None);
        let tool = Part::Tool {
            id: "t".into(),
            name: "Read".into(),
            summary: String::new(),
            status: ToolStatus::Running,
            output: String::new(),
        };
        let with_tool = streaming(vec![tool.clone()]);
        assert_eq!(MessageAppended::between(&with_tool, &with_tool), None);
    }

    #[test]
    fn text_a_message_already_has_or_cannot_take_is_told_apart() {
        let appended = MessageAppended {
            chat_id: "c".into(),
            id: "m".into(),
            part: 0,
            at: 3,
            text: "lo".into(),
        };
        let mut ahead = streaming(vec![text("Hello there")]);
        assert_eq!(appended.apply(&mut ahead), Appended::Had);
        assert_eq!(ahead, streaming(vec![text("Hello there")]));
        let mut behind = streaming(vec![text("H")]);
        assert_eq!(appended.apply(&mut behind), Appended::Missed);
        let mut other = streaming(vec![text("Hey there")]);
        assert_eq!(appended.apply(&mut other), Appended::Missed);
        let mut no_part = streaming(Vec::new());
        assert_eq!(appended.apply(&mut no_part), Appended::Missed);
        let mut split = streaming(vec![text("Héllo")]);
        let inside_a_char = MessageAppended {
            at: 2,
            ..appended.clone()
        };
        assert_eq!(inside_a_char.apply(&mut split), Appended::Missed);
    }

    #[test]
    fn a_push_reads_from_json_text_as_it_does_from_a_value() {
        let appended = Push::MessageAppended(MessageAppended {
            chat_id: "c".into(),
            id: "m".into(),
            part: 2,
            at: 10,
            text: "more".into(),
        });
        let json = appended.data_json().expect("json");
        assert_eq!(
            json,
            r#"{"chatId":"c","id":"m","part":2,"at":10,"text":"more"}"#
        );
        assert_eq!(
            Push::from_json("message.appended", &json).expect("a push"),
            Some(appended.clone())
        );
        let value = appended.data().expect("a value");
        assert_eq!(
            Push::from_frame("message.appended", value).expect("a push"),
            Some(appended)
        );
        assert_eq!(
            Push::from_json("future.event", "{}").expect("skipped"),
            None
        );
    }
}
