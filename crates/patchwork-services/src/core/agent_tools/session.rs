//! The agent changing its own chat: model, effort and fast mode, chapters, drafts for the
//! composer, suggested tasks, handing work to a new chat, and a pull request's auto-merge.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use serde_json::{Value, json};

use super::{Cx, notice, required, row, spec, text};
use crate::core::chats::NewChat;
use crate::core::provider::AgentKind;
use crate::core::{Core, Error};

pub(super) const MODEL: &str = "set_session_model";
pub(super) const EFFORT: &str = "set_session_effort";
pub(super) const FAST: &str = "set_session_fast_mode";
pub(super) const CHAPTER: &str = "mark_chapter";
pub(super) const SPAWN: &str = "spawn_task";
pub(super) const DISMISS: &str = "dismiss_task";
pub(super) const DRAFT: &str = "send_to_draft";
pub(super) const SHOW_DRAFT: &str = "show_draft";
pub(super) const DISCARD: &str = "discard_drafts";
pub(super) const TRY: &str = "try_drafts";
pub(super) const AUTO_MERGE: &str = "set_auto_merge";
pub(super) const HANDOFF: &str = "handoff_thread";
pub(super) const HANDBACK: &str = "subagent_handback";

/// The known effort names accepted when a provider's model catalog is not loaded.
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            MODEL,
            "Switch this chat to another model, and optionally another agent, from the next turn on.",
            json!({
                "model": {"type": "string", "description": "The model id, such as claude-opus-5-5"},
                "agent": {"type": "string", "description": "claude, codex, opencode, qwen, kimi, auggie, antigravity or api; leave out to keep the agent"},
            }),
            &["model"],
        ),
        spec(
            EFFORT,
            "Set this chat's reasoning effort.",
            json!({
                "effort": {"type": "string", "enum": ["none", "minimal", "low", "medium", "high", "xhigh", "max", "default"]},
            }),
            &["effort"],
        ),
        spec(
            FAST,
            "Turn fast mode on or off for this chat's Claude turns.",
            json!({
                "enabled": {"type": "boolean"},
            }),
            &["enabled"],
        ),
        spec(
            CHAPTER,
            "Start a new chapter of this conversation, shown as a heading in the transcript, when the work moves on to a new part.",
            json!({
                "title": {"type": "string"},
                "summary": {"type": "string", "description": "One line on what the chapter covers"},
            }),
            &["title"],
        ),
        spec(
            SPAWN,
            "Suggest a task the person can start in its own chat with one click, for work outside this chat's scope that you noticed.",
            json!({
                "title": {"type": "string"},
                "prompt": {"type": "string", "description": "Everything the new chat needs, since it sees nothing of this one"},
            }),
            &["title", "prompt"],
        ),
        spec(
            DISMISS,
            "Take back a task suggested with spawn_task.",
            json!({
                "task_id": {"type": "string"},
            }),
            &["task_id"],
        ),
        spec(
            DRAFT,
            "Keep text as a draft the person can put in the composer with one click, such as a follow-up prompt or a reply to send elsewhere.",
            json!({
                "text": {"type": "string"},
                "label": {"type": "string"},
            }),
            &["text"],
        ),
        spec(
            SHOW_DRAFT,
            "Show a draft kept with send_to_draft, the newest when no id is given.",
            json!({
                "draft_id": {"type": "string"},
            }),
            &[],
        ),
        spec(DISCARD, "Discard this chat's drafts.", json!({}), &[]),
        spec(
            TRY,
            "Start each draft, or the ones named, as a prompt in a chat of its own in this project.",
            json!({
                "draft_ids": {"type": "array", "items": {"type": "string"}},
            }),
            &[],
        ),
        spec(
            AUTO_MERGE,
            "Turn GitHub auto-merge on or off for a pull request, through gh.",
            json!({
                "pr": {"type": "string", "description": "The pull request's number or address"},
                "enabled": {"type": "boolean"},
                "method": {"type": "string", "enum": ["squash", "merge", "rebase"]},
            }),
            &["pr"],
        ),
        spec(
            HANDOFF,
            "Hand the work on to a new chat in this project, with a summary of where it stands, when this chat's context is full or the work changes course.",
            json!({
                "summary": {"type": "string", "description": "A Markdown brief under 400 words, in these sections: ## Goal, ## Decisions (and why), ## Done (files changed, state), ## Dead ends (what failed; don't retry), ## Open issues, ## Next step, ## Key paths (exact paths, commands and names)"},
                "next": {"type": "string", "description": "What the new chat should do first"},
            }),
            &["summary"],
        ),
        spec(
            HANDBACK,
            "From a sub agent, send its findings back to the chat that started it, as a message there.",
            json!({
                "summary": {"type": "string"},
            }),
            &["summary"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        MODEL => set_model(cx, args),
        EFFORT => set_effort(cx, args),
        FAST => set_fast(cx, args),
        CHAPTER => chapter(args),
        SPAWN => spawn(cx, args),
        DISMISS => dismiss(cx, args),
        DRAFT => draft(cx, args),
        SHOW_DRAFT => show_draft(cx, args),
        DISCARD => discard(cx),
        TRY => try_drafts(cx, args),
        AUTO_MERGE => auto_merge(cx, args),
        HANDOFF => handoff(cx, args),
        HANDBACK => handback(cx, args),
        _ => return None,
    })
}

