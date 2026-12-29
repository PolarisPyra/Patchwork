//! What a turn that is running holds, and what one is asked to send.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde_json::Value;

use crate::core::orchestration::changes::attribution::SharedAttribution;
use crate::core::permissions::Target;
use crate::core::{Core, Error, provider};
use crate::core::provider::{AgentKind, Parsed, antigravity};
use crate::core::chats::{AccessMode, Attachment};
use crate::core::orchestration::turn::process::{AgentStdin, Interrupts, Stdin, write_to};
use crate::core::orchestration::messages::queue::{FollowUp, Queue, Steers};
use crate::core::orchestration::output::ingest::Wake;
use crate::core::orchestration::tasks::subagents::Controls;
use crate::core::orchestration::Runner;
use crate::core::system::Locked;

/// An approval waiting for the user.
pub(in crate::core::orchestration) struct PendingApproval {
    pub(in crate::core::orchestration) message_id: String,
    /// What `approval_reply` needs to answer it.
    pub(in crate::core::orchestration) reply: Value,
    /// What it asks to do, for the permission rules.
    pub(in crate::core::orchestration) target: Option<Target>,
    /// The folder the chat works in.
    pub(in crate::core::orchestration) root: String,
}

/// Pending approvals of one turn, by approval id.
pub(in crate::core::orchestration) type Pending = Arc<Mutex<HashMap<String, PendingApproval>>>;

/// The agent's id for the turn now running (Codex reports it once the turn starts).
pub(in crate::core::orchestration) type NativeTurn = Arc<Mutex<Option<String>>>;

pub(in crate::core::orchestration) struct RunningTurn {
    pub(in crate::core::orchestration) core: Weak<Core>,
    pub(in crate::core::orchestration) pid: u32,
    pub(in crate::core::orchestration) cancelled: Arc<AtomicBool>,
    pub(in crate::core::orchestration) cancel_gen: Arc<AtomicU64>,
    pub(in crate::core::orchestration) active_message: Arc<Mutex<String>>,
    pub(in crate::core::orchestration) live_session_id: Arc<Mutex<Option<String>>>,
    /// The interrupts Stop wrote to the agent, and whether it answered them.
    pub(in crate::core::orchestration) interrupts: Arc<Interrupts>,
    /// Set once the agent process has exited and been reaped.
    pub(in crate::core::orchestration) exited: Arc<AtomicBool>,
    /// The systemd scope the agent runs in, when scopes are on.
    pub(in crate::core::orchestration) scope: Option<String>,
    pub(in crate::core::orchestration) agent: AgentKind,
    pub(in crate::core::orchestration) stdin: Stdin,
    pub(in crate::core::orchestration) pending: Pending,
    pub(in crate::core::orchestration) native: NativeTurn,
    pub(in crate::core::orchestration) steers: Steers,
    pub(in crate::core::orchestration) queue: Queue,
    pub(in crate::core::orchestration) controls: Controls,
    /// The agent has finished its reply and stays up only for shell commands it left running;
    /// the chat counts as idle, and the next message starts a new reply in this process.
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
    /// The chat's access mode, shared with the turn so a change applies to the reply under way.
    pub(in crate::core::orchestration) mode: Arc<Mutex<AccessMode>>,
    /// Whether this agent process was launched in Full Access (which for Antigravity passes
    /// `--dangerously-skip-permissions` at startup and cannot be toggled in-process).
    pub(in crate::core::orchestration) launched_full_access: bool,
    pub(in crate::core::orchestration) settings: Settings,
    /// Live compact window (0 when off), updated when the user changes it mid-turn or while idle.
    pub(in crate::core::orchestration) compact_window: Arc<AtomicU64>,
    /// Starts the reply to a message the idle agent was sent, before the agent says anything.
    pub(in crate::core::orchestration) wake: Wake,
    /// The chat's settings changed while the agent was replying, so it is not used again once
    /// idle: the next message starts a new process with the settings as they are now.
    pub(in crate::core::orchestration) stale: Arc<AtomicBool>,
    /// The folder the agent works in.
    pub(in crate::core::orchestration) root: String,
    /// Shared with the project's watcher, which adds files to the reply as they change.
    pub(in crate::core::orchestration) attribution: SharedAttribution,
    /// The variables from the CLI's Details page the agent was started with.
    pub(in crate::core::orchestration) user_env: Vec<(String, String)>,
}

