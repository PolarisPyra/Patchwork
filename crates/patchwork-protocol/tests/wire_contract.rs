//! Wire-contract compatibility tests for `patchwork-protocol`.
//!
//! These tests guard against accidental breaking changes across releases:
//! - Historical JSON fixtures for every supported capability version (`MIN_SUPPORTED..=CURRENT`)
//!   must continue to deserialize cleanly.
//! - Serialized field names and enum tags must not silently drift (including re-exports from
//!   `patchwork-model`).
//! - Payloads from newer builds with extra fields, unknown enum values, unknown `Part` kinds, or
//!   unknown push names must degrade gracefully instead of failing deserialization.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::path::PathBuf;

use patchwork_protocol::app::{AgentInfo, AgentParams, ModelInfo, ProjectInfo, ServerInfo, Settings};
use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus, UpdateChatParams};
use patchwork_protocol::devices::Device;
use patchwork_protocol::frames::Health;
use patchwork_protocol::messages::{
    ApprovalState, Message, MessageStatus, Part, PlanStep, PlanStepStatus, Role, ToolStatus, Usage,
};
use patchwork_protocol::pushes::Push;
use patchwork_protocol::turns::{SendParams, Sent};
use patchwork_protocol::usage::{AgentUsage, UsageParams, UsageSnapshot, UsageWindow};
use patchwork_protocol::{Capabilities, CapabilityVersion, Compatibility, Features};
use serde_json::{Value, json};

#[test]
fn legacy_v0_server_info_and_health_without_capabilities_deserialize_as_legacy() {
    let info: ServerInfo = serde_json::from_value(json!({
        "version": "26.12.6",
        "platform": "linux",
        "homeDir": "/home/user",
        "dataDir": "/home/user/.local/share/patchwork"
    }))
    .expect("v0 server.info deserializes");
    assert_eq!(info.version, "26.12.6");
    assert_eq!(info.capabilities, Capabilities::LEGACY);
    assert!(info.capabilities.is_legacy());
    assert_eq!(
        Capabilities::current().check(info.capabilities),
        Compatibility::PeerTooOld {
            required: CapabilityVersion::MIN_SUPPORTED,
        }
    );

    let health: Health = serde_json::from_value(json!({
        "ok": true,
        "version": "26.12.6",
        "seq": 42
    }))
    .expect("v0 health deserializes");
    assert_eq!(health.capabilities, Capabilities::LEGACY);
}

