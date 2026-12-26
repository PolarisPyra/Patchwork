//! Sub agents on another agent than the chat's: the chat's agent calls Patchwork's
//! `run_sub_agent` tool (see `crate::core::chats::delegate`), and the work runs as a turn in a chat of
//! the other agent's, whose last reply is the tool's result.

use crate::core::chats::{ChatExt};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::orchestration::Runner;
use super::wait::Unanswered;
use crate::core::orchestration::turn::start::Turn;
use crate::core::system::new_id;
use crate::core::provider::AgentKind;
use crate::core::chats::delegate::{self, Ask, RESULT};
use crate::core::chats::{
    AgentPick, Message, MessageStatus, SubAgent, Chat, ChatParent, ToolCall, sub_agent_of,
};
use crate::core::{Error, Core};

/// How often a call that has just arrived looks for its card in the caller's reply.
const LINK_POLL: Duration = Duration::from_millis(50);

/// How long a call waits for its card to show in the caller's reply. The CLI reports the call as
/// it makes it, so the two arrive together; past this the sub agent runs without a card.
const LINK_WAIT: Duration = Duration::from_secs(3);

/// The longest a sub agent runs. Under the 65 minutes a CLI waits on one of Patchwork's own
/// tools (`OWN_TIMEOUT_SECS`), so the caller hears that it ran out rather than a dropped call.
const MAX_RUN: Duration = Duration::from_secs(60 * 60);

/// A call to the tool as the caller's reply shows it, until the sub agent it starts takes it up.
pub(in crate::core::orchestration) struct Called {
    tool_id: String,
    /// The chat the call's card opens, which the sub agent is then made as.
    child_id: String,
    summary: String,
}

/// Makes a call to the tool a sub agent's card as it is first shown, opening a chat that the
/// sub agent is about to be made as.
pub(in crate::core::orchestration) fn mark_call(turn: &Turn, tool: &mut ToolCall) {
    if tool.parent.is_some() || !delegate::is_call(&tool.name, &tool.summary) {
        return;
    }
    let store = &turn.core.store;
    let Some((chat, _)) = store.chat_as_held(&turn.chat_id) else {
        return;
    };
    let Some(pick) = sub_agent_of(store, &chat) else {
        return;
    };
    let child_id = new_id();
    tool.subagent = Some(SubAgent {
        kind: format!("{:?}", pick.agent),
        description: delegate::shown(&tool.summary).to_string(),
        model: pick.model,
        prompt: None,
    });
    tool.child_chat_id = Some(child_id.clone());
    let call = Called {
        tool_id: tool.id.clone(),
        child_id,
        summary: tool.summary.clone(),
    };
    turn.core
        .runner
        .with_run(&turn.chat_id, |run| run.delegated.push(call));
}

/// The sub agent's own thread: read-only, and opened from the call that started it.
fn child_chat(parent: Chat, pick: AgentPick, ask: &Ask, call: Option<Called>) -> Chat {
    let (tool_id, id) = call.map_or_else(
        || (String::new(), new_id()),
        |call| (call.tool_id, call.child_id),
    );
    let title = if ask.description.is_empty() {
        "Sub agent".to_string()
    } else {
        ask.description.clone()
    };
    Chat {
        id,
        project_id: parent.project_id,
        model: pick.model,
        effort: pick.effort,
        background: parent.background,
        parent: Some(ChatParent {
            chat_id: parent.id,
            tool_id,
        }),
        ..Chat::new(title, pick.agent, parent.access_mode)
    }
}

/// The tool's result from the reply the sub agent's turn ended with.
fn result(reply: Message) -> Result<String, Error> {
    let text = reply.text.trim();
    match reply.status {
        MessageStatus::Complete if text.is_empty() => {
            Ok("The sub agent finished without a reply.".into())
        }
        MessageStatus::Complete => Ok(text.to_string()),
        MessageStatus::Error => Err(reply
            .error
            .unwrap_or_else(|| "The sub agent's turn failed".into())
            .into()),
        _ => Err("The sub agent was stopped before it finished".into()),
    }
}

impl Runner {
    /// Takes the card of a call that has just arrived: the one whose summary holds
    /// `description`, else the oldest waiting. None when none shows within `LINK_WAIT`.
    fn claim_call(
        &self,
        chat_id: &str,
        description: &str,
        stopped: &dyn Fn() -> bool,
    ) -> Option<Called> {
        let deadline = Instant::now() + LINK_WAIT;
        loop {
            let claimed = self.with_run(chat_id, |run| {
                let calls = &mut run.delegated;
                (!calls.is_empty()).then(|| {
                    let at = calls
                        .iter()
                        .position(|c| !description.is_empty() && c.summary.contains(description))
                        .unwrap_or(0);
                    calls.remove(at)
                })
            });
            if claimed.is_some() {
                return claimed;
            }
            if stopped() || Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(LINK_POLL);
        }
    }

