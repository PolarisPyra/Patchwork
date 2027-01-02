//! Chats: chats and tasks, their messages, and creating, changing and removing them.

pub(crate) mod attachments;
pub mod tools;
pub mod delegate;
mod granular;
mod messages;
mod lifecycle;
mod list;
mod options;
pub(crate) mod title;
pub(crate) mod transcript;
pub(crate) mod continuity;
pub(crate) mod handoff;
mod types;

#[doc(inline)]
pub use patchwork_domain::chats::{
    Approval, ApprovalStatus, Attachment, AttachmentKind, BackgroundTask, CheckFailure,
    CheckStatus, EditLines, MAX_TOOL_OUTPUT, Message, MessageStatus, Part, Parts, PlanStep,
    Question, QuestionOption, Refusal, ReviewStatus, Role, StepStatus, SubAgent, TaskStatus,
    TokenUsage, ToolCall, TurnChecks, TurnReview, TurnTrees, answer_with_attachments,
    image_media_type, tool_output, without_attached_files,
};
pub(crate) use messages::{ApprovalExt, AttachmentExt, MessageExt};
#[doc(inline)]
pub use granular::{AgentPick, Granular, Reserves};
pub(crate) use granular::{project_key, sub_agent_of};
#[doc(inline)]
pub(crate) use lifecycle::resume_point_key;
pub use lifecycle::{ForkLineage, NewChat};
pub use list::{LAST_CHAT_KEY, LAST_PLACE_KEY};
#[doc(inline)]
pub use patchwork_domain::chats::{Ask, AskKind, Standing};
#[doc(inline)]
pub use attachments::is_long_paste;
pub use title::{title_from, without_leading_attachments};
#[doc(inline)]
pub use patchwork_domain::chats::{
    AccessMode, Chat, ChatParent, Goal, GoalStatus, LastPlace, ResumePoint,
};
pub(crate) use types::{ChatExt, NOT_FOUND};
