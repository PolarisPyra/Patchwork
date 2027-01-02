//! The methods a phone or the web client calls, each decoded into its `patchwork_protocol`
//! params, answered by the core's chat operations, and encoded in the shapes the clients have.
//! Only what the clients need to follow and drive a chat is here; every other method answers
//! that this version does not have it.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use patchwork_protocol::app::{
    AgentInfo, AgentParams, DefaultEffortParams, DefaultModelParams, DesktopUpdate,
    DesktopUpdateState, ModelInfo, ProjectFolderInfo, ProjectInfo, ProjectParams, ServerInfo,
    Settings, UpdateProjectParams, UpdateSettingsParams,
};
use patchwork_protocol::chats::{
    self as client, ArchiveParams, ChatParams, NewChatParams, UpdateChatParams,
};
use patchwork_protocol::messages::{AttachmentData, AttachmentParams, MessagePageParams};
use patchwork_protocol::methods::{
    AnswerApproval, ArchiveChat, CreateChat, DeleteChat, GetAttachment, GetHandoff, GetKeptHandoff,
    GetServerInfo, GetSettings, GetUpdate, GetUsage, InstallUpdate, ListAgents, ListApprovals,
    ListChats, ListMessages, ListMessagesPage, ListModels, ListProjects, RemoveProject, SendTurn,
    SetDefaultEffort, SetDefaultModel, SetSettings, SteerTurn, StopTurn, SubscribeChat,
    UnqueueTurn, UpdateChat, UpdateProject,
};
use patchwork_protocol::turns::{
    AnswerParams, PendingApprovalItem, PendingApprovals, QueuedParams, SendParams, Sent,
};
use patchwork_protocol::usage::{AgentUsage, UsageParams, UsageSnapshot, UsageWindow};
use patchwork_protocol::{Capabilities, Method, decode, encode};
use serde_json::Value;

use super::wire::{agent_id, client_chat, client_chat_as, client_messages, client_messages_page};
use crate::core::chats::{AccessMode, ApprovalStatus, NewChat};
use crate::core::provider::{AgentKind, detect_agent};
use crate::core::usage::ProviderUsage;
use crate::core::Core;
use crate::core::updates::{UpdateState, UpdateStatus};
use crate::platform::Error;

