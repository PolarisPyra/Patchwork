//! The tools Patchwork serves to every agent that its own agent offers by name.

// Rust guideline compliant 2026-11-27

/// Asking the user for a secret in a private card.
pub mod secret {
    use serde_json::{Value, json};

    /// The tool every agent asks for a secret with.
    pub const TOOL: &str = "request_secret";

    /// What the agent is told the tool does.
    pub const DESCRIPTION: &str = "Ask the user to enter a secret, such as an API key, token or password, in a private card in the chat, and wait for the answer. You never see the value. Once saved, the result names an owner-only file holding it: read it inside the command that needs it, such as TOKEN=\"$(cat <file>)\" some-cli ..., and never print, echo or copy it. The file is deleted after 24 hours. When the user asks how to give you a secret, call this rather than explaining.";

    /// The tool's arguments, as JSON Schema.
    #[must_use]
    pub fn input_schema() -> Value {
        json!({"type": "object", "properties": {
            "label": {"type": "string", "description": "The card's title, such as \"GitHub token\"."},
            "reason": {"type": "string", "description": "What it is for and where to get it."},
            "placeholder": {"type": "string", "description": "Hint shown in the empty field."},
            "timeoutMs": {"type": "integer", "minimum": 1000, "maximum": 3_600_000, "description": "How long to wait for the user. Default 10 minutes."}
        }, "required": ["label", "reason"]})
    }
}

/// Starting a sub agent and collecting its answer.
pub mod sub_agent {
    /// The tool a chat's agent starts a sub agent on another agent with.
    pub const TOOL: &str = "run_sub_agent";

    /// The tool Patchwork's own agent collects the answer of a sub agent it started in the background
    /// with.
    pub const RESULT: &str = "sub_agent_result";
}
