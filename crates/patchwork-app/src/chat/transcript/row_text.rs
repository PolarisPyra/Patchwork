//! The text of a transcript row, for a selection that runs over rows the list never drew.

use std::sync::Arc;

use patchwork_client::local::core::chats::{Message, MessageStatus, Part, Role as MessageRole};
use patchwork_client::local::core::orchestration::{Upkeep, upkeep};
use patchwork_ui::chat::turn_contents::{Entry, Step, steps_of, tool_label};
use patchwork_ui::chat::turns::is_goal_upkeep;
use patchwork_ui::text::markdown::{plain_text, with_chips};

use super::message_list::{Piece, Row};

/// What the transcript's rows are cut from, taken as it renders: each row's message and piece,
/// and the shown messages.
pub struct RowTexts {
    rows: Vec<(usize, Piece)>,
    messages: Vec<Arc<Message>>,
    notes: patchwork_ui::chat::turn_contents::StepView,
}

impl RowTexts {
    pub fn new(
        rows: &[Row],
        messages: Vec<Arc<Message>>,
        notes: patchwork_ui::chat::turn_contents::StepView,
    ) -> Self {
        Self {
            rows: rows.iter().map(|row| (row.message, row.piece)).collect(),
            messages,
            notes,
        }
    }

    /// Row `i`'s text as a selection copies it: its words without the marks they are written
    /// in, and none for a row that only frames a reply.
    pub fn text(&self, i: usize) -> String {
        let Some(&(message, piece)) = self.rows.get(i) else {
            return String::new();
        };
        let Some(m) = self.messages.get(message) else {
            return String::new();
        };
        match piece {
            Piece::Head | Piece::Foot => String::new(),
            Piece::Whole if m.role == MessageRole::User => {
                if is_goal_upkeep(&m.text) || upkeep(&m.text) == Some(Upkeep::Compact) {
                    String::new()
                } else {
                    plain_text(&with_chips(m.text.trim()))
                }
            }
            // A reply that only clears the goal, or only compacts.
            Piece::Whole => {
                let only_compacts = m.text.trim().is_empty()
                    && m.parts.iter().all(|p| matches!(p, Part::Compaction { .. }))
                    && matches!(m.status, MessageStatus::Streaming | MessageStatus::Complete);
                if only_compacts {
                    return String::new();
                }
                let text = steps_of(m, self.notes)
                    .iter()
                    .filter_map(|step| match step {
                        Step::Text(text) | Step::Said(text) => Some(*text),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                plain_text(&text)
            }
            Piece::Step { step, from, to } => {
                let Some(step) = steps_of(m, self.notes).into_iter().nth(step) else {
                    return String::new();
                };
                match step {
                    Step::Text(text) | Step::Said(text) => {
                        plain_text(text.get(from..to).unwrap_or_default())
                    }
                    Step::Plan(text) => plain_text(text),
                    Step::Work(entries) => entries
                        .get(from..to)
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|entry| match entry {
                            Entry::Tool(tool) => Some(tool_label(tool)),
                            Entry::Thinking { .. } => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                    Step::Agents(tools) => tools
                        .iter()
                        .map(|tool| tool_label(tool))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    Step::Note(tool) | Step::Card(tool) => tool_label(tool),
                    Step::Approvals(_) | Step::Compaction(_) => String::new(),
                }
            }
        }
    }
}
