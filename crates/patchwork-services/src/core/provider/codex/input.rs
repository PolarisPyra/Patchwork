//! What Patchwork sends `codex app-server`: its arguments, and the JSON-RPC requests that start, steer and stop a turn.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::collections::HashMap;

use serde_json::{Value, json};

use crate::core::chats::AccessMode;
use crate::core::chats::Attachment;
use crate::core::chats::AttachmentKind;
use crate::core::provider::Parsed;
use crate::core::provider::prompt;
use crate::core::provider::TurnSpec;

use super::{configured_model, models};

/// `codex app-server` speaks JSON-RPC on stdio; `turn_input` starts the conversation.
///
/// Codex leaves out its `update_plan` tool unless asked, and that tool is what fills the plan above
/// the chat box. Its `request_user_input` tool, the question card, works only in plan mode unless
/// enabled.
pub fn turn_args() -> Vec<String> {
    [
        "app-server",
        "-c",
        "tools.update_plan.enabled=true",
        "-c",
        "features.default_mode_request_user_input=true",
    ]
    .map(String::from)
    .into()
}

/// A set compact window makes Codex compact once its context reaches it.
#[must_use]
pub fn compact_args(spec: &TurnSpec) -> Vec<String> {
    if spec.compact_window == 0 {
        return Vec::new();
    }
    vec![
        "-c".into(),
        format!("model_auto_compact_token_limit={}", spec.compact_window),
    ]
}

/// The custom agents as the `agents` table of a chat's config, so Codex's `spawn_agent` can start
/// them by name. A role's instructions and model live in a file of their own, which the role
/// points to. None when there are none.
///
/// They go in `thread/start` and `thread/resume`, which reach Codex on its input, rather than as
/// `-c` overrides: those go on the command line, which Windows refuses past 32,767 characters,
/// and every custom agent would add to it whether or not the chat uses one. An agent the chat is
/// set to or summons reaches Codex through the message, not this list.
fn agents_config(spec: &TurnSpec) -> Option<Value> {
    // Listing the models runs the CLI, which a turn with no custom agent has no use for.
    if spec.agents.is_empty() {
        return None;
    }
    let models = models();
    let mut roles = serde_json::Map::new();
    for agent in spec.agents {
        // JSON strings are TOML strings too.
        let mut role = format!("developer_instructions = {}\n", json!(agent.prompt.trim()));
        // Codex can't run another CLI's model, so the role takes the chat's.
        if let Some(model) = agent.model.as_deref().and_then(|m| {
            crate::core::extensions::agents::offered(
                m,
                models.iter().filter_map(|o| o.id.as_deref()),
            )
        }) {
            let _ = writeln!(role, "model = {}", json!(model));
        }
        match crate::core::extensions::agents::launch_file(
            "codex",
            spec.root,
            &format!("{}.toml", agent.name),
            &role,
        ) {
            Ok(file) => {
                roles.insert(
                    agent.name.clone(),
                    json!({"description": agent.about(), "config_file": file}),
                );
            }
            Err(e) => log::warn!(
                agent:% = agent.name, error:% = e;
                "failed to hand Codex the {{agent}} agent: {{error}}"
            ),
        }
    }
    (!roles.is_empty()).then(|| json!({"agents": roles}))
}

/// Request id of `chat/start` / `chat/resume`; its response carries the chat id.
pub(super) const CHAT_REQUEST: u64 = 2;

fn access_settings(mode: AccessMode) -> (&'static str, &'static str, &'static str, &'static str) {
    match mode {
        AccessMode::Supervised => ("untrusted", "user", "read-only", "readOnly"),
        AccessMode::AutoAcceptEdits => ("on-request", "user", "workspace-write", "workspaceWrite"),
        AccessMode::Auto => (
            "on-request",
            "auto_review",
            "workspace-write",
            "workspaceWrite",
        ),
        AccessMode::FullAccess => ("never", "user", "danger-full-access", "dangerFullAccess"),
    }
}