    /// Runs a sub agent for the chat's agent on the agent its chat names for them, and waits
    /// for its answer: until its turn ends, the caller's turn ends or `stopped`, or `MAX_RUN`.
    ///
    /// # Errors
    ///
    /// Returns an error when the arguments give no prompt, the chat's sub agents run on its own
    /// agent, the sub agent cannot be started, or it ends without finishing its work.
    pub(crate) fn run_sub_agent(
        &self,
        core: &Arc<Core>,
        chat_id: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        let ask = match Ask::parse(args) {
            Ok(ask) => ask,
            Err(e) => {
                // Its card is taken all the same, or the next call would be shown as this one.
                self.claim_call(chat_id, "", stopped);
                return Err(e);
            }
        };
        let (parent, _) = core
            .store
            .chat_as_held(chat_id)
            .ok_or("This chat is no longer here")?;
        let pick = sub_agent_of(&core.store, &parent)
            .ok_or("This chat's sub agents run on its own agent; start one with your own tool")?;
        // Only Patchwork's own agent is offered the background, and the tool that ends it.
        let background = ask.background && parent.agent == AgentKind::Api;
        let stop = self.turn_stop_check(chat_id)?;
        let bg_stop = self.with_turn(chat_id, |turn| {
            let cancelled = Arc::clone(&turn.cancelled);
            let cancel_gen = Arc::clone(&turn.cancel_gen);
            let generation = cancel_gen.load(Ordering::SeqCst);
            (cancelled, cancel_gen, generation)
        });
        let gone = || stopped() || stop();
        let call = self.claim_call(chat_id, &ask.description, &gone);
        let chat = child_chat(parent, pick, &ask, call);
        let child_id = chat.id.clone();
        core.store.insert_chats(vec![chat.clone()])?;
        core.emit(ChatEventEnvelope {
            chat_id: child_id.clone(),
            event: ChatEvent::ChatCreated { chat },
        });
        let sent = core.send_message(child_id.clone(), ask.prompt, Vec::new(), false)?;
        if !background {
            return self.await_child(core, &child_id, &sent.id, &gone);
        }
        let core = Arc::clone(core);
        let child = child_id.clone();
        std::thread::spawn(move || {
            let gone = || {
                bg_stop
                    .as_ref()
                    .is_some_and(|(cancelled, cancel_gen, generation)| {
                        cancelled.load(Ordering::SeqCst)
                            || cancel_gen.load(Ordering::SeqCst) != *generation
                    })
            };
            let _ = core.runner.await_child(&core, &child, &sent.id, &gone);
        });
        Ok(format!(
            "Started sub agent {child_id}. Carry on with your own work, and call {RESULT} with this id for its answer."
        ))
    }

    /// Waits for the answer of a sub agent the chat's agent started in the background, while
    /// the caller's turn runs. The sub agent is left running when the caller stops waiting.
    ///
    /// # Errors
    ///
    /// Returns an error when the arguments name no sub agent of this chat, the caller's turn
    /// ends first, or the sub agent ends without finishing its work.
    pub(crate) fn sub_agent_result(
        &self,
        core: &Arc<Core>,
        chat_id: &str,
        args: &Value,
        stopped: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        let id = args["sub_agent_id"]
            .as_str()
            .map(str::trim)
            .unwrap_or_default();
        let child_id = core
            .store
            .with_chat_as_held(id, |t| {
                t.parent
                    .as_ref()
                    .is_some_and(|p| p.chat_id == chat_id)
                    .then(|| t.id.clone())
            })
            .flatten()
            .ok_or("No sub agent with that id in this chat")?;
        let stop = self.turn_stop_check(chat_id)?;
        let gone = || stopped() || stop();
        self.wait_for_reply(core, &child_id, None, &gone, MAX_RUN)
            .map_err(|why| {
                Error::from(match why {
                    Unanswered::Stopped => "Stopped waiting with this turn",
                    Unanswered::TimedOut => "The sub agent was still working after an hour",
                    Unanswered::NotStarted => "The sub agent did not start",
                })
            })
            .and_then(result)
    }

    pub(in crate::core::orchestration) fn turn_stop_check(
        &self,
        chat_id: &str,
    ) -> Result<Box<dyn Fn() -> bool + Send + Sync>, Error> {
        self.with_turn(chat_id, |turn| {
            let cancelled = Arc::clone(&turn.cancelled);
            let exited = Arc::clone(&turn.exited);
            let cancel_gen = Arc::clone(&turn.cancel_gen);
            let generation = cancel_gen.load(Ordering::SeqCst);
            Box::new(move || {
                cancelled.load(Ordering::SeqCst)
                    || exited.load(Ordering::SeqCst)
                    || cancel_gen.load(Ordering::SeqCst) != generation
            }) as Box<dyn Fn() -> bool + Send + Sync>
        })
        .ok_or_else(|| "This turn is no longer running".into())
    }

    /// Waits for the sub agent's turn in `child_id` to end and returns its answer to the message
    /// `sent_id`. The turn is stopped when `gone` or at `MAX_RUN`.
    fn await_child(
        &self,
        core: &Arc<Core>,
        child_id: &str,
        sent_id: &str,
        gone: &dyn Fn() -> bool,
    ) -> Result<String, Error> {
        let reply = self
            .wait_for_reply(core, child_id, Some(sent_id), gone, MAX_RUN)
            .map_err(|why| {
                if why != Unanswered::NotStarted {
                    core.stop_turn(child_id, false);
                }
                Error::from(match why {
                    Unanswered::Stopped => {
                        "The sub agent was stopped with the turn that started it"
                    }
                    Unanswered::TimedOut => {
                        "The sub agent ran for an hour without finishing, and was stopped"
                    }
                    Unanswered::NotStarted => "The sub agent did not start",
                })
            });
        // Its work is done, so the agent is not kept up for a message that will not come.
        self.retire_idle(child_id);
        reply.and_then(result)
    }
}
