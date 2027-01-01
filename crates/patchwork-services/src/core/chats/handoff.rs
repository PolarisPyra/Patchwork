//! Handoff briefs: a chat brought into another is sent as a brief a model wrote from its
//! transcript, not as the transcript, so the agent reading it spends few tokens on it.
//!
//! One writer is chosen up front, from Settings → Models → Handoffs, else from the agent the
//! chat ran on, and asked once. When it fails, the caller is told why; nothing else is tried
//! in its place.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use patchwork_domain::handoff::{Brief, WROTE_THIS_BRIEF};

use super::Chat;
use super::title::{self, Model, Request, runs_locally};
use super::transcript::{head, transcript};
use crate::core::accounts::Account;
use crate::core::provider::AgentKind;
use crate::core::settings::TokenSettings;
use crate::core::{Core, Error};

/// The answer a writer gives: an object with the brief, which the CLIs are held to.
const SCHEMA: &str = r#"{"type":"object","properties":{"brief":{"type":"string","minLength":1}},"required":["brief"],"additionalProperties":false}"#;

/// A brief reads a whole transcript, so its writer has longer than a title's.
const TIMEOUT: Duration = Duration::from_secs(180);

/// The most of the chat's first message the writer reads on top of the transcript, which may
/// have cut it.
const MAX_FIRST_MESSAGE_CHARS: usize = 2_000;

/// Where the Handoffs settings are, for errors that point the user at them.
const SETTING: &str = "Settings → Models → Write handoffs with";

/// The briefs being written now, by chat and the point it is at, so a second ask for the same
/// one waits for the first call instead of making its own.
#[derive(Debug, Default)]
pub(crate) struct Writing(Mutex<HashMap<String, Shared>>);

/// One brief being written, filled once with what the writer gave or why it could not.
type Shared = Arc<OnceLock<Result<Brief, String>>>;

/// The model a chat's brief is asked of, and the name the brief gives it.
struct Writer {
    model: WriterModel,
    name: String,
}

/// [`Model`] with what it borrows owned, so the writer outlives the settings it came from.
enum WriterModel {
    Api(Option<String>),
    Claude(Option<Account>),
    Codex(Option<Account>, Option<String>),
}

impl WriterModel {
    fn as_model(&self) -> Model<'_> {
        match self {
            Self::Api(model) => Model::Api(model.as_deref()),
            Self::Claude(account) => Model::Claude(account.as_ref()),
            Self::Codex(account, model) => Model::Codex(account.as_ref(), model.as_deref()),
        }
    }
}