/// Parameters of `chat/start`, or of `chat/resume` when `resume` names the chat.
pub(super) fn chat_params(spec: &TurnSpec, resume: Option<&str>) -> Value {
    let (policy, reviewer, sandbox, _) = access_settings(spec.mode);
    let mut chat = json!({"cwd": spec.root, "approvalPolicy": policy,
        "approvalsReviewer": reviewer, "sandbox": sandbox});
    if let Some(m) = spec.model {
        chat["model"] = json!(m);
    }
    if let Some(text) = spec.instructions {
        chat["developerInstructions"] = json!(text);
    }
    if let Some(config) = agents_config(spec) {
        chat["config"] = config;
    }
    if let Some(id) = resume {
        chat["threadId"] = json!(id);
        chat["excludeTurns"] = json!(true);
    }
    chat
}

/// Handshake, then start or resume the chat. `turn/start` follows once the chat id is known.
#[must_use]
pub fn turn_input(spec: &TurnSpec) -> Vec<String> {
    let chat = chat_params(spec, spec.session_id);
    let method = match spec.session_id {
        Some(_) => "thread/resume",
        None => "thread/start",
    };
    [
        json!({"id": 1, "method": "initialize", "params": {
            "clientInfo": {"name": "patchwork", "title": "Patchwork", "version": crate::core::system::VERSION},
            // turn/start collaborationMode is part of Codex's experimental app-server API.
            "capabilities": {"experimentalApi": true}
        }}),
        json!({"method": "initialized"}),
        // Patchwork's skills folder joins Codex's own skill folders.
        json!({"id": SKILLS_REQUEST, "method": "skills/extraRoots/set", "params": {
            "extraRoots": spec.skills_dir.into_iter().collect::<Vec<_>>(),
        }}),
        if let Some(id) = spec.session_id.filter(|_| spec.native_goal_paused.is_some() || spec.native_goal_objective.is_some()) {
            json!({"id": GOAL_PRE_GET_REQUEST, "method": "thread/goal/get", "params": {"threadId": id}})
        } else if let Some(id) = spec.session_id.filter(|_| spec.native_goal_paused.is_none() && spec.native_goal_objective.is_none()) {
            json!({"id": GOAL_PRE_CLEAR_REQUEST, "method": "thread/goal/clear", "params": {"threadId": id}})
        } else {
            json!({"id": CHAT_REQUEST, "method": method, "params": chat})
        },
    ]
    .map(|v| v.to_string())
    .into()
}

/// Request id of `skills/extraRoots/set`. Its response, even an error from a Codex without the
/// method, does not end the turn.
pub(super) const SKILLS_REQUEST: u64 = 12;

/// Request id of `turn/start`.
pub(super) const TURN_REQUEST: u64 = CHAT_REQUEST + 1;

/// Request id of `chat/goal/clear`; its response needs nothing.
pub(super) const GOAL_CLEAR_REQUEST: u64 = 10;
pub(super) const GOAL_PRE_CLEAR_REQUEST: u64 = 17;
pub(super) const GOAL_PRE_GET_REQUEST: u64 = 18;
pub(super) const GOAL_PRE_PAUSE_REQUEST: u64 = 19;

/// What the conversation's first request does once the chat id is known: start the turn.
/// A resumed chat first drops any goal Codex kept from before Patchwork ran goals itself, so
/// it does not pursue one of its own beside Patchwork's.
pub(super) fn begin(spec: &TurnSpec, chat_id: &str, resolved_model: Option<&str>) -> Vec<Parsed> {
    if let Some(objective) = spec.native_goal_objective {
        return vec![Parsed::Send(goal_line(
            chat_id,
            crate::core::provider::GoalRequest::Activate(objective),
        ))];
    }
    let clear = spec.session_id.filter(|_| spec.native_goal_paused.is_none()).map(|_| {
        Parsed::Send(
            json!({"id": GOAL_CLEAR_REQUEST, "method": "thread/goal/clear", "params": {"threadId": chat_id}})
                .to_string(),
        )
    });
    // Codex compacts in a turn of its own, which it starts and reports like any other.
    let request = if spec.text.trim() == "/compact" && spec.attachments.is_empty() {
        json!({"id": TURN_REQUEST, "method": "thread/compact/start", "params": {"threadId": chat_id}})
            .to_string()
    } else {
        turn_start(spec, chat_id, &prompt(spec), resolved_model)
    };
    let carried = spec
        .native_goal_question_resume
        .filter(|_| spec.session_id.is_none())
        .map(|objective| Parsed::TemporaryGoalPause(objective.into()));
    let start = match clear {
        Some(clear) => Parsed::SendInOrder(vec![clear, Parsed::Send(request)]),
        None => Parsed::Send(request),
    };
    carried.into_iter().chain([start]).collect()
}