#[derive(Default)]
pub(in crate::core::orchestration) struct LiveSettings {
    pub(in crate::core::orchestration) model: Option<String>,
    pub(in crate::core::orchestration) effort: Option<String>,
    pub(in crate::core::orchestration) reported: Value,
    pub(in crate::core::orchestration) chain: VecDeque<Parsed>,
    pub(in crate::core::orchestration) pending_sets: HashMap<u64, (String, String)>,
}

pub(in crate::core::orchestration) type Settings = Arc<Mutex<LiveSettings>>;

impl LiveSettings {
    pub(in crate::core::orchestration) fn record_config_line(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let Some(id) = v["id"].as_u64() else {
            return;
        };
        let entry = match v["method"].as_str() {
            Some("session/set_mode") => v["params"]["modeId"]
                .as_str()
                .map(|val| ("mode".to_string(), val.to_string())),
            Some("session/set_model") => v["params"]["modelId"]
                .as_str()
                .map(|val| ("model".to_string(), val.to_string())),
            Some("session/set_config_option") => v["params"]["configId"]
                .as_str()
                .zip(v["params"]["value"].as_str())
                .map(|(k, val)| (k.to_string(), val.to_string())),
            _ => None,
        };
        if let Some(entry) = entry {
            self.pending_sets.insert(id, entry);
        }
    }

    pub(in crate::core::orchestration) fn apply_config_update(&mut self, config: Value) {
        let Some(mut incoming) = config.as_array().cloned() else {
            self.reported = config;
            return;
        };
        if let Some(prev) = self.reported.as_array() {
            for old in prev {
                if old[crate::providers::acp::LEGACY] != true {
                    continue;
                }
                let old_id = old["id"].as_str();
                let old_cat = old["category"].as_str();
                let replaced = incoming.iter().any(|opt| {
                    (old_id.is_some() && opt["id"].as_str() == old_id)
                        || (old_cat.is_some() && opt["category"].as_str() == old_cat)
                });
                if !replaced {
                    incoming.push(old.clone());
                }
            }
        }
        self.reported = Value::Array(incoming);
    }

    pub(in crate::core::orchestration) fn apply_pending_set(&mut self, id: u64) -> bool {
        let Some((key, value)) = self.pending_sets.remove(&id) else {
            return false;
        };
        let is_model = key == "model";
        if let Some(options) = self.reported.as_array_mut()
            && let Some(opt) = options.iter_mut().find(|opt| {
                opt["id"].as_str() == Some(key.as_str())
                    || opt["category"].as_str() == Some(key.as_str())
                    || (key == "thought_level"
                        && matches!(opt["id"].as_str(), Some("reasoning_effort" | "effort")))
            })
        {
            opt["currentValue"] = Value::String(value);
        }
        is_model
    }

    pub(in crate::core::orchestration) fn first_line(
        &mut self,
        agent: AgentKind,
        mode: AccessMode,
        session_id: Option<&str>,
        prompt: String,
    ) -> String {
        let Some(session_id) = session_id.filter(|_| agent.speaks_acp()) else {
            return prompt;
        };
        let wanted = antigravity::Wanted {
            agent,
            model: self.model.as_deref(),
            effort: self.effort.as_deref(),
            mode,
        };
        let config_lines = antigravity::configure(session_id, wanted, &self.reported);
        for line in &config_lines {
            self.record_config_line(line);
        }
        let mut lines = config_lines.into_iter();
        let Some(first) = lines.next() else {
            return prompt;
        };
        self.chain = lines.chain([prompt]).map(Parsed::Send).collect();
        first
    }
}

impl RunningTurn {
    pub(in crate::core::orchestration) fn resolved_session_id(
        &self,
        fallback: Option<&str>,
    ) -> Option<String> {
        self.live_session_id
            .locked()
            .clone()
            .or_else(|| fallback.map(str::to_owned))
    }

