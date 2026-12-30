//! What the reader of an agent's output needs to save and publish one turn's events, and the
//! empty reply its output streams into.

use crate::core::chats::{MessageExt};
use crate::core::system::Locked;
use super::running::{NativeTurn, Pending, RunningTurn, Settings};
use crate::core::orchestration::output::ingest::Wake;
use crate::core::orchestration::turn::end::background_id;

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::core::orchestration::changes::attribution::{Reach, SharedAttribution};
use crate::core::provider::{TurnSpec, ProviderKind};
use crate::core::provider;
use crate::core::Core;
use crate::core::chats::AccessMode;
use crate::core::events::ChatEvent;
use crate::core::provider::AgentKind;
use crate::core::chats::Attachment;
use crate::core::chats::Message;
use crate::core::chats::MessageStatus;
use crate::core::chats::Role;
use crate::core::orchestration::turn::process::Interrupts;
use crate::core::orchestration::turn::process::close_stdin_unless_steered;
use crate::core::orchestration::turn::process::Stdin;
use crate::core::orchestration::messages::queue::Queue;
use crate::core::orchestration::messages::queue::Steers;
use crate::core::orchestration::output::stream::publish;
use crate::core::orchestration::output::stream::Unsaved;
use crate::core::orchestration::tasks::subagents::Controls;

/// Everything the stdout reader needs to persist and publish one turn's events.
pub(in crate::core::orchestration) struct Turn {
    pub(in crate::core::orchestration) core: Arc<Core>,
    pub(in crate::core::orchestration) chat_id: String,
    pub(in crate::core::orchestration) message_id: String,
    pub(in crate::core::orchestration) active_message: Arc<Mutex<String>>,
    pub(in crate::core::orchestration) agent: AgentKind,
    pub(in crate::core::orchestration) cancelled: Arc<AtomicBool>,
    pub(in crate::core::orchestration) cancel_gen: Arc<AtomicU64>,
    pub(in crate::core::orchestration) interrupts: Arc<Interrupts>,
    pub(in crate::core::orchestration) exited: Arc<AtomicBool>,
    /// The files this reply changed, as far as they are known yet.
    pub(in crate::core::orchestration) attribution: SharedAttribution,
    /// The agent's systemd scope, when agents run in scopes.
    pub(in crate::core::orchestration) scope: Option<String>,
    pub(in crate::core::orchestration) stdin: Stdin,
    pub(in crate::core::orchestration) pending: Pending,
    pub(in crate::core::orchestration) native: NativeTurn,
    pub(in crate::core::orchestration) steers: Steers,
    pub(in crate::core::orchestration) queue: Queue,
    pub(in crate::core::orchestration) controls: Controls,
    pub(in crate::core::orchestration) idle: Arc<AtomicBool>,
    /// Antigravity is at work on a reply it started by itself, while the chat counts as idle.
    /// Retiring the agent waits for that work to end.
    pub(in crate::core::orchestration) alone: Arc<AtomicBool>,
    /// Patchwork stopped the Antigravity reply to compact it. A steer meanwhile waits for the
    /// compaction to end instead of stopping it.
    pub(in crate::core::orchestration) compacting: Arc<AtomicBool>,
    /// An agent that stops its reply for a steer was sent the stop and has yet to take the
    /// steers. A steer meanwhile joins them instead of sending another stop.
    pub(in crate::core::orchestration) cancelling: Arc<AtomicBool>,
    /// Starts the reply to a message the idle agent was sent, before the agent says anything.
    pub(in crate::core::orchestration) wake: Wake,
    /// When the agent last said anything (ms since epoch), which `watch` reads to tell the user
    /// a reply has gone quiet.
    pub(in crate::core::orchestration) last_output: Arc<AtomicU64>,
    /// The reply has calls still running, which may say nothing for as long as they run.
    pub(in crate::core::orchestration) calls_open: Arc<AtomicBool>,
    /// `watch` stopped the Antigravity reply for saying nothing for `STALL_LIMIT`.
    pub(in crate::core::orchestration) stalled: Arc<AtomicBool>,
    pub(in crate::core::orchestration) root: String,
    pub(in crate::core::orchestration) session_id: Option<String>,
    pub(in crate::core::orchestration) live_session_id: Arc<Mutex<Option<String>>>,
    pub(in crate::core::orchestration) model: Option<String>,
    pub(in crate::core::orchestration) vision_model: Option<crate::core::settings::VisionModel>,
    pub(in crate::core::orchestration) text: String,
    pub(in crate::core::orchestration) native_goal_objective: Option<String>,
    pub(in crate::core::orchestration) native_goal_paused: Option<bool>,
    pub(in crate::core::orchestration) native_goal_question_resume: Option<String>,
    /// See `TurnRequest::resumes`; kept for the turn that reruns this one in a new session.
    pub(in crate::core::orchestration) resumes: bool,
    pub(in crate::core::orchestration) history: Option<crate::core::chats::continuity::History>,
    /// Keep a new session private to this process until the first successful reply.
    pub(in crate::core::orchestration) restoring: bool,
    /// The chat's access mode, changed live when the user switches it mid-turn.
    pub(in crate::core::orchestration) mode: Arc<Mutex<AccessMode>>,
    /// Shared with [`RunningTurn::stale`] so steers do not reuse a process that needs a restart.
    pub(in crate::core::orchestration) stale: Arc<AtomicBool>,
    pub(in crate::core::orchestration) effort: Option<String>,
    pub(in crate::core::orchestration) compact_window: Arc<AtomicU64>,
    /// The model and effort for the next reply, which `model` and `effort` were at launch.
    pub(in crate::core::orchestration) settings: Settings,
    /// What `spec` passes as `TurnSpec::step_limit`.
    pub(in crate::core::orchestration) step_limit: u32,
    /// What `spec` passes as `TurnSpec::token_limit`.
    pub(in crate::core::orchestration) token_limit: u64,
    pub(in crate::core::orchestration) reply_idle_minutes: u32,
    pub(in crate::core::orchestration) attachments: Vec<Attachment>,
    pub(in crate::core::orchestration) images: Vec<provider::Image>,
    /// What `spec` passes as `TurnSpec::instructions`.
    pub(in crate::core::orchestration) instructions: Option<String>,
    /// What `spec` passes as `TurnSpec::skills_dir`.
    pub(in crate::core::orchestration) skills_dir: Option<String>,
    /// What `spec` passes as `TurnSpec::guarded`.
    pub(in crate::core::orchestration) guarded: Vec<crate::core::permissions::Guarded>,
    /// What `spec` passes as `TurnSpec::agents`.
    pub(in crate::core::orchestration) agents: Vec<crate::core::extensions::agents::Agent>,
    /// What `spec` passes as `TurnSpec::hooks`.
    pub(in crate::core::orchestration) hooks: Vec<crate::core::extensions::hooks::AgentHook>,
    /// What `spec` passes as `TurnSpec::dispatcher`.
    pub(in crate::core::orchestration) dispatcher: bool,
    /// The variables from the CLI's Details page the agent was started with.
    pub(in crate::core::orchestration) user_env: Vec<(String, String)>,
}