/// The approval policy, reviewer, and sandbox for each access mode.
fn turn_start(spec: &TurnSpec, chat_id: &str, text: &str, resolved_model: Option<&str>) -> String {
    let (policy, reviewer, _, sandbox) = access_settings(spec.mode);
    let mut params = json!({
        "threadId": chat_id,
        "cwd": spec.root,
        "input": if text.is_empty() { vec![] } else { input_items(text, spec.attachments, spec.skills_dir) },
        "approvalPolicy": policy,
        "approvalsReviewer": reviewer,
        "sandboxPolicy": {"type": sandbox},
    });
    if let Some(m) = spec.model {
        params["model"] = json!(m);
    }
    if let Some(e) = spec.effort {
        params["effort"] = json!(e);
    }
    // Each turn runs in Codex's default collaboration mode, so a session left in another mode
    // leaves it. The mode names its model; without a model to name, it is not sent.
    if let Some(model) = spec
        .model
        .map(String::from)
        .or_else(|| resolved_model.map(String::from))
        .or_else(configured_model)
    {
        params["collaborationMode"] = json!({"mode": "default", "settings": {
            "model": model,
            "reasoning_effort": spec.effort,
            "developer_instructions": null,
        }});
    }
    json!({"id": TURN_REQUEST, "method": "turn/start", "params": params}).to_string()
}

fn input_items(text: &str, attachments: &[Attachment], skills_dir: Option<&str>) -> Vec<Value> {
    let mut input = vec![json!({"type": "text", "text": text})];
    // A message that invokes a skill names it as "$name", which Codex takes with the skill.
    if let Some(dir) = skills_dir {
        let skills = crate::core::extensions::skills::list(std::path::Path::new(dir));
        if let Some(skill) = crate::core::extensions::skills::mentioned(text)
            .find_map(|name| skills.iter().find(|s| s.name == name))
        {
            input.push(json!({"type": "skill", "name": skill.name, "path": skill.path}));
        }
    }
    input.extend(
        attachments
            .iter()
            .filter(|a| a.kind == AttachmentKind::Image)
            .map(|a| json!({"type": "localImage", "path": a.path})),
    );
    input
}

/// Request id of `turn/steer`; its response is not a reason to end the turn.
pub(super) const STEER_REQUEST: u64 = 4;

pub(super) const GOAL_START_REQUEST: u64 = 15;

pub(super) const GOAL_CONTROL_REQUEST: u64 = 14;

pub(super) const GOAL_QUESTION_PAUSE_REQUEST: u64 = 16;

#[must_use]
pub fn goal_line(chat_id: &str, request: crate::core::provider::GoalRequest<'_>) -> String {
    use crate::core::provider::GoalRequest;
    let (id, method, params) = match request {
        GoalRequest::Activate(objective) => (
            GOAL_START_REQUEST,
            "thread/goal/set",
            json!({"threadId": chat_id, "objective": objective, "status": "active", "origin": "user"}),
        ),
        GoalRequest::Pause => (
            GOAL_CONTROL_REQUEST,
            "thread/goal/set",
            json!({"threadId": chat_id, "status": "paused", "origin": "user"}),
        ),
        GoalRequest::PauseForQuestion => (
            GOAL_QUESTION_PAUSE_REQUEST,
            "thread/goal/set",
            json!({"threadId": chat_id, "status": "paused", "origin": "automatic"}),
        ),
        GoalRequest::Clear => (
            GOAL_CONTROL_REQUEST,
            "thread/goal/clear",
            json!({"threadId": chat_id, "origin": "user"}),
        ),
    };
    json!({"id": id, "method": method, "params": params}).to_string()
}

/// `turn/steer` adds input to the turn that is running now, identified by its native id.
#[must_use]
pub fn steer_input(chat_id: &str, turn_id: &str, text: &str, attachments: &[Attachment]) -> String {
    json!({"id": STEER_REQUEST, "method": "turn/steer", "params": {
        "threadId": chat_id,
        "expectedTurnId": turn_id,
        "input": input_items(text, attachments, None),
    }})
    .to_string()
}

pub(super) const INTERRUPT_REQUEST: u64 = 13;

