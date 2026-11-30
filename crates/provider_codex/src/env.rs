//! The environment variables Codex reads that its Details page offers.

// Rust guideline compliant 2026-10-09

use patchwork_provider_core::cli_info::EnvOption;

/// Codex's variables, most asked for first.
pub const VARIABLES: &[EnvOption] = &[
    EnvOption {
        name: "CODEX_HOME",
        value: "",
        detail: "Folder Codex keeps its config, sessions and logs in",
    },
    EnvOption {
        name: "OPENAI_BASE_URL",
        value: "",
        detail: "Base URL of the OpenAI provider's API",
    },
    EnvOption {
        name: "RUST_LOG",
        value: "codex_core=info",
        detail: "What Codex writes to its log",
    },
    EnvOption {
        name: "SSL_CERT_FILE",
        value: "",
        detail: "Certificate bundle to trust, for a proxy that inspects TLS",
    },
    EnvOption {
        name: "HTTPS_PROXY",
        value: "",
        detail: "Proxy for HTTPS requests",
    },
];