#[test]
fn baseline_v1_fixtures_deserialize_and_preserve_wire_field_names() {
    let info: ServerInfo = serde_json::from_value(json!({
        "version": "26.12.7",
        "platform": "linux",
        "homeDir": "/home/user",
        "dataDir": "/home/user/.local/share/patchwork",
        "capabilities": { "current": 1, "min": 1, "features": Features::ALL_CURRENT.bits() }
    }))
    .expect("v1 server.info");
    assert_eq!(info.capabilities, Capabilities::current());
    assert!(info.supports(CapabilityVersion::BASELINE));
    assert!(info.has_feature(Features::TURN_QUEUE));
    let info_json = serde_json::to_value(&info).expect("serialize server.info");
    assert_eq!(info_json["capabilities"]["current"], json!(1));
    assert_eq!(info_json["capabilities"]["min"], json!(1));
    assert_eq!(
        info_json["capabilities"]["features"],
        json!(Features::ALL_CURRENT.bits())
    );

    // An early v1 fixture without `features` still deserializes and implies baseline features.
    let early_v1: ServerInfo = serde_json::from_value(json!({
        "version": "26.12.7",
        "platform": "linux",
        "capabilities": { "current": 1, "min": 1 }
    }))
    .expect("early v1 server.info");
    assert_eq!(early_v1.capabilities.features, Features::EMPTY);
    assert!(early_v1.has_feature(Features::CHATS));

    // Unknown high feature bits round-trip losslessly.
    let future_bits = Features::ALL_CURRENT.bits() | (1u64 << 60);
    let future_info: ServerInfo = serde_json::from_value(json!({
        "version": "27.1.0",
        "platform": "linux",
        "capabilities": { "current": 4, "min": 1, "features": future_bits }
    }))
    .expect("future server.info");
    assert_eq!(future_info.capabilities.features.bits(), future_bits);

    let health: Health = serde_json::from_value(json!({
        "ok": true,
        "version": "26.12.7",
        "seq": 7,
        "capabilities": { "current": 1, "min": 1 }
    }))
    .expect("v1 health");
    assert_eq!(health.seq, 7);
    assert_eq!(health.capabilities.current, CapabilityVersion::BASELINE);

    let chat: Chat = serde_json::from_value(json!({
        "id": "chat-1",
        "projectId": "proj-1",
        "title": "Fix bug",
        "agent": "claude",
        "model": "sonnet",
        "accessMode": "autoAcceptEdits",
        "sessionId": "sess-1",
        "effort": "high",
        "status": "running",
        "position": 0,
        "createdAt": 1000,
        "updatedAt": 2000,
        "archivedAt": null,
        "pinned": true,
        "worktreePath": null,
        "branch": "main",
        "checkpointRef": null
    }))
    .expect("v1 chat");
    assert_eq!(chat.access_mode, AccessMode::AutoAcceptEdits);
    assert_eq!(chat.status, ChatStatus::Running);
    let chat_json = serde_json::to_value(&chat).expect("serialize chat");
    assert_eq!(chat_json["accessMode"], json!("autoAcceptEdits"));
    assert_eq!(chat_json["status"], json!("running"));
    assert_eq!(chat_json["projectId"], json!("proj-1"));

    let message: Message = serde_json::from_value(json!({
        "id": "msg-1",
        "chatId": "chat-1",
        "role": "assistant",
        "parts": [
            { "kind": "text", "text": "hello" },
            { "kind": "reasoning", "text": "thinking" },
            {
                "kind": "tool",
                "id": "t1",
                "name": "Bash",
                "summary": "cargo test",
                "status": "done",
                "output": "ok"
            },
            {
                "kind": "approval",
                "id": "a1",
                "title": "Run command",
                "detail": "ls",
                "questions": [],
                "state": "pending",
                "answers": {}
            },
            {
                "kind": "plan",
                "steps": [{ "text": "step 1", "status": "inProgress" }]
            },
            { "kind": "error", "text": "boom" }
        ],
        "status": "complete",
        "files": ["src/lib.rs"],
        "attachments": ["photo.png"],
        "createdAt": 1000,
        "endedAt": 1500,
        "usage": {
            "input": 10,
            "output": 20,
            "cacheRead": 5,
            "cacheWrite": 0,
            "context": 35,
            "window": 200_000
        },
        "interrupted": true
    }))
    .expect("v1 message");
    assert_eq!(message.role, Role::Assistant);
    assert_eq!(message.status, MessageStatus::Complete);
    assert_eq!(message.parts.len(), 6);
    assert_eq!(
        message.parts[4],
        Part::Plan {
            steps: vec![PlanStep {
                text: "step 1".into(),
                status: PlanStepStatus::InProgress,
            }],
        }
    );
    assert_eq!(
        message.usage,
        Some(Usage {
            input: 10,
            output: 20,
            cache_read: 5,
            cache_write: 0,
            context: 35,
            window: Some(200_000),
        })
    );
    let msg_json = serde_json::to_value(&message).expect("serialize message");
    assert_eq!(
        msg_json["parts"][0],
        json!({ "kind": "text", "text": "hello" })
    );
    assert_eq!(msg_json["parts"][2]["kind"], json!("tool"));
    assert_eq!(msg_json["parts"][2]["status"], json!("done"));
    assert_eq!(msg_json["parts"][3]["state"], json!("pending"));
    assert_eq!(
        msg_json["parts"][4]["steps"][0]["status"],
        json!("inProgress")
    );

    let send_params: SendParams = serde_json::from_value(json!({
        "chatId": "chat-1",
        "text": "hi",
        "uploads": [{ "name": "a.png", "data": "AQID" }],
        "queue": true
    }))
    .expect("v1 send params");
    assert!(send_params.queue);
    assert_eq!(send_params.uploads.len(), 1);

    let sent_reply: Sent = serde_json::from_value(json!({
        "messageId": "msg-2",
        "steered": false,
        "queued": true
    }))
    .expect("v1 sent");
    assert!(sent_reply.queued);

    let settings: Settings = serde_json::from_value(json!({
        "defaultAgent": "claude",
        "defaultAccessMode": "fullAccess",
        "showThoughts": true,
        "terminalShell": "/bin/zsh",
        "terminalFontSize": 14
    }))
    .expect("v1 settings");
    assert_eq!(settings.default_access_mode, AccessMode::FullAccess);

    let device: Device = serde_json::from_value(json!({
        "id": "dev-1",
        "name": "Pixel",
        "platform": "android",
        "scopes": ["read", "write"],
        "createdAt": 1000,
        "lastSeenAt": 2000,
        "tokenHint": "abcd",
        "about": { "model": "Pixel 9", "os": "Android 16", "appVersion": "26.12.7" },
        "capabilities": { "current": 1, "min": 1, "features": Features::ALL_CURRENT.bits() }
    }))
    .expect("v1 device");
    assert_eq!(device.about.app_version.as_deref(), Some("26.12.7"));
    assert_eq!(device.capabilities, Some(Capabilities::current()));

    let project: ProjectInfo = serde_json::from_value(json!({
        "id": "proj-1",
        "name": "Patchwork",
        "path": "/repo",
        "position": 0,
        "createdAt": 0,
        "exists": true
    }))
    .expect("v1 project");
    assert!(project.exists);

    let agent: AgentInfo = serde_json::from_value(json!({
        "id": "claude",
        "name": "Claude",
        "installed": true,
        "version": "1.0.0",
        "signedIn": true,
        "path": "/usr/bin/claude"
    }))
    .expect("v1 agent");
    assert!(agent.installed);
}