/// `turn/interrupt` stops the turn running now; Codex ends it with `turn/completed` and the
/// status `interrupted`.
#[must_use]
pub fn interrupt(chat_id: &str, turn_id: &str) -> String {
    json!({"id": INTERRUPT_REQUEST, "method": "turn/interrupt", "params": {
        "threadId": chat_id,
        "turnId": turn_id,
    }})
    .to_string()
}

/// A question's reply carries the answers by question id; declining it answers none.
#[must_use]
pub fn approval_reply(
    reply: &Value,
    allow: bool,
    answers: &HashMap<String, Vec<String>>,
) -> String {
    if reply["question"] == true {
        let answers: serde_json::Map<_, _> = answers
            .iter()
            .filter(|_| allow)
            .map(|(id, picks)| (id.clone(), json!({"answers": picks})))
            .collect();
        return json!({"id": reply["id"], "result": {"answers": answers}}).to_string();
    }
    let decision = if allow { "accept" } else { "decline" };
    json!({"id": reply["id"], "result": {"decision": decision}}).to_string()
}

#[cfg(test)]
mod access_tests {
    use super::{AccessMode, access_settings};

    #[test]
    fn resumed_thread_waits_for_goal_clear_before_starting() {
        let spec = crate::core::provider::TurnSpec {
            agent: crate::core::provider::AgentKind::Codex,
            root: "/repo",
            host: None,
            chat_id: "chat",
            session_id: Some("thread"),
            model: None,
            vision_model: None,
            text: "hello",
            native_goal_objective: None,
            native_goal_paused: None,
            native_goal_question_resume: None,
            mode: AccessMode::Supervised,
            effort: None,
            compact_window: 0,
            unlimited_steps: false,
            token_limit: 0,
            attachments: &[],
            images: &[],
            instructions: None,
            skills_dir: None,
            guarded: &[],
            agents: &[],
            hooks: &[],
            dispatcher: false,
        };
        let requests = super::turn_input(&spec);
        let initial: serde_json::Value = serde_json::from_str(&requests[3]).expect("valid request");
        assert_eq!(initial["method"], "thread/goal/clear");
        let response =
            serde_json::json!({"id": super::GOAL_PRE_CLEAR_REQUEST, "result": {"cleared": true}});
        let events = super::super::parse(&response, &spec, "message");
        let [super::Parsed::Send(resume)] = events.as_slice() else {
            panic!("expected thread resume after clear");
        };
        let resume: serde_json::Value = serde_json::from_str(resume).expect("valid request");
        assert_eq!(resume["method"], "thread/resume");
        let failed = serde_json::json!({"id": super::GOAL_PRE_CLEAR_REQUEST, "error": {"code": -32603, "message": "failed"}});
        assert!(matches!(
            super::super::parse(&failed, &spec, "message").as_slice(),
            [super::Parsed::Error(_), super::Parsed::Finished]
        ));
        let events = super::begin(&spec, "thread", None);
        let [super::Parsed::SendInOrder(lines)] = events.as_slice() else {
            panic!("expected ordered requests");
        };
        let [super::Parsed::Send(clear), super::Parsed::Send(start)] = lines.as_slice() else {
            panic!("expected clear followed by start");
        };
        let clear: serde_json::Value = serde_json::from_str(clear).expect("valid clear request");
        let start: serde_json::Value = serde_json::from_str(start).expect("valid turn request");
        assert_eq!(clear["method"], "thread/goal/clear");
        assert_eq!(start["method"], "turn/start");
        for response in [
            serde_json::json!({"id": super::GOAL_CLEAR_REQUEST, "result": {}}),
            serde_json::json!({"id": super::GOAL_CLEAR_REQUEST, "error": {"code": -32601, "message": "not found"}}),
        ] {
            assert!(matches!(
                super::super::parse(&response, &spec, "message").as_slice(),
                [super::Parsed::SendNext]
            ));
        }
        let failed = serde_json::json!({"id": super::GOAL_CLEAR_REQUEST, "error": {"code": -32603, "message": "failed"}});
        assert!(matches!(
            super::super::parse(&failed, &spec, "message").as_slice(),
            [super::Parsed::Error(_), super::Parsed::Finished]
        ));
    }

