//! The environment variables OpenCode reads that its Details page offers.
//!
//! Patchwork sets `OPENCODE_CONFIG_CONTENT`, `OPENCODE_DB` and `OPENCODE_PASSWORD` itself, so
//! they are not offered.

// Rust guideline compliant 2026-10-09

use patchwork_provider_core::cli_info::EnvOption;

/// OpenCode's variables, most asked for first.
pub const VARIABLES: &[EnvOption] = &[
    EnvOption {
        name: "OPENCODE_EXPERIMENTAL",
        value: "true",
        detail: "Turns on all experimental features",
    },
    EnvOption {
        name: "OPENCODE_CONFIG",
        value: "",
        detail: "Path of a config file to load",
    },
    EnvOption {
        name: "OPENCODE_CONFIG_DIR",
        value: "",
        detail: "Folder to load agents, commands and plugins from",
    },
    EnvOption {
        name: "OPENCODE_DISABLE_AUTOUPDATE",
        value: "true",
        detail: "Doesn't check for updates",
    },
    EnvOption {
        name: "OPENCODE_DISABLE_AUTOCOMPACT",
        value: "true",
        detail: "Doesn't compact the context when it fills",
    },
    EnvOption {
        name: "OPENCODE_DISABLE_PRUNE",
        value: "true",
        detail: "Keeps old tool output in the context",
    },
    EnvOption {
        name: "OPENCODE_DISABLE_LSP_DOWNLOAD",
        value: "true",
        detail: "Doesn't download language servers",
    },
    EnvOption {
        name: "OPENCODE_DISABLE_DEFAULT_PLUGINS",
        value: "true",
        detail: "Loads no default plugins",
    },
    EnvOption {
        name: "OPENCODE_DISABLE_CLAUDE_CODE",
        value: "true",
        detail: "Doesn't read Claude Code's prompts and skills",
    },
    EnvOption {
        name: "OPENCODE_ENABLE_EXA",
        value: "true",
        detail: "Turns on Exa web search",
    },
];
