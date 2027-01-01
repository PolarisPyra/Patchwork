//! Names a chat after what its first message is about, with a one-off call to a small model,
//! which `ask` also makes for other short writing such as commit messages.

use crate::core::Error;
use crate::core::accounts::Account;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::provider;
use crate::core::provider::AgentKind;

/// A title call that has not answered by then is given up, and the chat keeps its first line.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The longest part of the message the model reads.
const MAX_MESSAGE_CHARS: usize = 8_000;

const SCHEMA: &str = r#"{"type":"object","properties":{"title":{"type":"string"}},"required":["title"],"additionalProperties":false}"#;

const PROMPT: &str = "Generate a title that will help the user recognize this coding chat weeks later.
Return JSON with the key title.

Before answering, silently reduce the request to:
- Subject: What system, feature, or problem is this really about?
- Outcome: What does the user ultimately want to understand or change?
- Incidental instructions: What only describes how the agent should do the work?

Title the subject and outcome. Discard incidental instructions.

Editorial rules:
- 3-8 words, fewer than 40 characters.
- Use a compact noun phrase or clear action phrase.
- When the message is mostly code, logs, or an error, name what the code does or what is failing.
- Capture the umbrella goal when the request lists several symptoms or steps.
- Models, subagents, tools, and output formats do not belong in the title unless they are themselves the topic.
- Do not claim the work is complete.
- Do not copy and truncate the user's message.
- Avoid quotes, labels, filler, and trailing punctuation.";

/// Who writes titles, from Settings → Tokens.
pub struct Writer {
    /// An API model that writes every title, tried before the chat's own provider.
    pub model: Option<String>,
    /// Only a local model writes titles, so a chat's first message never leaves for one.
    pub local_only: bool,
    /// The account the chat runs on, for the providers that keep accounts in Patchwork. None
    /// is the provider's own sign-in.
    pub account: Option<Account>,
}

/// Whether the API model `model`, or the default one, runs on a local provider.
pub(crate) fn runs_locally(model: Option<&str>) -> bool {
    model
        .map(String::from)
        .or_else(crate::core::provider::api::default_model)
        .and_then(|m| crate::core::provider::api::resolve(&m))
        .is_some_and(|(provider, _)| provider.local)
}

/// A title for a chat that starts with `message`: from the writer's model when it has one,
/// else from the provider the chat runs on: Claude, Codex, or its API provider with `model`.
/// Other agents fall back to Claude, else Codex. With `local_only`, only a local model is asked.
/// None when none answers.
pub fn generate(
    message: &str,
    agent: AgentKind,
    model: Option<&str>,
    writer: &Writer,
) -> Option<String> {
    let message: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
    let answer = ask(
        &Request {
            prompt: PROMPT,
            schema: SCHEMA,
            label: "User message",
            input: &message,
        },
        Some(agent),
        model,
        writer,
    )?;
    clean(answer["title"].as_str().or(answer.as_str())?)
}

/// A one-off question to a small model: instructions, the JSON schema of the answer, and the
/// text it is about.
pub(crate) struct Request<'a> {
    pub prompt: &'a str,
    pub schema: &'a str,
    /// Names `input` for the CLIs, which get the instructions and the input in one prompt.
    pub label: &'a str,
    pub input: &'a str,
}

/// The answer to `request` as the JSON object its schema describes, or a plain string when an API
/// model answers in plain text. Asked as a title is: the writer's model when it has one, else the
/// provider of `agent` with `model`, or Claude, else Codex, without an agent. With `local_only`,
/// only a local model is asked. None when none answers.
pub(crate) fn ask(
    request: &Request,
    agent: Option<AgentKind>,
    model: Option<&str>,
    writer: &Writer,
) -> Option<Value> {
    let tried = |model: &Model<'_>| {
        ask_model(request, model, TIMEOUT)
            .inspect_err(
                |error| log::warn!(error:% = error; "a one-off model call failed: {{error}}"),
            )
            .ok()
    };
    if let Some(writer_model) = writer.model.as_deref()
        && (!writer.local_only || runs_locally(Some(writer_model)))
        && let Some(answer) = tried(&Model::Api(Some(writer_model)))
    {
        return Some(answer);
    }
    let chat_is_local = agent == Some(AgentKind::Api) && runs_locally(model);
    if writer.local_only && !chat_is_local {
        return None;
    }
    let account = writer.account.as_ref();
    let claude = account.filter(|account| account.provider == AgentKind::Claude);
    let codex = account.filter(|account| account.provider == AgentKind::Codex);
    match agent {
        Some(AgentKind::Api) => tried(&Model::Api(model)),
        Some(AgentKind::Claude) => tried(&Model::Claude(claude)),
        Some(AgentKind::Codex) => tried(&Model::Codex(codex, model)),
        _ => tried(&Model::Claude(claude)).or_else(|| tried(&Model::Codex(None, None))),
    }
}

