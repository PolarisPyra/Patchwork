//! The environment variables Claude Code reads that its Details page offers.
//!
//! Patchwork sets `CLAUDE_CODE_ENTRYPOINT`, `CLAUDE_CODE_AUTO_COMPACT_WINDOW`,
//! `CLAUDE_CODE_ENABLE_TODO_TOOLS`, `ENABLE_CLAUDEAI_MCP_SERVERS` and `CLAUDE_ENV_FILE` itself,
//! so they are not offered. Code Mode needs more than its variable; see [`code_mode`].

// Rust guideline compliant 2026-10-09

use patchwork_provider_core::cli_info::EnvOption;

/// The variable that turns on Claude Code's Code Mode, where Claude writes JavaScript that calls
/// its tools.
pub const CODE_MODE: &str = "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE";

/// The entrypoint a Claude Code run without a terminal needs to allow Code Mode.
///
/// Claude Code 2.1.332 turns Code Mode off in a `-p` run unless `CLAUDE_CODE_ENTRYPOINT` is one
/// of its SDKs' (`sdk-cli`, `sdk-ts` or `sdk-py`). Patchwork drives the CLI over stream-json as
/// the SDKs do, so it names the CLI's own. Its own entrypoint, `patchwork`, is refused.
pub const CODE_MODE_ENTRYPOINT: &str = "sdk-cli";

/// Whether `vars`, the variables a Claude Code run is started with, turn on Code Mode.
///
/// The variable alone does not: a run without a terminal takes Code Mode only when the opt-in
/// also arrives through `--settings` and the entrypoint is [`CODE_MODE_ENTRYPOINT`]. Claude Code
/// reads `1`, `true`, `yes` and `on` as on, in any case, and so does this.
#[must_use]
pub fn code_mode(vars: &[(String, String)]) -> bool {
    vars.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case(CODE_MODE)
            && ["1", "true", "yes", "on"]
                .iter()
                .any(|on| value.trim().eq_ignore_ascii_case(on))
    })
}

/// Claude Code's variables, most asked for first.
pub const VARIABLES: &[EnvOption] = &[
    EnvOption {
        name: CODE_MODE,
        value: "1",
        detail: "Code Mode: Claude writes JavaScript that calls its tools (experimental)",
    },
    EnvOption {
        name: "MAX_THINKING_TOKENS",
        value: "31999",
        detail: "Token budget for extended thinking",
    },
    EnvOption {
        name: "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
        value: "32000",
        detail: "Most tokens one reply may write",
    },
    EnvOption {
        name: "CLAUDE_CODE_SUBAGENT_MODEL",
        value: "",
        detail: "Model the subagents run on",
    },
    EnvOption {
        name: "BASH_DEFAULT_TIMEOUT_MS",
        value: "120000",
        detail: "How long a Bash command runs before it times out",
    },
    EnvOption {
        name: "BASH_MAX_TIMEOUT_MS",
        value: "600000",
        detail: "Longest timeout Claude may give a Bash command",
    },
    EnvOption {
        name: "BASH_MAX_OUTPUT_LENGTH",
        value: "30000",
        detail: "Characters of Bash output kept before the middle is cut",
    },
    EnvOption {
        name: "MCP_TIMEOUT",
        value: "30000",
        detail: "How long an MCP server has to start, in ms",
    },
    EnvOption {
        name: "MCP_TOOL_TIMEOUT",
        value: "60000",
        detail: "How long an MCP tool call may run, in ms",
    },
    EnvOption {
        name: "MAX_MCP_OUTPUT_TOKENS",
        value: "25000",
        detail: "Most tokens an MCP tool's answer may take",
    },
    EnvOption {
        name: "DISABLE_PROMPT_CACHING",
        value: "1",
        detail: "Turns prompt caching off for every model",
    },
    EnvOption {
        name: "DISABLE_TELEMETRY",
        value: "1",
        detail: "Sends no usage telemetry",
    },
    EnvOption {
        name: "DISABLE_ERROR_REPORTING",
        value: "1",
        detail: "Sends no error reports",
    },
    EnvOption {
        name: "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
        value: "1",
        detail: "Turns off telemetry, error reports, updates and other non-essential calls",
    },
    EnvOption {
        name: "CLAUDE_CODE_USE_BEDROCK",
        value: "1",
        detail: "Runs on Amazon Bedrock",
    },
    EnvOption {
        name: "CLAUDE_CODE_USE_VERTEX",
        value: "1",
        detail: "Runs on Google Vertex AI",
    },
    EnvOption {
        name: "HTTPS_PROXY",
        value: "",
        detail: "Proxy for HTTPS requests",
    },
];

#[cfg(test)]
mod tests {
    use super::{CODE_MODE, code_mode};

    fn vars(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn code_mode_is_on_for_the_values_claude_code_reads_as_on() {
        for value in ["1", "true", "YES", " on "] {
            assert!(code_mode(&vars(&[(CODE_MODE, value)])), "{value}");
        }
    }

    #[test]
    fn code_mode_is_off_when_unset_or_set_off() {
        assert!(!code_mode(&vars(&[])));
        assert!(!code_mode(&vars(&[("MAX_THINKING_TOKENS", "1")])));
        for value in ["0", "false", "off", "2"] {
            assert!(!code_mode(&vars(&[(CODE_MODE, value)])), "{value}");
        }
    }
}