/// The `app_state` key of whether the chat `chat_id` runs in fast mode.
fn fast_key(chat_id: &str) -> String {
    format!("agent-tools:fast:{chat_id}")
}

/// Whether the chat `chat_id` asked for fast mode.
pub(super) fn fast_mode(core: &Core, chat_id: &str) -> bool {
    core.store.state(&fast_key(chat_id)).as_deref() == Some("on")
}

fn set_model(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let model = required(args, "model")?.to_string();
    let agent = match text(args, "agent") {
        "" => cx.chat.agent,
        name => serde_json::from_value::<AgentKind>(json!(name.to_lowercase()))
            .map_err(|e| format!("Patchwork has no agent {name}: {e}"))?,
    };
    cx.core
        .chats()
        .set_model(&cx.chat.id, agent, Some(model.clone()))?;
    Ok(
        ToolCard::new(CardKind::Session, format!("Model set to {model}"))
            .body("From the next turn on.")
            .to_json(),
    )
}

fn set_effort(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let effort = required(args, "effort")?.trim().to_lowercase();
    let chosen = if effort == "default" {
        None
    } else {
        let models = crate::core::provider::list_models(cx.chat.agent);
        let official = cx
            .chat
            .agent
            .model_efforts(cx.chat.model.as_deref(), Some(&models));
        if !official.is_empty() {
            if !official
                .iter()
                .any(|level| level.eq_ignore_ascii_case(&effort))
            {
                return Err(format!(
                    "{effort} is not supported by this model; use one of {}",
                    official.join(", ")
                )
                .into());
            }
            Some(effort.as_str())
        } else if EFFORTS.contains(&effort.as_str()) {
            Some(effort.as_str())
        } else {
            return Err(format!(
                "{effort} is not an effort; use one of {}",
                EFFORTS.join(", ")
            )
            .into());
        }
    };
    cx.core.chats().set_effort(&cx.chat.id, chosen)?;
    Ok(notice(
        CardKind::Session,
        format!("Effort set to {}", chosen.unwrap_or("the default")),
        "",
    ))
}

fn set_fast(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let on = args["enabled"]
        .as_bool()
        .ok_or("Give enabled as true or false")?;
    cx.core
        .store
        .set_state(&fast_key(&cx.chat.id), if on { "on" } else { "" })?;
    let body = if cx.chat.agent == AgentKind::Claude {
        "From the next turn on."
    } else {
        "Only Claude has a fast mode; it applies if this chat moves to Claude."
    };
    Ok(notice(
        CardKind::Session,
        format!("Fast mode {}", if on { "on" } else { "off" }),
        body,
    ))
}

fn chapter(args: &Value) -> Result<String, Error> {
    Ok(notice(
        CardKind::Chapter,
        required(args, "title")?,
        text(args, "summary"),
    ))
}

/// The id of a new item in one of the chat's lists.
fn new_id() -> String {
    crate::core::system::new_id().chars().take(8).collect()
}