impl Turn {
    pub(in crate::core::orchestration) fn commit_session(&mut self) {
        if !self.restoring {
            return;
        }
        self.history = None;
        let Some(session) = self.session_id.as_ref() else {
            return;
        };
        if self.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let forget = self
            .agent
            .capabilities()
            .resume_points
            .then(|| crate::core::chats::resume_point_key(&self.chat_id));
        let saved = self
            .core
            .store
            .change_metadata(&self.chat_id, forget.as_slice(), |chat| {
                if chat.agent != self.agent || self.cancelled.load(Ordering::SeqCst) {
                    return Err("The chat changed during handoff".into());
                }
                chat.session_id = Some(session.clone());
                chat.context_pending = false;
                Ok(())
            });
        match saved {
            Ok(Some(())) => self.restoring = false,
            Ok(None) => log::warn!("Discarded session for deleted chat"),
            Err(e) => log::warn!(error:% = e; "failed to commit handoff: {{error}}"),
        }
    }

    pub(in crate::core::orchestration) fn publish(&self, event: ChatEvent) {
        self.publish_inner(event, false, false);
    }

    /// Publishes `event`, coalescing any unsaved streamed text/reasoning on `self.message_id` into
    /// the same store write when `event` persists that same message. Otherwise flushes `unsaved`
    /// first.
    pub(in crate::core::orchestration) fn publish_after_text(
        &self,
        unsaved: &mut Unsaved,
        event: ChatEvent,
    ) {
        if (unsaved.thinking || unsaved.text)
            && !crate::core::orchestration::output::stream::can_coalesce_unsaved(
                &event,
                &self.message_id,
            )
        {
            self.save_text(unsaved);
            self.publish_inner(event, false, false);
            return;
        }
        let thinking = std::mem::take(&mut unsaved.thinking);
        let text = std::mem::take(&mut unsaved.text);
        self.publish_inner(event, thinking, text);
    }