    fn goal_spec(text: &str) -> crate::core::provider::TurnSpec<'_> {
        crate::core::provider::TurnSpec {
            agent: crate::core::provider::AgentKind::Codex,
            root: "/repo",
            host: None,
            chat_id: "thread",
            session_id: None,
            model: None,
            vision_model: None,
            text,
            native_goal_objective: crate::core::provider::goal_argument(text),
            native_goal_paused: None,
            native_goal_question_resume: None,
            mode: AccessMode::Supervised,
            effort: None,
            compact_window: 0,
            unlimited_steps: false,
            token_limit: 0,
            attachments: &[],
            images: &[],
            instructions: None,
            skills_dir: None,
            guarded: &[],
            agents: &[],
            hooks: &[],
            dispatcher: false,
        }
    }

    #[test]
    fn native_goal_starts_with_goal_set_and_no_turn() {
        let spec = goal_spec("/goal ship it");
        let events = super::begin(&spec, "thread", None);
        let [super::Parsed::Send(line)] = events.as_slice() else {
            panic!("expected one goal request, without a turn start");
        };
        let request: serde_json::Value = serde_json::from_str(line).expect("valid request");
        assert_eq!(request["method"], "thread/goal/set");
        assert_eq!(request["params"]["threadId"], "thread");
        assert_eq!(request["params"]["objective"], "ship it");
        assert_eq!(request["params"]["status"], "active");
        assert_eq!(request["params"]["origin"], "user");
        assert_eq!(request["id"], super::GOAL_START_REQUEST);
    }

    #[test]
    fn new_thread_takes_over_an_active_goal_once_its_turn_starts() {
        let mut spec = goal_spec("carry on");
        spec.native_goal_paused = Some(false);
        spec.native_goal_question_resume = Some("ship it");
        let events = super::begin(&spec, "thread", None);
        let [
            super::Parsed::TemporaryGoalPause(objective),
            super::Parsed::Send(start),
        ] = events.as_slice()
        else {
            panic!("expected the goal to wait for the turn start");
        };
        assert_eq!(objective, "ship it");
        let start: serde_json::Value = serde_json::from_str(start).expect("valid turn request");
        assert_eq!(start["method"], "turn/start");
        spec.session_id = Some("thread");
        assert!(
            !super::begin(&spec, "thread", None)
                .iter()
                .any(|event| matches!(event, super::Parsed::TemporaryGoalPause(_)))
        );
    }

    #[test]
    fn native_goal_uses_objective_when_prompt_has_added_context() {
        let mut spec = goal_spec("context before the user's goal");
        spec.native_goal_objective = Some("ship it");
        let events = super::begin(&spec, "thread", None);
        let [super::Parsed::Send(line)] = events.as_slice() else {
            panic!("expected a goal request");
        };
        let request: serde_json::Value = serde_json::from_str(line).expect("valid request");
        assert_eq!(request["method"], "thread/goal/set");
        assert_eq!(request["params"]["objective"], "ship it");
    }

    #[test]
    fn setting_a_goal_on_a_resumed_thread_checks_existing_goal_first() {
        let mut spec = goal_spec("/goal ship it");
        spec.session_id = Some("thread");
        let requests = super::turn_input(&spec);
        let request: serde_json::Value = serde_json::from_str(&requests[3]).expect("valid request");
        assert_eq!(request["method"], "thread/goal/get");
        let response = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "active"}}});
        let events = super::super::parse(&response, &spec, "message");
        let [super::Parsed::Send(pause)] = events.as_slice() else {
            panic!("expected pause before resume")
        };
        let pause: serde_json::Value = serde_json::from_str(pause).expect("valid request");
        assert_eq!(pause["method"], "thread/goal/set");
        assert_eq!(pause["params"]["status"], "paused");
    }

    #[test]
    fn resumed_message_keeps_an_existing_native_goal() {
        let mut spec = goal_spec("answer");
        spec.session_id = Some("thread");
        spec.native_goal_paused = Some(false);
        let requests = super::turn_input(&spec);
        let get: serde_json::Value = serde_json::from_str(&requests[3]).expect("valid request");
        assert_eq!(get["method"], "thread/goal/get");
        let events = super::begin(&spec, "thread", None);
        let [super::Parsed::Send(line)] = events.as_slice() else {
            panic!("expected a turn request");
        };
        let request: serde_json::Value = serde_json::from_str(line).expect("valid request");
        assert_eq!(request["method"], "turn/start");
    }

    #[test]
    fn resumed_active_goal_observes_remote_usage_limit() {
        let mut spec = goal_spec("answer");
        spec.session_id = Some("thread");
        spec.native_goal_paused = Some(false);
        let response = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "usageLimited", "objective": "ship it"}}});
        let events = super::super::parse(&response, &spec, "message");
        assert!(
            matches!(events.as_slice(), [super::Parsed::NativeGoal {status, ..}, super::Parsed::Send(_)] if status == "usageLimited")
        );
    }

    #[test]
    fn question_answer_resumes_only_the_matching_paused_goal() {
        let mut spec = goal_spec("answer");
        spec.session_id = Some("thread");
        spec.native_goal_paused = Some(false);
        spec.native_goal_question_resume = Some("ship it");
        let response = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "paused", "objective": "ship it"}}});
        let events = super::super::parse(&response, &spec, "message");
        assert!(
            matches!(events.as_slice(), [super::Parsed::TemporaryGoalPause(objective), super::Parsed::Send(_)] if objective == "ship it")
        );
        spec.native_goal_question_resume = Some("another goal");
        let events = super::super::parse(&response, &spec, "message");
        assert!(
            matches!(events.as_slice(), [super::Parsed::NativeGoal { status, .. }, super::Parsed::Send(_)] if status == "paused")
        );
        spec.native_goal_question_resume = Some("ship it");
        let limited = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "usageLimited", "objective": "ship it"}}});
        let events = super::super::parse(&limited, &spec, "message");
        assert!(
            matches!(events.as_slice(), [super::Parsed::NativeGoal { status, .. }, super::Parsed::Send(_)] if status == "usageLimited")
        );
    }

    #[test]
    fn resumed_active_goal_waits_until_user_turn_starts() {
        let mut spec = goal_spec("answer");
        spec.session_id = Some("thread");
        spec.native_goal_paused = Some(false);
        let response = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "active", "objective": "ship it"}}});
        let events = super::super::parse(&response, &spec, "message");
        let [
            super::Parsed::TemporaryGoalPause(objective),
            super::Parsed::Send(pause),
        ] = events.as_slice()
        else {
            panic!("expected temporary pause")
        };
        assert_eq!(objective, "ship it");
        let pause: serde_json::Value = serde_json::from_str(pause).expect("valid request");
        assert_eq!(pause["params"]["status"], "paused");
        let started =
            serde_json::json!({"id": super::TURN_REQUEST, "result": {"turn": {"id": "turn"}}});
        assert!(matches!(
            super::super::parse(&started, &spec, "message").as_slice(),
            [super::Parsed::ResumeTemporaryGoal]
        ));
        let failed = serde_json::json!({"id": super::TURN_REQUEST, "error": {"code": -32603, "message": "failed"}});
        assert!(matches!(
            super::super::parse(&failed, &spec, "message").as_slice(),
            [super::Parsed::Error(_), super::Parsed::Finished]
        ));
    }

    #[test]
    fn paused_goal_is_reconciled_before_thread_resume() {
        let mut spec = goal_spec("answer");
        spec.session_id = Some("thread");
        spec.native_goal_paused = Some(true);
        let requests = super::turn_input(&spec);
        let get: serde_json::Value = serde_json::from_str(&requests[3]).expect("valid request");
        assert_eq!(get["method"], "thread/goal/get");
        let response = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "active"}}});
        let events = super::super::parse(&response, &spec, "message");
        let [super::Parsed::Send(pause)] = events.as_slice() else {
            panic!("expected pause")
        };
        let pause: serde_json::Value = serde_json::from_str(pause).expect("valid request");
        assert_eq!(pause["method"], "thread/goal/set");
        assert_eq!(pause["params"]["status"], "paused");
        let response = serde_json::json!({"id": super::GOAL_PRE_PAUSE_REQUEST, "result": {}});
        let events = super::super::parse(&response, &spec, "message");
        let [super::Parsed::Send(resume)] = events.as_slice() else {
            panic!("expected resume")
        };
        let resume: serde_json::Value = serde_json::from_str(resume).expect("valid request");
        assert_eq!(resume["method"], "thread/resume");
    }

    #[test]
    fn paused_goal_resume_handles_missing_goal_and_errors() {
        let mut spec = goal_spec("answer");
        spec.session_id = Some("thread");
        spec.native_goal_paused = Some(true);
        let completed = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": "complete", "objective": "ship it"}}});
        assert!(
            matches!(super::super::parse(&completed, &spec, "message").as_slice(), [super::Parsed::NativeGoal {status, ..}, super::Parsed::Send(_)] if status == "complete")
        );
        let missing =
            serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": null}});
        let events = super::super::parse(&missing, &spec, "message");
        let [super::Parsed::Send(resume)] = events.as_slice() else {
            panic!("expected resume when no native goal exists");
        };
        let resume: serde_json::Value = serde_json::from_str(resume).expect("valid request");
        assert_eq!(resume["method"], "thread/resume");
        for id in [super::GOAL_PRE_GET_REQUEST, super::GOAL_PRE_PAUSE_REQUEST] {
            let failed =
                serde_json::json!({"id": id, "error": {"code": -32603, "message": "failed"}});
            assert!(matches!(
                super::super::parse(&failed, &spec, "message").as_slice(),
                [super::Parsed::Error(_), super::Parsed::Finished]
            ));
        }
        for result in [
            serde_json::json!({}),
            serde_json::json!({"goal": {"status": "unknown"}}),
        ] {
            let response = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": result});
            assert!(matches!(
                super::super::parse(&response, &spec, "message").as_slice(),
                [super::Parsed::Error(_), super::Parsed::Finished]
            ));
        }
        for status in [
            "paused",
            "complete",
            "blocked",
            "usageLimited",
            "budgetLimited",
        ] {
            let result = serde_json::json!({"id": super::GOAL_PRE_GET_REQUEST, "result": {"goal": {"status": status}}});
            let events = super::super::parse(&result, &spec, "message");
            let [super::Parsed::Send(resume)] = events.as_slice() else {
                panic!("expected resume without overwriting remote status");
            };
            let resume: serde_json::Value = serde_json::from_str(resume).expect("valid request");
            assert_eq!(resume["method"], "thread/resume");
        }
    }

    #[test]
    fn native_goal_control_lines_and_answers() {
        use crate::core::provider::GoalRequest;
        let pause: serde_json::Value =
            serde_json::from_str(&super::goal_line("thread", GoalRequest::Pause))
                .expect("valid pause");
        assert_eq!(pause["method"], "thread/goal/set");
        assert_eq!(pause["params"]["status"], "paused");
        assert_eq!(pause["params"]["origin"], "user");
        let clear: serde_json::Value =
            serde_json::from_str(&super::goal_line("thread", GoalRequest::Clear))
                .expect("valid clear");
        assert_eq!(clear["method"], "thread/goal/clear");
        assert_eq!(clear["params"]["origin"], "user");
        let spec = goal_spec("hello");
        let failed_start = serde_json::json!({"id": super::GOAL_START_REQUEST, "error": {"code": -32603, "message": "no goal"}});
        assert!(matches!(
            super::super::parse(&failed_start, &spec, "message").as_slice(),
            [super::Parsed::Error(_), super::Parsed::Finished]
        ));
        let started = serde_json::json!({"id": super::GOAL_START_REQUEST, "result": {}});
        assert!(super::super::parse(&started, &spec, "message").is_empty());
        let control = serde_json::json!({"id": super::GOAL_CONTROL_REQUEST, "error": {"code": -32603, "message": "no"}});
        assert!(matches!(
            super::super::parse(&control, &spec, "message").as_slice(),
            [super::Parsed::Error(_), super::Parsed::Finished]
        ));
        let control_ok =
            serde_json::json!({"id": super::GOAL_QUESTION_PAUSE_REQUEST, "result": {}});
        assert!(matches!(
            super::super::parse(&control_ok, &spec, "message").as_slice(),
            [super::Parsed::GoalControlAcknowledged]
        ));
    }

    #[test]
    fn thread_and_turn_sandbox_modes_agree() {
        for mode in [
            AccessMode::Supervised,
            AccessMode::AutoAcceptEdits,
            AccessMode::Auto,
            AccessMode::FullAccess,
        ] {
            let (_, _, thread, turn) = access_settings(mode);
            assert!(matches!(
                (thread, turn),
                ("read-only", "readOnly")
                    | ("workspace-write", "workspaceWrite")
                    | ("danger-full-access", "dangerFullAccess")
            ));
        }
    }
}
