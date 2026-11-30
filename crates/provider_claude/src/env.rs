//! The environment variables Claude Code reads that its Details page offers.
//!
//! Patchwork sets `CLAUDE_CODE_ENTRYPOINT`, `CLAUDE_CODE_AUTO_COMPACT_WINDOW`,
//! `CLAUDE_CODE_ENABLE_TODO_TOOLS`, `ENABLE_CLAUDEAI_MCP_SERVERS` and `CLAUDE_ENV_FILE` itself,
//! so they are not offered.

// Rust guideline compliant 2026-10-09

use patchwork_provider_core::cli_info::EnvOption;

/// Claude Code's variables, most asked for first.
pub const VARIABLES: &[EnvOption] = &[
    EnvOption {
        name: "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE",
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