fn spawn(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let title = required(args, "title")?.to_string();
    let prompt = required(args, "prompt")?.to_string();
    let id = new_id();
    let mut tasks = cx.list_state("tasks");
    tasks.push(json!({"id": id, "title": title, "prompt": prompt}));
    cx.set_list_state("tasks", &tasks)?;
    Ok(ToolCard::new(CardKind::Task, title)
        .body(prompt.clone())
        .action(CardAction::StartChat {
            label: "Start task".into(),
            prompt,
        })
        .action(CardAction::RunTool {
            label: "Dismiss".into(),
            tool: DISMISS.into(),
            args: json!({"task_id": id}).to_string(),
        })
        .data(json!({"task_id": id}))
        .to_json())
}

fn dismiss(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let id = required(args, "task_id")?;
    let mut tasks = cx.list_state("tasks");
    let before = tasks.len();
    let title = tasks
        .iter()
        .find(|t| t["id"] == id)
        .and_then(|t| t["title"].as_str())
        .unwrap_or_default()
        .to_string();
    tasks.retain(|t| t["id"] != id);
    if tasks.len() == before {
        return Err(format!("No suggested task has the id {id}").into());
    }
    cx.set_list_state("tasks", &tasks)?;
    Ok(notice(CardKind::Task, format!("Dismissed {title}"), ""))
}

/// The card of the draft `draft`.
fn draft_card(draft: &Value) -> ToolCard {
    let text = draft["text"].as_str().unwrap_or_default().to_string();
    let label = draft["label"]
        .as_str()
        .filter(|l| !l.is_empty())
        .unwrap_or("Draft");
    ToolCard::new(CardKind::Draft, label)
        .body(text.clone())
        .action(CardAction::UseDraft {
            label: "Use draft".into(),
            text: text.clone(),
        })
        .action(CardAction::Copy {
            label: "Copy".into(),
            text,
        })
        .data(json!({"draft_id": draft["id"]}))
}

fn draft(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let draft =
        json!({"id": new_id(), "text": required(args, "text")?, "label": text(args, "label")});
    let mut drafts = cx.list_state("drafts");
    drafts.push(draft.clone());
    cx.set_list_state("drafts", &drafts)?;
    Ok(draft_card(&draft).to_json())
}

fn show_draft(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let drafts = cx.list_state("drafts");
    let id = text(args, "draft_id");
    let found = if id.is_empty() {
        drafts.last()
    } else {
        drafts.iter().find(|d| d["id"] == id)
    };
    let found = found.ok_or("This chat has no such draft")?;
    let mut card = draft_card(found);
    for other in drafts.iter().filter(|d| d["id"] != found["id"]) {
        card = card.row(row(
            other["label"]
                .as_str()
                .filter(|l| !l.is_empty())
                .unwrap_or("Draft"),
            other["id"].as_str().unwrap_or_default(),
        ));
    }
    Ok(card.to_json())
}

fn discard(cx: &Cx<'_>) -> Result<String, Error> {
    let count = cx.list_state("drafts").len();
    cx.set_list_state("drafts", &[])?;
    Ok(notice(
        CardKind::Draft,
        format!(
            "Discarded {count} draft{}",
            if count == 1 { "" } else { "s" }
        ),
        "",
    ))
}

/// Starts a chat in the caller's project on its agent and access, with `prompt` as its first
/// message, and returns the chat's id.
pub(super) fn start_chat(cx: &Cx<'_>, prompt: String) -> Result<String, Error> {
    let new = NewChat {
        id: None,
        project_id: cx.chat.project_id.clone(),
        agent: cx.chat.agent,
        model: cx.chat.model.clone(),
        access_mode: cx.chat.access_mode,
        effort: cx.chat.effort.clone(),
        compact_window: None,
        overrides_project: true,
    };
    let core: &Arc<Core> = cx.core;
    let caller = cx.chat.id.clone();
    let chat = core.chats().start(new, prompt, Vec::new(), |chat| {
        core.inherit_account(&caller, &chat.id)
    })?;
    Ok(chat.id)
}

