//! Grok Build behind the provider interface, run as `grok agent stdio`.

use std::collections::HashMap;

use serde_json::Value;

use crate::core::chats::{AccessMode, BackgroundTask, ToolCall};
use crate::core::permissions::Target;
use crate::core::provider::agent::{AgentProvider, Capabilities, Identity, asks_outside_workspace};
use crate::core::provider::cli_info::{CliPage, CliReading, InfoCommand, untagged_models};
use crate::core::provider::line_reader::LineReader;
use crate::core::provider::turn::prompt_text;
use crate::core::provider::{AgentKind, Parsed, Prompt, TurnSpec};

/// What Grok can do: ACP over stdio, with its calls, background tasks and context reported.
const GROK: Capabilities = Capabilities {
    lists_open_calls: true,
    ..super::super::antigravity::ACP
};

/// Grok Build, run as `grok agent --no-leader stdio`.
#[derive(Debug)]
pub(crate) struct Grok;

impl AgentProvider for Grok {
    fn kind(&self) -> AgentKind {
        AgentKind::Grok
    }

    fn identity(&self) -> Identity {
        AgentKind::Grok.identity()
    }

    fn capabilities(&self) -> Capabilities {
        GROK
    }

    fn locate(&self) -> Option<std::path::PathBuf> {
        crate::providers::grok::grok_bin()
    }

    fn sign_in(&self, status: &mut crate::core::provider::AgentStatus) {
        crate::providers::grok::probe::auth(status);
    }

    fn models(&self) -> (Option<String>, Vec<crate::core::provider::ModelOption>) {
        (
            crate::providers::grok::probe::configured_model(),
            crate::providers::grok::probe::models(),
        )
    }

    fn cli_page(&self) -> Option<CliPage> {
        Some(CliPage {
            name: "grok",
            commands: &[
                ("Doctor", "doctor", InfoCommand::Doctor),
                ("MCP servers", "mcp list", InfoCommand::McpList),
                ("Plugins", "plugin list", InfoCommand::PluginList),
            ],
            rows: None,
            filter: None,
            empty: "Nothing matches.",
            env: None,
        })
    }

    // Grok's Details page shows no flags or settings of its own.
    fn read_cli(&self) -> Result<CliReading, crate::core::Error> {
        crate::providers::grok::info().map(|info| CliReading {
            path: info.path,
            version: info.version,
            features: Vec::new(),
            models: untagged_models(info.models),
        })
    }

    fn run_cli_command(&self, command: InfoCommand) -> Result<String, crate::core::Error> {
        crate::providers::grok::cli_command(command)
    }

    fn turn_args(&self, spec: &TurnSpec) -> Vec<String> {
        super::turn_args(spec)
    }

    fn turn_env(&self, spec: &TurnSpec) -> Vec<(&'static str, String)> {
        super::turn_env(spec)
    }

    fn turn_input(&self, spec: &TurnSpec) -> Vec<String> {
        super::turn_input(spec)
    }

    fn parse(&self, value: &Value, spec: &TurnSpec, message_id: &str) -> Vec<Parsed> {
        super::parse(value, spec, message_id)
    }

    fn reader(&self) -> Box<dyn LineReader> {
        Box::new(GrokReader::default())
    }

    // A steer cancels the running prompt through `session/cancel`, and Patchwork sends the
    // message as the next prompt once Grok has stopped.
    fn steer_input(
        &self,
        _prompt: Prompt<'_>,
        session_id: Option<&str>,
        _turn_id: Option<&str>,
    ) -> Option<String> {
        Some(super::interrupt(session_id?))
    }

    fn resume_input(
        &self,
        prompt: Prompt<'_>,
        session_id: Option<&str>,
        _turn_id: Option<&str>,
    ) -> Option<String> {
        Some(super::prompt_input(
            session_id?,
            &crate::core::provider::acp::own_command(
                AgentKind::Grok,
                prompt_text(prompt.text, prompt.attachments),
            ),
            prompt.attachments,
            prompt.images,
        ))
    }

    fn interrupt(&self, session_id: Option<&str>, _turn_id: Option<&str>) -> Option<String> {
        Some(super::interrupt(session_id?))
    }

    fn approval_reply(
        &self,
        reply: &Value,
        allow: bool,
        answers: &HashMap<String, Vec<String>>,
    ) -> String {
        super::approval_reply(reply, allow, answers)
    }

    fn full_access_reply(&self, reply: &Value) -> Option<String> {
        // Questions and plan reviews always go to the person, whatever the access mode.
        if matches!(reply["kind"].as_str(), Some("question" | "plan")) {
            return None;
        }
        Some(super::approval_reply(reply, true, &HashMap::new()))
    }

    fn mode_asks(&self, spec: &TurnSpec, target: &Target) -> bool {
        if spec.mode == AccessMode::FullAccess {
            return false;
        }
        asks_outside_workspace(spec, target)
    }

    fn own_key_vars(&self) -> &'static [&'static str] {
        &["XAI_API_KEY"]
    }

    fn background_task(&self, tool: &ToolCall) -> Option<BackgroundTask> {
        super::dispatch::background_task(tool)
    }
}

/// Grok's running calls, so an update that leaves fields out keeps the earlier ones, and the
/// slash commands it last listed, so repeated identical lists are not announced again.
#[derive(Debug, Default)]
struct GrokReader {
    calls: super::super::antigravity::ToolCalls,
    commands: Option<Vec<crate::core::provider::ProviderSlashCommand>>,
}

impl LineReader for GrokReader {
    fn prepare(&mut self, value: &mut Value) {
        self.calls.merge(value);
    }

    fn after_parse(
        &mut self,
        _value: &Value,
        _session_id: &str,
        _message_id: &str,
        parsed: &mut Vec<Parsed>,
    ) {
        parsed.retain(|event| match event {
            Parsed::SlashCommands(commands) => {
                if self.commands.as_ref() == Some(commands) {
                    false
                } else {
                    self.commands = Some(commands.clone());
                    true
                }
            }
            _ => true,
        });
    }

    fn reports_context(&self, request_id: &str) -> bool {
        request_id.starts_with(super::CONTEXT_REQUEST)
    }
}