impl Core {
    pub(super) fn rpc_call(self: Arc<Self>, method: &str, params: &Value) -> Result<Value, Error> {
        let core = &self;
        match method {
            GetServerInfo::NAME => answer::<GetServerInfo>(params, |_| {
                let (generation, versions) = super::sync_state();
                Ok(ServerInfo {
                    version: crate::platform::VERSION.to_string(),
                    platform: platform().to_string(),
                    home_dir: crate::platform::files::paths::home_dir(),
                    data_dir: crate::platform::dirs().data.clone(),
                    capabilities: Capabilities::current(),
                    generation: Some(generation),
                    versions: Some(versions),
                })
            }),
            ListProjects::NAME => answer::<ListProjects>(params, |_| Ok(projects(core))),
            ListChats::NAME => answer::<ListChats>(params, |_| {
                let mut drafts = core.chat_drafts();
                let mut mentions = core.chat_draft_mentions_all();
                Ok(core
                    .list_chats()
                    .iter()
                    .filter(|c| c.parent.is_none())
                    .map(|c| patchwork_protocol::chats::Chat {
                        draft: drafts.remove(&c.id),
                        draft_mentions: mentions.remove(&c.id).unwrap_or_default(),
                        ..client_chat_as(c, core.turn_live(&c.id))
                    })
                    .collect())
            }),
            SubscribeChat::NAME => Err("chats.subscribe requires a WebSocket connection".into()),
            ListMessages::NAME => answer::<ListMessages>(params, |ChatParams { chat_id }| {
                let messages = core
                    .store()
                    .with_chat(&chat_id, |chat| chat.messages.clone())
                    .ok_or(crate::core::chats::NOT_FOUND)?;
                Ok(client_messages(&chat_id, &messages))
            }),
            ListMessagesPage::NAME => answer::<ListMessagesPage>(params, |p: MessagePageParams| {
                const DEFAULT_PAGE_LIMIT: usize = 40;
                const MAX_PAGE_LIMIT: usize = 100;
                const DEFAULT_PAGE_BYTES: usize = 512 * 1024;
                const MIN_PAGE_BYTES: usize = 64 * 1024;
                const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;

                let limit = p
                    .limit
                    .unwrap_or(DEFAULT_PAGE_LIMIT)
                    .clamp(1, MAX_PAGE_LIMIT);
                let max_bytes = p
                    .max_bytes
                    .unwrap_or(DEFAULT_PAGE_BYTES)
                    .clamp(MIN_PAGE_BYTES, MAX_PAGE_BYTES);
                let (messages, has_more) = core
                    .store()
                    .message_page(&p.chat_id, p.before_id.as_deref(), limit)
                    .ok_or(crate::core::chats::NOT_FOUND)?;
                Ok(client_messages_page(
                    &p.chat_id,
                    &messages,
                    has_more,
                    p.before_id.is_some(),
                    max_bytes,
                ))
            }),
            GetAttachment::NAME => answer::<GetAttachment>(params, |p: AttachmentParams| {
                let resolved =
                    if let Some(tool_id) = p.tool_id.as_deref().filter(|v| !v.is_empty()) {
                        resolve_tool_image(core, &p.chat_id, &p.message_id, tool_id)
                    } else {
                        resolve_image_attachment(core, &p.chat_id, &p.message_id, p.index)
                    }
                    .map_err(|err| Error::from(err.message))?;
                let payload = load_image_attachment(&resolved, p.max_dimension)?;
                Ok(AttachmentData {
                    name: resolved.name,
                    media_type: payload.media_type.to_string(),
                    data: BASE64_STANDARD.encode(&payload.bytes),
                    width: payload.dims.map(|(w, _)| w),
                    height: payload.dims.map(|(_, h)| h),
                    thumbnail: payload.thumbnail,
                })
            }),
            CreateChat::NAME => answer::<CreateChat>(params, |new| create_chat(core, new)),
            ArchiveChat::NAME => answer::<ArchiveChat>(params, |p: ArchiveParams| {
                core.chats().archive(&p.chat_id, p.archived)
            }),
            UpdateChat::NAME => answer::<UpdateChat>(params, |p: UpdateChatParams| {
                if let Some(title) = &p.title {
                    core.chats().rename(&p.chat_id, title)?;
                }
                if let Some(pinned) = p.pinned {
                    core.chats().pin(&p.chat_id, pinned)?;
                }
                if let Some(agent) = &p.agent {
                    core.chats()
                        .set_model(&p.chat_id, agent_kind(agent)?, p.model.clone())?;
                }
                if let Some(effort) = &p.effort {
                    let effort = Some(effort.as_str()).filter(|e| !e.is_empty());
                    core.chats().set_effort(&p.chat_id, effort)?;
                }
                if let Some(unread) = p.unread {
                    core.chats().set_unread(&p.chat_id, unread)?;
                }
                if let Some(draft) = &p.draft {
                    let mentions = p.draft_mentions.as_deref().unwrap_or_default();
                    core.set_chat_draft(&p.chat_id, draft, mentions)?;
                }
                Ok(())
            }),
            DeleteChat::NAME => answer::<DeleteChat>(params, |ChatParams { chat_id }| {
                core.chats().delete(&chat_id)
            }),
            GetHandoff::NAME => answer::<GetHandoff>(params, |ChatParams { chat_id }| {
                Ok(handoff(core.handoff_brief(&chat_id)?))
            }),
            GetKeptHandoff::NAME => answer::<GetKeptHandoff>(params, |ChatParams { chat_id }| {
                Ok(core.kept_handoff(&chat_id)?.map(handoff))
            }),
            RemoveProject::NAME => {
                answer::<RemoveProject>(params, |ProjectParams { project_id }| {
                    core.remove_project(&project_id)?;
                    // The window lists projects from the settings, so it reads them again.
                    core.reload_window_settings();
                    Ok(())
                })
            }
            UpdateProject::NAME => answer::<UpdateProject>(params, |p: UpdateProjectParams| {
                if let Some(pinned) = p.pinned {
                    core.set_project_pinned(&p.project_id, pinned)?;
                }
                if let Some(archived) = p.archived {
                    core.archive_project(&p.project_id, archived)?;
                }
                core.reload_window_settings();
                Ok(())
            }),
            SendTurn::NAME => answer::<SendTurn>(params, |p: SendParams| {
                let SendParams {
                    chat_id,
                    text,
                    uploads,
                    queue,
                    ..
                } = p;
                let attachments = uploads
                    .iter()
                    .map(|upload| {
                        let bytes = BASE64_STANDARD.decode(&upload.data).map_err(|e| {
                            Error::from(format!("{} did not arrive whole: {e}", upload.name))
                        })?;
                        core.attach_upload(&upload.name, &bytes)
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                let message = core.chats().send(&chat_id, text, attachments, queue)?;
                core.set_chat_draft(&chat_id, "", &[])?;
                Ok(Sent {
                    message_id: message.id,
                    steered: message.steer,
                    queued: message.queued,
                })
            }),
            SteerTurn::NAME => answer::<SteerTurn>(params, |p: QueuedParams| {
                core.chats().steer(&p.chat_id, &p.message_id)
            }),
            UnqueueTurn::NAME => answer::<UnqueueTurn>(params, |p: QueuedParams| {
                core.remove_queued(&p.chat_id, &p.message_id)
            }),
            StopTurn::NAME => answer::<StopTurn>(params, |ChatParams { chat_id }| {
                core.chats().stop_with_goal(&chat_id)
            }),
            AnswerApproval::NAME => answer::<AnswerApproval>(params, |p: AnswerParams| {
                let answers: HashMap<String, Vec<String>> =
                    p.answers.unwrap_or_default().into_iter().collect();
                let allow = p.allow.unwrap_or(false);
                if let Some(err) = core
                    .store()
                    .with_chat_as_held(&p.chat_id, |chat| {
                        let approval = chat
                            .messages
                            .iter()
                            .flat_map(|m| &m.approvals)
                            .find(|a| a.id == p.approval_id)?;
                        if approval.secret.is_some() {
                            return Some("Secrets can only be entered on your computer");
                        }
                        if allow
                            && !approval.questions.is_empty()
                            && approval.questions.iter().any(|q| {
                                answers
                                    .get(&q.id)
                                    .is_none_or(|v| v.iter().all(|s| s.trim().is_empty()))
                            })
                        {
                            return Some("Choose an answer before submitting");
                        }
                        None
                    })
                    .flatten()
                {
                    return Err(err.into());
                }
                core.chats()
                    .answer(&p.chat_id, &p.approval_id, allow, answers, None)
            }),
            ListApprovals::NAME => answer::<ListApprovals>(params, |_| {
                let version = core.approvals_version();
                let running: HashSet<String> = core.runner.running().into_iter().collect();
                let items = core.store().with_chats(|chats| {
                    let mut items = Vec::new();
                    for chat in chats {
                        if chat.archived_at.is_some() {
                            continue;
                        }
                        let is_running = running.contains(&chat.id);
                        for message in &chat.messages {
                            for approval in &message.approvals {
                                if approval.status != ApprovalStatus::Pending
                                    || approval.auto
                                    || (!is_running && !approval.by_message)
                                {
                                    continue;
                                }
                                items.push(PendingApprovalItem {
                                    chat_id: chat.id.clone(),
                                    message_id: message.id.clone(),
                                    id: approval.id.clone(),
                                    title: approval.title.clone(),
                                    detail: approval.detail.clone(),
                                    questions: approval.questions.clone(),
                                    secret: approval.secret.is_some(),
                                    parent_chat_id: chat.parent.as_ref().map(|p| p.chat_id.clone()),
                                });
                            }
                        }
                    }
                    items
                });
                Ok(PendingApprovals { version, items })
            }),
            GetSettings::NAME => answer::<GetSettings>(params, |_| Ok(client_settings(core))),
            SetSettings::NAME => answer::<SetSettings>(params, |p: UpdateSettingsParams| {
                if let Some(project_sort) = p.project_sort {
                    core.update_settings(|s| s.project_sort = project_sort)?;
                    core.reload_window_settings();
                }
                Ok(())
            }),
            ListAgents::NAME => answer::<ListAgents>(params, |_| {
                Ok(core
                    .store()
                    .settings()
                    .agents
                    .iter()
                    .map(|agent| AgentInfo {
                        id: agent_id(*agent),
                        name: agent.identity().name.to_string(),
                        installed: true,
                        version: None,
                        signed_in: None,
                        path: None,
                    })
                    .collect())
            }),
            ListModels::NAME => answer::<ListModels>(params, |p: AgentParams| {
                let kind = agent_kind(&p.agent)?;
                let tokens = core.settings().tokens;
                Ok(crate::core::provider::list_models(kind)
                    .into_iter()
                    .map(|m| ModelInfo {
                        default_effort: tokens
                            .default_effort(kind, m.id.as_deref().or(m.default_model.as_deref()))
                            .map(String::from),
                        id: m.id,
                        label: m.label,
                        legacy: m.is_legacy,
                        efforts: m.efforts,
                    })
                    .collect())
            }),
            SetDefaultEffort::NAME => {
                answer::<SetDefaultEffort>(params, |p: DefaultEffortParams| {
                    let kind = agent_kind(&p.agent)?;
                    core.update_settings(|s| {
                        s.tokens.set_default_effort(kind, &p.model, p.effort);
                    })?;
                    core.reload_window_settings();
                    Ok(())
                })
            }
            SetDefaultModel::NAME => answer::<SetDefaultModel>(params, |p: DefaultModelParams| {
                let kind = agent_kind(&p.agent)?;
                core.update_settings(|s| {
                    if s.agents.contains(&kind) {
                        s.set_default_agent(kind);
                    }
                    match p.model {
                        Some(model) => {
                            s.tokens.default_models.insert(kind, model);
                        }
                        None => {
                            s.tokens.default_models.remove(&kind);
                        }
                    }
                })?;
                core.reload_window_settings();
                Ok(())
            }),
            GetUsage::NAME => answer::<GetUsage>(params, |p: UsageParams| Ok(usage(core, &p))),
            GetUpdate::NAME => answer::<GetUpdate>(params, |_| {
                let status = core.update_status();
                if status.state == UpdateState::Idle {
                    core.check_for_updates();
                }
                Ok(desktop_update(status))
            }),
            InstallUpdate::NAME => answer::<InstallUpdate>(params, |_| {
                core.install_update_and_restart()?;
                Ok(desktop_update(core.update_status()))
            }),
            _ => Err(format!("{method} is not available in this version of Patchwork").into()),
        }
    }
}

pub(super) fn client_settings(core: &Core) -> Settings {
    let settings = core.store().settings();
    Settings {
        default_agent: agent_id(settings.default_agent()),
        default_access_mode: AccessMode::default(),
        show_thoughts: settings.show_thoughts,
        terminal_shell: None,
        terminal_font_size: 12,
        default_models: settings
            .tokens
            .default_models
            .iter()
            .map(|(kind, model)| (agent_id(*kind), model.clone()))
            .collect(),
        project_sort: settings.project_sort,
    }
}

/// Decodes `params` for `M`, runs `op` on them, and encodes its answer.
fn answer<M: Method>(
    params: &Value,
    op: impl FnOnce(M::Params) -> Result<M::Output, Error>,
) -> Result<Value, Error> {
    let output = op(decode::<M>(params)?)?;
    Ok(encode::<M>(&output)?)
}

/// Where updating stands, as a paired device reads it.
pub(super) fn desktop_update(status: UpdateStatus) -> DesktopUpdate {
    let state = match status.state {
        UpdateState::Idle => DesktopUpdateState::Idle,
        UpdateState::Checking => DesktopUpdateState::Checking,
        UpdateState::UpToDate => DesktopUpdateState::UpToDate,
        UpdateState::Available { version } => DesktopUpdateState::Available { version },
        UpdateState::Downloading {
            version,
            downloaded,
            total,
        } => DesktopUpdateState::Downloading {
            version,
            downloaded,
            total,
        },
        UpdateState::Ready { version } => DesktopUpdateState::Ready { version },
        UpdateState::Failed { message } => DesktopUpdateState::Failed { message },
    };
    DesktopUpdate {
        can_install: status.can_install,
        state,
    }
}

/// The platform as Node names it, which the web client expects.
fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

fn projects(core: &Core) -> Vec<ProjectInfo> {
    let folders = core.store().folders();
    core.store()
        .settings()
        .projects
        .iter()
        .enumerate()
        .map(|(position, p)| {
            let project_folders = folders
                .iter()
                .filter(|f| f.project_id == p.id)
                .enumerate()
                .map(|(folder_pos, f)| ProjectFolderInfo {
                    id: f.id.clone(),
                    name: f.name.clone(),
                    position: folder_pos,
                })
                .collect();
            ProjectInfo {
                id: p.id.clone(),
                name: p.name.clone(),
                path: p.path.clone(),
                position,
                created_at: 0,
                exists: p.host().is_some() || Path::new(&p.path).is_dir(),
                pinned: p.pinned,
                archived_at: p.archived_at,
                folders: project_folders,
            }
        })
        .collect()
}

/// `chats.create`: a chat in the project, on the agent and model given or the settings' defaults.
fn create_chat(core: &Arc<Core>, new: NewChatParams) -> Result<client::Chat, Error> {
    let settings = core.store().settings();
    let overrides_project = new.agent.is_some() || new.model.is_some() || new.effort.is_some();
    let agent = match new.agent {
        Some(id) => agent_kind(&id)?,
        None => settings.default_agent(),
    };
    let access_mode = match new.access_mode.as_deref() {
        None => AccessMode::default(),
        Some(name) => client::AccessMode::named(name)
            .ok_or_else(|| format!("Bad params for {}: no access mode {name}", CreateChat::NAME))?,
    };
    let folder_id = new.project_id.as_deref().and(new.folder_id.as_deref());
    if let (Some(pid), Some(fid)) = (new.project_id.as_deref(), folder_id) {
        let valid = core
            .store()
            .folders()
            .iter()
            .any(|f| f.id == fid && f.project_id == pid);
        if !valid {
            return Err(format!("Bad params for {}: no folder {fid}", CreateChat::NAME).into());
        }
    }
    let model = new
        .model
        .or_else(|| settings.tokens.default_models.get(&agent).cloned());
    let effort = new.effort.or_else(|| {
        let runs_on = model.clone().or_else(|| {
            crate::core::provider::list_models(agent)
                .into_iter()
                .find(|m| m.id.is_none())
                .and_then(|m| m.default_model)
        });
        settings
            .tokens
            .default_effort(agent, runs_on.as_deref())
            .map(String::from)
    });
    // Announced as starting a chat elsewhere is, so the window and other clients list it.
    let mut chat = core.chats().create(NewChat {
        id: None,
        project_id: new.project_id,
        agent,
        model,
        access_mode,
        effort,
        compact_window: None,
        overrides_project,
    })?;
    if let Some(fid) = folder_id {
        let ids: Vec<String> = std::iter::once(chat.id.clone())
            .chain(core.store().with_chats(|chats| {
                chats
                    .iter()
                    .filter(|t| {
                        t.id != chat.id
                            && t.project_id == chat.project_id
                            && t.folder_id.as_deref() == Some(fid)
                            && t.archived_at.is_none()
                    })
                    .map(|t| t.id.clone())
                    .collect::<Vec<_>>()
            }))
            .collect();
        core.reorder_chats(&ids, Some(fid))?;
        chat = core.chat(&chat.id)?;
    }
    Ok(client_chat(core, &chat))
}

/// The agent with wire id `id`.
fn agent_kind(id: &str) -> Result<AgentKind, Error> {
    serde_json::from_value::<AgentKind>(Value::String(id.to_string()))
        .map_err(|_unknown| format!("Patchwork has no agent {id}").into())
}

const USAGE_AGENTS: [AgentKind; 8] = [
    AgentKind::Claude,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::Grok,
    AgentKind::OpenCode,
    AgentKind::Kimi,
    AgentKind::Qwen,
    AgentKind::Auggie,
];

/// `usage.list`: reads subscription usage limits for the connected agents (or one requested agent).
fn usage(core: &Arc<Core>, params: &UsageParams) -> UsageSnapshot {
    let settings = core.store().settings();
    let shown: Vec<AgentKind> = USAGE_AGENTS
        .into_iter()
        .filter(|kind| settings.agents.contains(kind))
        .collect();
    let configured = !shown.is_empty();
    let requested: Vec<AgentKind> = match params.agent.as_deref() {
        Some(id) => shown
            .into_iter()
            .filter(|&kind| agent_id(kind) == id)
            .collect(),
        None => shown,
    };
    let refresh = params.refresh;
    let agents: Vec<AgentUsage> = std::thread::scope(|scope| {
        let handles: Vec<_> = requested
            .into_iter()
            .map(|kind| scope.spawn(move || probe_agent_usage(core, kind, refresh)))
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .filter(|entry| entry.installed || params.agent.is_some())
            .collect()
    });
    let api_usable = settings.agents.contains(&AgentKind::Api)
        && crate::core::provider::api::providers()
            .iter()
            .any(|p| p.enabled && !p.models.is_empty());
    UsageSnapshot {
        agents,
        configured,
        api_usable,
    }
}

/// Probes one agent's install, sign-in and subscription usage limits.
///
/// A fresh cached reading is returned as it stands. Otherwise the provider is asked first, and
/// when that already produced numbers the sign-in check is skipped. That check runs the CLI, and
/// running it before the read held the numbers back until it finished.
fn probe_agent_usage(core: &Core, kind: AgentKind, refresh: bool) -> AgentUsage {
    if !refresh
        && let Some(usage) = core.usage.fresh(kind)
        && has_numbers(&usage)
    {
        return cached_usage(kind, usage);
    }
    let usage = core.usage.get(kind, refresh);
    if has_numbers(&usage) {
        return cached_usage(kind, usage);
    }
    let status = detect_agent(kind);
    let ready = status.installed && status.signed_in;
    agent_usage(
        kind,
        status.installed,
        status.signed_in,
        (!status.detail.is_empty()).then_some(status.detail),
        ready.then_some(usage),
    )
}

/// Numbers the screen can draw, so it does not wait on a sign-in check to show them.
fn has_numbers(usage: &ProviderUsage) -> bool {
    !usage.windows.is_empty() || usage.retry_at.is_some()
}

/// A cached or just-read limit, from an agent that is installed and signed in.
fn cached_usage(kind: AgentKind, usage: ProviderUsage) -> AgentUsage {
    agent_usage(kind, true, true, None, Some(usage))
}

fn agent_usage(
    kind: AgentKind,
    installed: bool,
    signed_in: bool,
    status_detail: Option<String>,
    usage: Option<ProviderUsage>,
) -> AgentUsage {
    let (plan, windows, error, updated_at, retry_at) = match usage {
        Some(u) => (
            u.plan,
            u.windows
                .into_iter()
                .map(|w| UsageWindow {
                    label: w.label,
                    group: w.group,
                    used_percent: w.used_percent,
                    resets_at: w.resets_at,
                    disabled: w.disabled,
                })
                .collect(),
            u.error,
            u.updated_at,
            u.retry_at,
        ),
        None => (None, Vec::new(), None, None, None),
    };
    AgentUsage {
        id: agent_id(kind),
        name: kind.identity().name.to_string(),
        installed,
        signed_in,
        status_detail,
        plan,
        windows,
        error,
        updated_at,
        retry_at,
    }
}

/// A kept brief as the clients read it.
fn handoff(brief: patchwork_domain::handoff::Brief) -> client::Handoff {
    client::Handoff {
        header: brief.header,
        body: brief.body,
        writer: brief.writer,
    }
}

/// Bounds accepted thumbnail dimensions so clients cannot request huge resamples.
const MIN_THUMB_DIMENSION: u32 = 64;
const MAX_THUMB_DIMENSION: u32 = 2048;
/// If an image already fits inside `max_dimension` and stays under this byte budget, return the
/// original bytes directly rather than re-encoding.
const MAX_PASSTHROUGH_THUMB_BYTES: usize = 512 * 1024;
/// Maximum source pixel count decoded when generating an inline thumbnail.
const MAX_DECODE_PIXELS: u64 = 64_000_000;
/// JPEG quality used for opaque downscaled thumbnails.
const THUMB_JPEG_QUALITY: u8 = 82;

pub(super) struct ResolvedImageAttachment {
    pub(super) name: String,
    pub(super) path: String,
    pub(super) media_type: &'static str,
    pub(super) len: u64,
}

pub(super) struct AttachmentResolveError {
    pub(super) status: u16,
    pub(super) reason: &'static str,
    pub(super) message: String,
}

pub(super) struct LoadedImagePayload {
    pub(super) bytes: Vec<u8>,
    pub(super) media_type: &'static str,
    pub(super) dims: Option<(u32, u32)>,
    pub(super) thumbnail: bool,
}

/// Validates an already-authorized image path on disk before serving it to a remote client.
fn validate_image_file(
    name: String,
    path: String,
) -> Result<ResolvedImageAttachment, AttachmentResolveError> {
    if path.is_empty() || crate::core::agent_tools::is_unc_path(Path::new(&path)) {
        return Err(AttachmentResolveError {
            status: 400,
            reason: "Bad Request",
            message: "Image path is not allowed".to_string(),
        });
    }
    let media_type =
        patchwork_domain::chats::image_media_type(&path).ok_or_else(|| AttachmentResolveError {
            status: 400,
            reason: "Bad Request",
            message: "Attachment is not a previewable image".to_string(),
        })?;
    let meta = std::fs::metadata(&path).map_err(|e| AttachmentResolveError {
        status: 404,
        reason: "Not Found",
        message: e.to_string(),
    })?;
    if !meta.is_file() {
        return Err(AttachmentResolveError {
            status: 400,
            reason: "Bad Request",
            message: "Attachment is not a file".to_string(),
        });
    }
    if meta.len() > crate::core::chats::attachments::MAX_ATTACHMENT_BYTES {
        return Err(AttachmentResolveError {
            status: 413,
            reason: "Content Too Large",
            message: "Attachment is too large to preview".to_string(),
        });
    }
    Ok(ResolvedImageAttachment {
        name,
        path,
        media_type,
        len: meta.len(),
    })
}

/// Resolves an image attachment strictly through stored chat -> message -> attachment metadata.
/// Never accepts or exposes arbitrary filesystem paths.
pub(super) fn resolve_image_attachment(
    core: &Core,
    chat_id: &str,
    message_id: &str,
    index: usize,
) -> Result<ResolvedImageAttachment, AttachmentResolveError> {
    let attachment = core
        .store()
        .with_chat(chat_id, |chat| {
            let message = chat
                .messages
                .iter()
                .find(|m| m.id == message_id)
                .ok_or("No such message")?;
            message
                .attachments
                .get(index)
                .cloned()
                .ok_or("No such attachment")
        })
        .ok_or_else(|| AttachmentResolveError {
            status: 404,
            reason: "Not Found",
            message: crate::core::chats::NOT_FOUND.to_string(),
        })?
        .map_err(|msg| AttachmentResolveError {
            status: 404,
            reason: "Not Found",
            message: msg.to_string(),
        })?;
    if attachment.kind != patchwork_domain::chats::AttachmentKind::Image {
        return Err(AttachmentResolveError {
            status: 400,
            reason: "Bad Request",
            message: "Attachment is not an image".to_string(),
        });
    }
    validate_image_file(attachment.name, attachment.path)
}

/// Resolves an image produced by a finished tool call strictly through stored
/// chat -> message -> tool -> `ToolCard.image`. Never accepts arbitrary filesystem paths.
pub(super) fn resolve_tool_image(
    core: &Core,
    chat_id: &str,
    message_id: &str,
    tool_id: &str,
) -> Result<ResolvedImageAttachment, AttachmentResolveError> {
    let (status, output, output_cut) = core
        .store()
        .with_chat(chat_id, |chat| {
            let message = chat
                .messages
                .iter()
                .find(|m| m.id == message_id)
                .ok_or("No such message")?;
            let tool = message
                .tools
                .iter()
                .find(|t| t.id == tool_id)
                .ok_or("No such tool call")?;
            Ok((tool.status, tool.output.clone(), tool.output_cut))
        })
        .ok_or_else(|| AttachmentResolveError {
            status: 404,
            reason: "Not Found",
            message: crate::core::chats::NOT_FOUND.to_string(),
        })?
        .map_err(|msg: &str| AttachmentResolveError {
            status: 404,
            reason: "Not Found",
            message: msg.to_string(),
        })?;
    if status != crate::core::chats::StepStatus::Done {
        return Err(AttachmentResolveError {
            status: 404,
            reason: "Not Found",
            message: "Tool image is not ready".to_string(),
        });
    }
    let output = if output_cut {
        core.tool_output(message_id, tool_id)
    } else {
        output.or_else(|| core.tool_output(message_id, tool_id))
    }
    .ok_or_else(|| AttachmentResolveError {
        status: 404,
        reason: "Not Found",
        message: "Tool has no output".to_string(),
    })?;
    let card = patchwork_domain::chats::ToolCard::parse(&output).ok_or_else(|| {
        AttachmentResolveError {
            status: 404,
            reason: "Not Found",
            message: "Tool has no image".to_string(),
        }
    })?;
    let path = card.image.ok_or_else(|| AttachmentResolveError {
        status: 404,
        reason: "Not Found",
        message: "Tool has no image".to_string(),
    })?;
    let name = Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| AttachmentResolveError {
            status: 400,
            reason: "Bad Request",
            message: "Image path has no file name".to_string(),
        })?;
    validate_image_file(name, path)
}

/// Reads oriented `(width, height)` from an image file header without loading the whole file.
pub(super) fn image_dimensions_from_path(path: &str) -> Option<(u32, u32)> {
    let reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let dims = image::ImageDecoder::dimensions(&decoder);
    let orientation = image::ImageDecoder::orientation(&mut decoder)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    Some(oriented_dimensions(dims, orientation))
}

fn oriented_dimensions(
    (w, h): (u32, u32),
    orientation: image::metadata::Orientation,
) -> (u32, u32) {
    match orientation {
        image::metadata::Orientation::Rotate90
        | image::metadata::Orientation::Rotate270
        | image::metadata::Orientation::Rotate90FlipH
        | image::metadata::Orientation::Rotate270FlipH => (h, w),
        _ => (w, h),
    }
}

/// Loads an image attachment, optionally producing a bounded thumbnail whose longest side is at
/// most `max_dimension` pixels.
pub(super) fn load_image_attachment(
    resolved: &ResolvedImageAttachment,
    max_dimension: Option<u32>,
) -> Result<LoadedImagePayload, Error> {
    let bytes = std::fs::read(&resolved.path).map_err(|e| e.to_string())?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .ok();
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(crate::core::chats::attachments::MAX_IMAGE_DECODE_ALLOC_BYTES);
    limits.max_image_width = Some(crate::core::chats::attachments::MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(crate::core::chats::attachments::MAX_IMAGE_DIMENSION);
    if let Some(reader) = reader.as_mut() {
        reader.limits(limits);
    }

    let Some(max_dim) = max_dimension.map(|d| d.clamp(MIN_THUMB_DIMENSION, MAX_THUMB_DIMENSION))
    else {
        let dims = reader.and_then(|r| r.into_decoder().ok()).map(|mut d| {
            let dims = image::ImageDecoder::dimensions(&d);
            let orientation = image::ImageDecoder::orientation(&mut d)
                .unwrap_or(image::metadata::Orientation::NoTransforms);
            oriented_dimensions(dims, orientation)
        });
        return Ok(LoadedImagePayload {
            bytes,
            media_type: resolved.media_type,
            dims,
            thumbnail: false,
        });
    };

    let Some(mut decoder) = reader.and_then(|r| r.into_decoder().ok()) else {
        return Ok(LoadedImagePayload {
            bytes,
            media_type: resolved.media_type,
            dims: None,
            thumbnail: false,
        });
    };
    let raw_dims = image::ImageDecoder::dimensions(&decoder);
    let orientation = image::ImageDecoder::orientation(&mut decoder)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let oriented = oriented_dimensions(raw_dims, orientation);
    let needs_resize = oriented.0 > max_dim || oriented.1 > max_dim;
    if !needs_resize && bytes.len() <= MAX_PASSTHROUGH_THUMB_BYTES {
        drop(decoder);
        return Ok(LoadedImagePayload {
            bytes,
            media_type: resolved.media_type,
            dims: Some(oriented),
            thumbnail: false,
        });
    }
    let pixels = u64::from(raw_dims.0).saturating_mul(u64::from(raw_dims.1));
    if pixels == 0 || pixels > MAX_DECODE_PIXELS {
        return Err("Image dimensions exceed safe thumbnail limits".into());
    }
    let Ok(mut img) = image::DynamicImage::from_decoder(decoder) else {
        return Ok(LoadedImagePayload {
            bytes,
            media_type: resolved.media_type,
            dims: Some(oriented),
            thumbnail: false,
        });
    };
    img.apply_orientation(orientation);
    let thumb = if needs_resize {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let thumb_dims = (thumb.width(), thumb.height());
    let mut out = Vec::new();
    let media_type = if thumb.color().has_alpha() {
        thumb
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .map_err(|e| format!("Could not encode image thumbnail: {e}"))?;
        "image/png"
    } else {
        let rgb = thumb.to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, THUMB_JPEG_QUALITY)
            .encode_image(&rgb)
            .map_err(|e| format!("Could not encode image thumbnail: {e}"))?;
        "image/jpeg"
    };
    Ok(LoadedImagePayload {
        bytes: out,
        media_type,
        dims: Some(thumb_dims),
        thumbnail: true,
    })
}