/// A card row naming a chat a tool started; the card's button opens it.
pub(super) fn chat_row(label: &str) -> CardRow {
    row(label, "")
}

fn try_drafts(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let wanted: Vec<&str> = args["draft_ids"]
        .as_array()
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let drafts: Vec<Value> = cx
        .list_state("drafts")
        .into_iter()
        .filter(|d| wanted.is_empty() || wanted.iter().any(|w| d["id"] == *w))
        .collect();
    if drafts.is_empty() {
        return Err("There are no drafts to try; keep some with send_to_draft first".into());
    }
    let mut card = ToolCard::new(
        CardKind::Research,
        format!("Started {}", super::count(drafts.len(), "chat", "chats")),
    );
    let mut ids = Vec::new();
    for d in &drafts {
        let id = start_chat(cx, d["text"].as_str().unwrap_or_default().to_string())?;
        let label = d["label"]
            .as_str()
            .filter(|l| !l.is_empty())
            .unwrap_or("Draft");
        card = card.row(chat_row(label)).action(CardAction::OpenChat {
            label: format!("Open {label}"),
            chat_id: id.clone(),
        });
        ids.push(id);
    }
    Ok(card.data(json!({"chat_ids": ids})).to_json())
}

fn auto_merge(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let pr = required(args, "pr")?.trim_start_matches('#').to_string();
    let valid_pr = !pr.is_empty()
        && !pr.starts_with('-')
        && !pr.chars().any(|c| c.is_whitespace() || c.is_control())
        && (pr.bytes().all(|b| b.is_ascii_digit())
            || url::Url::parse(&pr).is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some()));
    if !valid_pr {
        return Err(format!("Pull request must be a number or https:// URL, not {pr}").into());
    }
    let on = args["enabled"].as_bool().unwrap_or(true);
    let method = match text(args, "method") {
        "merge" => "--merge",
        "rebase" => "--rebase",
        _ => "--squash",
    };
    let mut command = crate::platform::command("gh");
    command.current_dir(cx.workdir()).args(["pr", "merge", &pr]);
    if on {
        command.args(["--auto", method]);
    } else {
        command.arg("--disable-auto");
    }
    cx.confirm(
        if on {
            "Turn on auto-merge"
        } else {
            "Turn off auto-merge"
        },
        &format!("Pull request {pr}"),
    )?;
    let out = command
        .output()
        .map_err(|e| format!("Could not run gh, which this needs: {e}"))?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        return Err(format!("gh could not change auto-merge: {}", said.trim()).into());
    }
    Ok(notice(
        CardKind::Session,
        format!(
            "Auto-merge {} for pull request {pr}",
            if on { "on" } else { "off" }
        ),
        said.trim(),
    ))
}

fn handoff(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let summary = required(args, "summary")?;
    let next = text(args, "next");
    let prompt = format!(
        "This continues the chat \"{}\" (id {}). The summary below stands in for its transcript; \
         read_chat shows only that chat's latest messages, for a detail the summary does not \
         give. Where it stands:\n\n{summary}{}",
        cx.chat.title,
        cx.chat.id,
        if next.is_empty() {
            String::new()
        } else {
            format!("\n\nNext: {next}")
        },
    );
    let id = start_chat(cx, prompt)?;
    Ok(ToolCard::new(CardKind::Task, "Handed off to a new chat")
        .body(summary)
        .action(CardAction::OpenChat {
            label: "Open chat".into(),
            chat_id: id.clone(),
        })
        .data(json!({"chat_id": id}))
        .to_json())
}

fn handback(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let summary = required(args, "summary")?.to_string();
    let parent = cx
        .chat
        .parent
        .as_ref()
        .ok_or("Only a sub agent hands back; this chat has no parent")?
        .chat_id
        .clone();
    cx.core.chats().send(
        &parent,
        format!("A sub agent reports back:\n\n{summary}"),
        Vec::new(),
        true,
    )?;
    Ok(
        ToolCard::new(CardKind::Message, "Handed back to the parent chat")
            .body(summary)
            .action(CardAction::OpenChat {
                label: "Open parent".into(),
                chat_id: parent,
            })
            .to_json(),
    )
}