/// The one model a one-off call goes to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Model<'a> {
    /// An OpenAI-compatible endpoint with this model, or the default API model with None.
    Api(Option<&'a str>),
    /// Claude's small model on this account, or on Claude Code's own with None.
    Claude(Option<&'a Account>),
    /// Codex on this account (its own with None), with this model at low effort, or its default.
    Codex(Option<&'a Account>, Option<&'a str>),
}

/// The answer `model` gives to `request`, as [`ask`] returns it, within `timeout`.
///
/// # Errors
///
/// Returns why the model gave no answer: it could not be reached or started, it failed, it ran
/// past `timeout`, or its reply was not the answer asked for.
pub(crate) fn ask_model(
    request: &Request,
    model: &Model<'_>,
    timeout: Duration,
) -> Result<Value, String> {
    let prompt = || {
        format!(
            "{}\n\n{}:\n{}",
            request.prompt, request.label, request.input
        )
    };
    match *model {
        Model::Api(model) => from_api(request, model, timeout),
        Model::Claude(account) => {
            in_own_folder(|dir| from_claude(&prompt(), request.schema, dir, account, timeout))
        }
        Model::Codex(account, model) => {
            in_own_folder(|dir| from_codex(&prompt(), request.schema, dir, account, model, timeout))
        }
    }
}

/// What `call` returns, run in an empty folder of its own, so the model reads no project
/// instructions; the folder is removed after.
fn in_own_folder(
    call: impl FnOnce(&std::path::Path) -> Result<Value, String>,
) -> Result<Value, String> {
    let dir =
        std::env::temp_dir().join(format!("patchwork-title-{}", crate::core::system::new_id()));
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not make a folder for the call: {e}"))?;
    let answer = call(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    answer
}

/// The last 600 characters of what a failed call said, on one line.
fn said(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = text.chars().count();
    if count <= 600 {
        return text;
    }
    text.chars().skip(count - 600).collect()
}

/// Asks the chat's OpenAI-compatible endpoint, such as DeepSeek's, with the chat's model.
fn from_api(request: &Request, model: Option<&str>, timeout: Duration) -> Result<Value, String> {
    let connection = crate::core::provider::api::connection(model).map_err(|e| e.to_string())?;
    let base = connection["baseUrl"]
        .as_str()
        .ok_or("the API provider has no address")?
        .trim_end_matches('/');
    let body = json!({
        "model": connection["model"],
        "messages": [
            {"role": "system", "content": request.prompt},
            {"role": "user", "content": request.input},
        ],
        "stream": false,
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent
        .post(format!("{base}/chat/completions"))
        .header("Content-Type", "application/json");
    if let Some(key) = connection["apiKey"].as_str() {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }
    for (name, value) in connection["headers"].as_object().into_iter().flatten() {
        request = request.header(name, value.as_str().unwrap_or_default());
    }
    let mut response = request
        .send(body.to_string())
        .map_err(|e| format!("could not reach {base}: {e}"))?;
    let text = response.body_mut().read_to_string().unwrap_or_default();
    if !response.status().is_success() {
        return Err(format!(
            "{base} answered {}: {}",
            response.status(),
            said(&text)
        ));
    }
    let reply: Value = serde_json::from_str(&text).map_err(|error| {
        format!("{base} answered with something other than a chat reply: {error}")
    })?;
    let content = reply["choices"][0]["message"]["content"]
        .as_str()
        .map(str::trim)
        .filter(|content| !content.is_empty())
        .ok_or("the model's reply was empty")?;
    // The JSON asked for, maybe in a code fence; a model that answers in plain text is taken
    // at its word.
    let unfenced = content
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    match serde_json::from_str::<Value>(unfenced) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Ok(Value::String(content.to_string())),
    }
}

fn from_claude(
    prompt: &str,
    schema: &str,
    dir: &std::path::Path,
    account: Option<&Account>,
    timeout: Duration,
) -> Result<Value, String> {
    let args = [
        "-p",
        prompt,
        "--output-format",
        "json",
        "--json-schema",
        schema,
        "--model",
        "haiku",
        "--tools",
        "",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--permission-mode",
        "dontAsk",
    ];
    let out = provider::probe_claude(account, &args, dir, timeout).ok_or_else(|| {
        format!(
            "Claude Code could not be started, or gave no answer within {} s",
            timeout.as_secs()
        )
    })?;
    let value: Option<Value> = serde_json::from_str(&out.stdout).ok();
    let reported = value
        .as_ref()
        .filter(|v| v["is_error"].as_bool() == Some(true))
        .and_then(|v| v["result"].as_str());
    if !out.success || reported.is_some() {
        let cause = reported.map_or_else(|| said(&out.stderr), said);
        return Err(if cause.is_empty() {
            "Claude Code failed without saying why".to_string()
        } else {
            cause
        });
    }
    let mut value = value.ok_or("Claude Code's reply was not JSON")?;
    Some(value["structured_output"].take())
        .filter(Value::is_object)
        .ok_or_else(|| "Claude Code answered without the JSON asked for".to_string())
}

/// With the chat's model when it has one, at low effort, else Codex's default model.
fn from_codex(
    prompt: &str,
    schema_text: &str,
    dir: &std::path::Path,
    account: Option<&Account>,
    model: Option<&str>,
    timeout: Duration,
) -> Result<Value, String> {
    let schema = dir.join("schema.json");
    let answer = dir.join("answer.json");
    std::fs::write(&schema, schema_text)
        .map_err(|e| format!("could not write the answer's schema: {e}"))?;
    let folder = |path: &std::path::Path| {
        path.to_str()
            .map(String::from)
            .ok_or_else(|| "the temporary folder's path is not UTF-8".to_string())
    };
    let (schema, answer_path) = (folder(&schema)?, folder(&answer)?);
    let mut args = vec![
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "-c",
        "model_reasoning_effort=\"low\"",
        "--output-schema",
        &schema,
        "--output-last-message",
        &answer_path,
    ];
    if let Some(model) = model {
        args.extend(["-m", model]);
    }
    args.push(prompt);
    let out = provider::probe_account(AgentKind::Codex, account, &args, dir, timeout).ok_or_else(
        || {
            format!(
                "Codex could not be started, or gave no answer within {} s",
                timeout.as_secs()
            )
        },
    )?;
    if !out.success {
        let cause = said(&out.stderr);
        return Err(if cause.is_empty() {
            "Codex failed without saying why".to_string()
        } else {
            cause
        });
    }
    let text = std::fs::read_to_string(&answer)
        .map_err(|error| format!("Codex finished without writing an answer: {error}"))?;
    serde_json::from_str::<Value>(&text)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| "Codex answered without the JSON asked for".to_string())
}

/// One line without wrapping quotes or a trailing period, at most 120 characters.
fn clean(raw: &str) -> Option<String> {
    let line = raw.lines().next().unwrap_or("");
    let title = line
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '`'))
        .trim_end_matches('.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!title.is_empty()).then(|| title.chars().take(120).collect())
}

/// Trims a user-entered name; blank names are refused.
pub(crate) fn clean_name(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name can't be empty".into());
    }
    Ok(name.chars().take(120).collect())
}

