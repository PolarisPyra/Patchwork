//! The methods the app answers, each tying its name to its params and answer.
//!
//! Pairing, devices and the event log are answered by the server itself; see [`crate::devices`].
//! [`ListDevices`] and [`RevokeDevice`] are here so a client can call them as it calls the rest.

use crate::{Method, NoParams};
use crate::app::{
    AgentInfo, AgentParams, DefaultEffortParams, DefaultModelParams, DesktopUpdate, ModelInfo,
    ProjectInfo, ProjectParams, ServerInfo, Settings, UpdateProjectParams, UpdateSettingsParams,
};
use crate::chats::{
    ArchiveParams, Chat, ChatParams, Handoff, NewChatParams, SubscribeChatParams, UpdateChatParams,
};
use crate::devices::{Device, DeviceAbout, DeviceParams};
use crate::messages::{AttachmentData, AttachmentParams, Message, MessagePage, MessagePageParams};
use crate::turns::{AnswerParams, PendingApprovals, QueuedParams, SendParams, Sent};
use crate::usage::{UsageParams, UsageSnapshot};

/// Declares a method marker and its [`Method`] impl.
macro_rules! method {
    ($(#[$doc:meta])* $marker:ident, $name:literal, $params:ty, $output:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy)]
        pub struct $marker;

        impl Method for $marker {
            const NAME: &'static str = $name;
            type Params = $params;
            type Output = $output;
        }
    };
}

method!(
    /// `server.info`: the app's version and folders.
    GetServerInfo,
    "server.info",
    NoParams,
    ServerInfo
);
method!(
    /// `projects.list`: the projects in their sidebar order.
    ListProjects,
    "projects.list",
    NoParams,
    Vec<ProjectInfo>
);
method!(
    /// `chats.list`: every chat a person started, without subagents' chats.
    ListChats,
    "chats.list",
    NoParams,
    Vec<Chat>
);
method!(
    /// `chats.subscribe`: subscribe this WebSocket to message body pushes for one visible chat,
    /// or `None` to receive only list summaries and approvals.
    SubscribeChat,
    "chats.subscribe",
    SubscribeChatParams,
    ()
);
method!(
    /// `messages.list`: one chat's messages, oldest first.
    ListMessages,
    "messages.list",
    ChatParams,
    Vec<Message>
);
method!(
    /// `messages.page`: one bounded page of a chat's messages, oldest first, with cursor metadata.
    ListMessagesPage,
    "messages.page",
    MessagePageParams,
    MessagePage
);
method!(
    GetAttachment,
    "messages.attachment",
    AttachmentParams,
    AttachmentData
);
method!(
    /// `chats.create`: a new chat, on the defaults where params leave them out.
    CreateChat,
    "chats.create",
    NewChatParams,
    Chat
);
method!(
    /// `chats.archive`: moves a chat to the archive, which stops its turn, or brings it back.
    ArchiveChat,
    "chats.archive",
    ArchiveParams,
    ()
);
method!(
    /// `chats.update`: renames a chat, pins or unpins it, or moves it to another agent or model.
    UpdateChat,
    "chats.update",
    UpdateChatParams,
    ()
);
method!(
    /// `chats.delete`: deletes a chat for good, with its subagents' chats.
    DeleteChat,
    "chats.delete",
    ChatParams,
    ()
);
method!(
    /// `chats.handoff`: the brief a model writes of a chat, for another chat to carry on from.
    /// It can take a minute or more the first time; the brief is kept until the chat moves on.
    GetHandoff,
    "chats.handoff",
    ChatParams,
    Handoff
);
method!(
    /// `chats.keptHandoff`: the brief `chats.handoff` wrote of a chat, while it still holds.
    ///
    /// It holds while the chat has not moved on and the settings choose the same writer. It
    /// writes nothing, so it answers at once; `None` means a new brief must be written.
    GetKeptHandoff,
    "chats.keptHandoff",
    ChatParams,
    Option<Handoff>
);
method!(
    /// `projects.remove`: removes a project and its chats from Patchwork; its folder stays.
    RemoveProject,
    "projects.remove",
    ProjectParams,
    ()
);
method!(
    /// `projects.update`: pins or unpins a project, or archives or restores it.
    UpdateProject,
    "projects.update",
    UpdateProjectParams,
    ()
);
method!(
    /// `turn.send`: a message to a chat, which starts, steers or queues a turn.
    SendTurn,
    "turn.send",
    SendParams,
    Sent
);
method!(
    /// `turn.steer`: sends a queued message into the running turn now.
    SteerTurn,
    "turn.steer",
    QueuedParams,
    ()
);
method!(
    /// `turn.unqueue`: takes back a queued message the agent has not seen.
    UnqueueTurn,
    "turn.unqueue",
    QueuedParams,
    ()
);
method!(
    /// `turn.stop`: stops a chat's running turn.
    StopTurn,
    "turn.stop",
    ChatParams,
    ()
);
method!(
    /// `approval.answer`: allows or denies an approval, or answers a question.
    AnswerApproval,
    "approval.answer",
    AnswerParams,
    ()
);
method!(ListApprovals, "approvals.list", NoParams, PendingApprovals);
method!(
    /// `settings.get`: the settings a client shows.
    GetSettings,
    "settings.get",
    NoParams,
    Settings
);
method!(SetSettings, "settings.set", UpdateSettingsParams, ());
method!(
    /// `agents.list`: the agents the user turned on.
    ListAgents,
    "agents.list",
    NoParams,
    Vec<AgentInfo>
);
method!(
    /// `models.list`: the models one agent offers, its default first.
    ListModels,
    "models.list",
    AgentParams,
    Vec<ModelInfo>
);
method!(
    /// `models.defaultEffort`: saves or forgets the thinking level new chats on a model start
    /// with.
    SetDefaultEffort,
    "models.defaultEffort",
    DefaultEffortParams,
    ()
);
method!(
    /// `models.default`: makes an agent and model what new chats start on.
    SetDefaultModel,
    "models.default",
    DefaultModelParams,
    ()
);
method!(
    /// `auth.devices`: the paired devices, newest first.
    ListDevices,
    "auth.devices",
    NoParams,
    Vec<Device>
);
method!(
    /// `auth.devices.revoke`: unpairs a device, which is cut off at once.
    RevokeDevice,
    "auth.devices.revoke",
    DeviceParams,
    ()
);
method!(
    /// `auth.devices.describe`: the calling device says what it is, which the lists of paired
    /// devices show under its name.
    DescribeDevice,
    "auth.devices.describe",
    DeviceAbout,
    ()
);
method!(
    /// `usage.list`: subscription usage limits for connected agents.
    GetUsage,
    "usage.list",
    UsageParams,
    UsageSnapshot
);
method!(
    /// `update.status`: where updating Patchwork on the computer stands; the first ask checks.
    GetUpdate,
    "update.status",
    NoParams,
    DesktopUpdate
);
method!(
    /// `update.install`: downloads the newest release on the computer and restarts into it.
    InstallUpdate,
    "update.install",
    NoParams,
    DesktopUpdate
);