    pub(in crate::core::orchestration) fn cancel_acp_pending(
        &self,
        stdin: &mut Option<AgentStdin>,
    ) -> Vec<(String, String)> {
        if !self.agent.speaks_acp() {
            return Vec::new();
        }
        let drained: Vec<(String, String, Value)> = {
            let mut pending = self.pending.locked();
            let keys: Vec<String> = pending
                .iter()
                .filter(|(_, p)| p.reply.get("hook").is_none())
                .map(|(id, _)| id.clone())
                .collect();
            keys.into_iter()
                .filter_map(|id| pending.remove(&id).map(|p| (id, p.message_id, p.reply)))
                .collect()
        };
        let empty = HashMap::new();
        let mut expired = Vec::with_capacity(drained.len());
        for (approval_id, message_id, mut reply) in drained {
            reply["cancel"] = Value::Bool(true);
            let cancel_line = provider::approval_reply(self.agent, &reply, false, &empty);
            write_to(stdin, &cancel_line);
            expired.push((approval_id, message_id));
        }
        expired
    }

    pub(in crate::core::orchestration) fn resume_idle(
        &self,
        follow_up: FollowUp,
        session_id: Option<&str>,
        turn_id: Option<&str>,
        stdin: &mut Option<AgentStdin>,
    ) -> Result<(), Box<FollowUp>> {
        let resolved = self.resolved_session_id(session_id);
        let session_id = resolved.as_deref();
        let prompt = provider::Prompt {
            text: &follow_up.text,
            attachments: &follow_up.attachments,
            images: &follow_up.images,
        };
        let line = provider::resume_input(self.agent, prompt, session_id, turn_id).map(|line| {
            let line = if self.agent.speaks_acp()
                && let Some(at) = crate::core::system::ssh::split(&self.root)
            {
                match crate::core::system::ssh::mirrored(at.host, &line) {
                    Ok(mirrored) => mirrored,
                    Err(error) => {
                        log::warn!(error:% = error; "failed to mirror SSH attachments for ACP resume: {{error}}");
                        line
                    }
                }
            } else {
                line
            };
            let mode = *self.mode.locked();
            self.settings
                .locked()
                .first_line(self.agent, mode, session_id, line)
        });
        if self.stale.load(Ordering::SeqCst) || !line.is_some_and(|line| write_to(stdin, &line)) {
            return Err(Box::new(follow_up));
        }
        self.idle.store(false, Ordering::SeqCst);
        self.steers.locked().push_back(follow_up);
        self.wake.reply_due();
        Ok(())
    }
}

/// What a new turn sends to the agent, and the chat it belongs to.
#[derive(Debug)]
pub struct TurnRequest {
    pub chat_id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub images: Vec<provider::Image>,
    /// The turn carries on one the app's closing cut off, so no message of the user's starts it:
    /// the project was snapshotted before the turn it continues, and no prompt was submitted.
    pub resumes: bool,
}

/// A chat's claim on starting its turn, held until its agent is up or has failed to start.
pub(in crate::core::orchestration) struct Starting<'a> {
    runner: &'a Runner,
    chat_id: String,
}

impl<'a> Starting<'a> {
    pub(in crate::core::orchestration) fn claim(
        runner: &'a Runner,
        chat_id: &str,
    ) -> Result<Self, Error> {
        let claimed = runner.with_run(chat_id, |run| !std::mem::replace(&mut run.starting, true));
        if !claimed {
            return Err(STILL_STARTING.into());
        }
        Ok(Self {
            runner,
            chat_id: chat_id.to_string(),
        })
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.runner.with_run(&self.chat_id, |run| {
            run.starting = false;
            // A stop asked of a start that failed has nothing left to stop.
            run.stop_when_up = false;
            // A turn that ended while this one started left what it was handed for this one;
            // with no turn up after all, nothing is kept.
            run.forget_ended_turn();
        });
    }
}

/// Refuses a send to a chat whose turn is still starting, rather than starting a second agent.
pub(crate) const STILL_STARTING: &str =
    "This chat is still starting its turn; send again in a moment";