/// `text` with its leading file and image attachment mentions removed.
///
/// The message without the attachments it opens with: `@name` mentions of files and images
/// written as Markdown, which the composer puts first. `is_file` says whether a bare `@name` is
/// a file; a word with a slash or a dot always is, as the composer writes paths. A path with
/// spaces is written `@<path>`, which always is one.
pub fn without_leading_attachments(text: &str, is_file: impl Fn(&str) -> bool) -> &str {
    let mut rest = text.trim_start();
    loop {
        let end = if rest.starts_with("![") {
            rest.find("](<")
                .and_then(|open| rest[open..].find(">)").map(|close| open + close + 2))
        } else if let Some(path) = rest.strip_prefix("@<") {
            path.split_once('>')
                .filter(|(path, _)| !path.contains(['<', '\n']))
                .map(|(path, _)| path.len() + 3)
        } else if rest.starts_with('@') {
            let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let word = &rest[1..token_end];
            (word.contains(['/', '.']) || is_file(word)).then_some(token_end)
        } else {
            None
        };
        match end {
            Some(end) => rest = rest[end..].trim_start(),
            None => return rest,
        }
    }
}

/// A chat title taken from the first meaningful line of `text`.
///
/// A chat title from the first line of a message that is not a code fence, without a
/// leading `/goal`. A line of only punctuation, such as the `{` pasted JSON opens with, is
/// passed over for the first line with a letter or digit.
pub fn title_from(text: &str) -> String {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("```"));
    let line = lines
        .clone()
        .find(|l| l.chars().any(char::is_alphanumeric))
        .or_else(|| lines.next())
        .unwrap_or("");
    let objective = provider::goal_argument(line).unwrap_or(line);
    let title = if objective.is_empty() {
        line
    } else {
        objective
    };
    title.chars().take(60).collect()
}