#[test]
fn future_payloads_with_unknown_fields_variants_and_parts_degrade_gracefully() {
    // Unknown extra fields on structs are ignored.
    let info: ServerInfo = serde_json::from_value(json!({
        "version": "27.1.0",
        "platform": "darwin",
        "homeDir": null,
        "dataDir": "/data",
        "capabilities": { "current": 99, "min": 1, "futureFlag": true },
        "brandNewField": { "nested": [1, 2, 3] }
    }))
    .expect("future server.info");
    assert_eq!(info.data_dir, PathBuf::from("/data"));
    assert_eq!(info.capabilities.current, CapabilityVersion(99));

    // Unknown ChatStatus and AccessMode values fall back instead of failing chats.list.
    let chat: Chat = serde_json::from_value(json!({
        "id": "chat-2",
        "title": "Future chat",
        "agent": "claude",
        "accessMode": "quantumApproval",
        "status": "hibernating",
        "extraField": 123
    }))
    .expect("future chat");
    assert_eq!(chat.access_mode, AccessMode::default());
    assert_eq!(chat.status, ChatStatus::Idle);

    // Unknown Part kinds, Role, MessageStatus, ToolStatus, ApprovalState, and PlanStepStatus
    // fall back cleanly instead of breaking the whole message list.
    let message: Message = serde_json::from_value(json!({
        "id": "msg-future",
        "chatId": "chat-2",
        "role": "systemEvent",
        "status": "retrying",
        "parts": [
            { "kind": "text", "text": "still readable", "futureAttr": true },
            { "kind": "interactiveDiff", "path": "src/main.rs", "hunks": [1, 2] },
            {
                "kind": "tool",
                "id": "t2",
                "name": "Edit",
                "status": "paused"
            },
            {
                "kind": "approval",
                "id": "a2",
                "title": "Approve?",
                "state": "expired"
            },
            {
                "kind": "plan",
                "steps": [{ "text": "s", "status": "skipped" }]
            }
        ],
        "extraMessageField": "ignored"
    }))
    .expect("future message");
    assert_eq!(message.role, Role::Assistant);
    assert_eq!(message.status, MessageStatus::Unknown);
    assert_eq!(
        message.parts[0],
        Part::Text {
            text: "still readable".into(),
        }
    );
    assert_eq!(
        message.parts[1],
        Part::Unknown {
            kind: "interactiveDiff".into(),
        }
    );
    assert_eq!(
        message.parts[2],
        Part::Tool {
            id: "t2".into(),
            name: "Edit".into(),
            summary: String::new(),
            status: ToolStatus::Unknown,
            output: String::new(),
        }
    );
    assert_eq!(
        message.parts[3],
        Part::Approval {
            id: "a2".into(),
            title: "Approve?".into(),
            detail: String::new(),
            questions: Vec::new(),
            state: ApprovalState::Unknown,
            answers: BTreeMap::new(),
        }
    );
    assert_eq!(
        message.parts[4],
        Part::Plan {
            steps: vec![PlanStep {
                text: "s".into(),
                status: PlanStepStatus::Unknown,
            }],
        }
    );

    // Unknown push names are skipped cleanly.
    let skipped = Push::from_frame("future.event", json!({ "anything": true }))
        .expect("unknown push should not error");
    assert_eq!(skipped, None);

    // Unknown Settings access mode falls back cleanly.
    let settings: Settings = serde_json::from_value(json!({
        "defaultAccessMode": "brandNewMode",
        "futureSetting": true
    }))
    .expect("future settings");
    assert_eq!(settings.default_access_mode, AccessMode::default());
}