    fn publish_inner(&self, event: ChatEvent, thinking: bool, text: bool) {
        // Changes that waited for a call to cover them, which this finished one does.
        let covered = match &event {
            ChatEvent::ToolStarted { tool, .. } => {
                let reach = Reach::of(tool);
                self.attribution
                    .locked()
                    .tool_started(&tool.id, tool.started_at, reach);
                None
            }
            ChatEvent::ToolFinished {
                tool_id,
                message_id,
                ..
            } => {
                let paths = self.attribution.locked().tool_finished(tool_id);
                Some((message_id.clone(), paths))
            }
            // A background task writes until it ends, after its call has returned.
            ChatEvent::BackgroundTaskStarted { task, .. } => {
                let reach = Reach::Anything(task.description.clone());
                let id = background_id(&task.tool_id);
                self.attribution.locked().tool_started(&id, None, reach);
                None
            }
            ChatEvent::BackgroundTaskEnded { message_id, task } => {
                let id = background_id(&task.tool_id);
                let paths = self.attribution.locked().tool_finished(&id);
                Some((message_id.clone(), paths))
            }
            _ => None,
        };
        if thinking || text {
            crate::core::orchestration::output::stream::publish_coalesced(
                &self.core,
                &self.chat_id,
                event,
                &self.message_id,
                thinking,
                text,
            );
        } else {
            publish(&self.core, &self.chat_id, event);
        }
        if let Some((message_id, paths)) = covered {
            for path in paths {
                let touched = ChatEvent::FileTouched {
                    message_id: message_id.clone(),
                    path,
                };
                publish(&self.core, &self.chat_id, touched);
            }
        }
    }

    /// The handle the runner keeps on this turn, sharing its state, for the agent `pid`.
    pub(in crate::core::orchestration) fn running(&self, pid: u32) -> RunningTurn {
        RunningTurn {
            core: Arc::downgrade(&self.core),
            pid,
            cancelled: Arc::clone(&self.cancelled),
            cancel_gen: Arc::clone(&self.cancel_gen),
            active_message: Arc::clone(&self.active_message),
            live_session_id: Arc::clone(&self.live_session_id),
            interrupts: Arc::clone(&self.interrupts),
            exited: Arc::clone(&self.exited),
            scope: self.scope.clone(),
            agent: self.agent,
            stdin: Arc::clone(&self.stdin),
            pending: Arc::clone(&self.pending),
            native: Arc::clone(&self.native),
            steers: Arc::clone(&self.steers),
            queue: Arc::clone(&self.queue),
            controls: Arc::clone(&self.controls),
            idle: Arc::clone(&self.idle),
            alone: Arc::clone(&self.alone),
            compacting: Arc::clone(&self.compacting),
            cancelling: Arc::clone(&self.cancelling),
            mode: Arc::clone(&self.mode),
            launched_full_access: *self.mode.locked() == AccessMode::FullAccess,
            settings: Arc::clone(&self.settings),
            compact_window: Arc::clone(&self.compact_window),
            wake: self.wake.clone(),
            stale: Arc::clone(&self.stale),
            root: self.root.clone(),
            attribution: Arc::clone(&self.attribution),
            user_env: self.user_env.clone(),
        }
    }

    /// Starts a new assistant message for what the agent says after taking a steering
    /// message, so the answer follows that message instead of growing the reply above it.
    pub(in crate::core::orchestration) fn next_segment(&mut self, unsaved: &mut Unsaved) {
        self.save_text(unsaved);
        self.core
            .store
            .write_message_soon(&self.chat_id, &self.message_id);
        let message = assistant_message();
        self.message_id.clone_from(&message.id);
        self.active_message.locked().clone_from(&message.id);
        self.publish(ChatEvent::MessageStarted { message });
    }

    /// Closes stdin, which lets the agent exit, unless it still owes an answer to a
    /// steering message.
    pub(in crate::core::orchestration) fn close_unless_steered(&self) {
        close_stdin_unless_steered(&self.stdin, &self.steers);
    }

    pub(in crate::core::orchestration) fn spec(&self) -> TurnSpec<'_> {
        TurnSpec {
            agent: self.agent,
            root: crate::core::system::ssh::here(&self.root),
            host: crate::core::system::ssh::split(&self.root).map(|at| at.host),
            chat_id: &self.chat_id,
            session_id: self.session_id.as_deref(),
            model: self.model.as_deref(),
            vision_model: self.vision_model.as_ref(),
            text: &self.text,
            history: self.history.as_ref(),
            native_goal_objective: self.native_goal_objective.as_deref(),
            native_goal_paused: self.native_goal_paused,
            native_goal_question_resume: self.native_goal_question_resume.as_deref(),
            mode: *self.mode.locked(),
            effort: self.effort.as_deref(),
            compact_window: self.compact_window.load(Ordering::SeqCst),
            step_limit: self.step_limit,
            token_limit: self.token_limit,
            reply_idle_minutes: self.reply_idle_minutes,
            attachments: &self.attachments,
            images: &self.images,
            instructions: self.instructions.as_deref(),
            skills_dir: self.skills_dir.as_deref(),
            guarded: &self.guarded,
            agents: &self.agents,
            hooks: &self.hooks,
            dispatcher: self.dispatcher,
        }
    }
}

/// An empty assistant message the agent's output streams into.
pub(in crate::core::orchestration) fn assistant_message() -> Message {
    Message::new(Role::Assistant, String::new(), MessageStatus::Streaming)
}