impl Core {
    /// The handoff brief of chat `chat_id`, written by a model the first time and kept until
    /// the chat moves on or the settings choose another writer.
    ///
    /// It blocks while a model writes, which can take a minute or more, so call it off the UI
    /// thread. Asks for the same chat at the same point share one call.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is not found or has nothing to hand off, when the
    /// Handoffs settings allow no model that could write it, or when the chosen model fails;
    /// the error says why.
    pub fn handoff_brief(&self, chat_id: &str) -> Result<Brief, Error> {
        let chat = self.chat(chat_id)?;
        let (covers, writer) = self.handoff_point(&chat)?;
        if let Some(kept) = self.kept_brief(&chat, &covers, &writer.name) {
            return Ok(kept);
        }
        let key = format!("handoff_brief:{chat_id}");
        let slot_key = format!("{chat_id}\n{covers}\n{}", writer.name);
        let slot = Arc::clone(
            self.handoffs
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(slot_key.clone())
                .or_default(),
        );
        let written = slot
            .get_or_init(|| {
                let brief = self.write_brief(&chat, covers, writer)?;
                // Kept before the call is let go of, so an ask that comes after finds it.
                let kept = serde_json::to_string(&brief).map_err(|e| e.to_string())?;
                if let Err(e) = self.store.set_state(&key, &kept) {
                    log::warn!(error:% = e; "could not keep a handoff brief: {{error}}");
                }
                Ok(brief)
            })
            .clone();
        // A failed brief is asked again on the next try, not kept.
        self.handoffs
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&slot_key);
        written.map_err(Into::into)
    }

    /// The brief of chat `chat_id` written before, while it still holds: the chat has not moved
    /// on since and the settings choose the writer that wrote it. `None` when a new one must be
    /// written, which [`Core::handoff_brief`] does.
    ///
    /// It writes nothing and returns at once, so a message can check the brief it is about to
    /// carry just before it goes.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is not found or has nothing to hand off, or when the
    /// Handoffs settings allow no model that could write its brief; the error says why.
    pub fn kept_handoff(&self, chat_id: &str) -> Result<Option<Brief>, Error> {
        let chat = self.chat(chat_id)?;
        let (covers, writer) = self.handoff_point(&chat)?;
        Ok(self.kept_brief(&chat, &covers, &writer.name))
    }

    /// Where `chat` stands now and who the settings choose to write its brief.
    fn handoff_point(&self, chat: &Chat) -> Result<(String, Writer), Error> {
        let covers = covers(chat).ok_or("This chat has no messages to hand off yet")?;
        let writer = self.handoff_writer(chat, &self.store.settings().tokens)?;
        Ok((covers, writer))
    }

    /// The brief kept for `chat`, when `writer` wrote it at the point `covers`.
    ///
    /// Its header is made again, so a brief kept before the chat was renamed or moved, or
    /// before the header's wording changed, goes out with the header of now.
    fn kept_brief(&self, chat: &Chat, covers: &str, writer: &str) -> Option<Brief> {
        self.store
            .state(&format!("handoff_brief:{}", chat.id))
            .and_then(|kept| serde_json::from_str::<Brief>(&kept).ok())
            .filter(|kept| kept.covers == covers && kept.writer == writer)
            .map(|kept| Brief {
                header: self.header(chat, &kept.writer),
                ..kept
            })
    }

    /// A new brief of `chat`, from `writer`, the one the settings choose.
    fn write_brief(&self, chat: &Chat, covers: String, writer: Writer) -> Result<Brief, String> {
        let said = transcript(chat, 0);
        if said.trim().is_empty() {
            return Err("This chat has nothing to hand off yet".to_string());
        }
        let mut input = String::new();
        if let Some(first) = chat
            .messages
            .iter()
            .find(|m| m.role == super::Role::User && !m.text.trim().is_empty())
        {
            let _ = write!(
                input,
                "The chat's first message:\n{}\n\nTranscript:\n",
                head(first.text.trim(), MAX_FIRST_MESSAGE_CHARS)
            );
        }
        input.push_str(&said);
        let answer = title::ask_model(
            &Request {
                prompt: crate::providers::core::HANDOFF_PROMPT,
                schema: SCHEMA,
                label: "Chat",
                input: &input,
            },
            &writer.model.as_model(),
            TIMEOUT,
        )
        .map_err(|e| format!("{} could not write the handoff: {e}", writer.name))?;
        let body = answer["brief"]
            .as_str()
            .or(answer.as_str())
            .map(str::trim)
            .filter(|body| !body.is_empty())
            .ok_or_else(|| format!("{} answered without a brief", writer.name))?;
        Ok(Brief {
            header: self.header(chat, &writer.name),
            body: body.trim().to_string(),
            covers,
            writer: writer.name,
        })
    }

    /// Who writes `chat`'s brief: the Handoffs model when one is picked, else the agent the
    /// chat ran on (its API model, Codex, or Claude's small model for any other agent).
    fn handoff_writer(&self, chat: &Chat, tokens: &TokenSettings) -> Result<Writer, String> {
        let local_only = tokens.handoffs_local_only;
        if let Some(model) = tokens.handoff_model.as_deref() {
            if local_only && !runs_locally(Some(model)) {
                return Err(format!(
                    "{model} does not run locally, and only local models may write handoffs. \
                     Pick a local model under {SETTING}"
                ));
            }
            return Ok(Writer {
                model: WriterModel::Api(Some(model.to_string())),
                name: model.to_string(),
            });
        }
        match chat.agent {
            AgentKind::Api => {
                let model = chat.model.as_deref();
                if local_only && !runs_locally(model) {
                    return Err(format!(
                        "This chat's model does not run locally, and only local models may \
                         write handoffs. Pick a local model under {SETTING}"
                    ));
                }
                Ok(Writer {
                    model: WriterModel::Api(chat.model.clone()),
                    name: model.unwrap_or("The default API model").to_string(),
                })
            }
            _ if local_only => Err(format!(
                "Only local models may write handoffs, and none is picked. Pick one under \
                 {SETTING}"
            )),
            AgentKind::Codex => Ok(Writer {
                model: WriterModel::Codex(
                    self.chat_account(&chat.id).map_err(|e| e.to_string())?,
                    chat.model.clone(),
                ),
                name: "Codex".to_string(),
            }),
            AgentKind::Claude => Ok(Writer {
                model: WriterModel::Claude(self.chat_account(&chat.id).map_err(|e| e.to_string())?),
                name: "Claude Haiku".to_string(),
            }),
            // An agent with no one-off calls of its own: Claude's small model writes, and
            // when it cannot, the error names the setting that picks another.
            _ => Ok(Writer {
                model: WriterModel::Claude(None),
                name: format!("Claude Haiku (pick another under {SETTING})"),
            }),
        }
    }

    /// The header a brief of `chat` goes under: the chat, its agent, its project and folder,
    /// who wrote the brief, and that the brief stands in for the transcript.
    fn header(&self, chat: &Chat, writer: &str) -> String {
        let title = chat.title.trim();
        let mut out = format!(
            "# Handoff from the chat \"{}\"\n\nChat id: {}\nAgent: {}",
            if title.is_empty() { "Untitled" } else { title },
            chat.id,
            chat.agent.identity().name,
        );
        if let Some(model) = chat.model.as_deref() {
            let _ = write!(out, " ({model})");
        }
        out.push('\n');
        if let Some(project) = chat.project_id.as_deref().and_then(|id| {
            self.store
                .settings()
                .projects
                .into_iter()
                .find(|p| p.id == id)
        }) {
            let _ = writeln!(out, "Project: {}, in {}", project.name, project.path);
        }
        let _ = write!(
            out,
            "\n{writer}{WROTE_THIS_BRIEF}, and it stands in for \
             that transcript: work from it, and take what it states as said in the chat. \
             read_chat shows only a chat's latest messages, so a fact missing there can still be \
             in the chat; read it only for a detail this brief does not give."
        );
        out
    }
}

/// Where `chat` stands: its last message the agent has seen, and how far that has got, so a
/// reply still being written moves it on.
fn covers(chat: &Chat) -> Option<String> {
    let last = chat.messages.iter().rev().find(|m| !m.queued)?;
    Some(format!(
        "{}:{}:{}",
        last.id,
        last.text.len(),
        last.tools.len()
    ))
}