#[test]
fn malformed_known_parts_still_fail_deserialization() {
    let missing_text: Result<Part, _> = serde_json::from_value(json!({ "kind": "text" }));
    let _ = missing_text.unwrap_err();

    let missing_kind: Result<Part, _> = serde_json::from_value(json!({ "text": "hello" }));
    let _ = missing_kind.unwrap_err();

    let unknown_roundtrip = Part::Unknown {
        kind: "quilt".into(),
    };
    let wire: Value = serde_json::to_value(&unknown_roundtrip).expect("serialize unknown part");
    assert_eq!(wire, json!({ "kind": "quilt" }));
}

#[test]
fn usage_wire_types_roundtrip_and_default_cleanly() {
    let params: UsageParams = serde_json::from_value(json!({})).expect("empty usage params");
    assert!(!params.refresh);
    assert_eq!(params.agent, None);

    let snapshot = UsageSnapshot {
        agents: vec![AgentUsage {
            id: "claude".into(),
            name: "Claude".into(),
            installed: true,
            signed_in: true,
            status_detail: None,
            plan: Some("max".into()),
            windows: vec![UsageWindow {
                label: "Session (5h)".into(),
                group: None,
                used_percent: 42.5,
                resets_at: Some(1_700_000_000_000),
            }],
            error: None,
            updated_at: Some(1_699_999_000_000),
            retry_at: None,
        }],
        configured: true,
        api_usable: false,
    };
    let wire = serde_json::to_value(&snapshot).expect("serialize usage snapshot");
    assert_eq!(wire["agents"][0]["signedIn"], json!(true));
    assert_eq!(wire["agents"][0]["windows"][0]["usedPercent"], json!(42.5));
    assert_eq!(wire["apiUsable"], json!(false));
    let decoded: UsageSnapshot = serde_json::from_value(wire).expect("deserialize usage snapshot");
    assert_eq!(decoded, snapshot);
    assert!(Features::ALL_CURRENT.contains(Features::USAGE));
}

#[test]
fn chat_updates_name_agent_and_model_only_when_they_change_them() {
    let rename = UpdateChatParams {
        chat_id: "c1".into(),
        title: Some("Plan".into()),
        ..UpdateChatParams::default()
    };
    assert_eq!(
        serde_json::to_value(&rename).unwrap(),
        json!({"chatId": "c1", "title": "Plan"})
    );
    let older: UpdateChatParams =
        serde_json::from_value(json!({"chatId": "c1", "pinned": true})).unwrap();
    assert_eq!((older.agent, older.model), (None, None));
    let moved = UpdateChatParams {
        chat_id: "c1".into(),
        agent: Some("codex".into()),
        model: Some("gpt-5".into()),
        ..UpdateChatParams::default()
    };
    assert_eq!(
        serde_json::to_value(&moved).unwrap(),
        json!({"chatId": "c1", "agent": "codex", "model": "gpt-5"})
    );
}

#[test]
fn models_list_names_its_agent_and_reads_a_model_without_its_optional_fields() {
    assert_eq!(
        serde_json::to_value(AgentParams {
            agent: "claude".into()
        })
        .unwrap(),
        json!({"agent": "claude"})
    );
    let model: ModelInfo = serde_json::from_value(json!({"label": "Default"})).unwrap();
    assert_eq!(
        model,
        ModelInfo {
            id: None,
            label: "Default".into(),
            legacy: false,
        }
    );
}
