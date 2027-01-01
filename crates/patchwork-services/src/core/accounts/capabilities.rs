//! What each provider officially allows Patchwork to do with its accounts.
//!
//! Every operation is off unless the provider's own documentation and terms support it through an
//! official interface. Unknown providers get [`AccountCapabilities::UNSUPPORTED`], so nothing can
//! be selected, switched, or read for them.

use crate::core::provider::AgentKind;

/// The account operations a provider supports.
///
/// Each flag is a separate fact. A false flag disables the operation in the engine, not only in
/// the interface.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about what a provider allows"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountCapabilities {
    /// Several accounts can be signed in at once, each kept apart by the provider's documented
    /// profile mechanism (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`).
    pub simultaneous_profiles: bool,
    /// A task can be bound to any signed-in account without changing the provider's own state.
    pub per_task_selection: bool,
    /// A project can choose which account its new tasks start on.
    pub project_preference: bool,
    /// The provider exposes its sign-in flow to Patchwork through an official command or
    /// protocol.
    pub native_sign_in: bool,
    /// Patchwork can show the provider's sign-in URL and code itself, instead of a terminal.
    pub in_app_sign_in: bool,
    /// The provider has an official sign-out Patchwork can call.
    pub native_sign_out: bool,
    /// The provider reports the signed-in account's label (for example an email).
    pub identity_info: bool,
    /// The provider reports the subscription tier or plan.
    pub plan_info: bool,
    /// The provider reports usage limits live through an official interface.
    pub live_usage: bool,
    /// The provider reports usage limits in the event stream while it runs.
    pub event_usage: bool,
    /// The provider can resume a session created under another account.
    pub native_session_transfer: bool,
}

impl AccountCapabilities {
    /// No account operations at all: what an unknown provider gets.
    pub const UNSUPPORTED: Self = Self {
        simultaneous_profiles: false,
        per_task_selection: false,
        project_preference: false,
        native_sign_in: false,
        in_app_sign_in: false,
        native_sign_out: false,
        identity_info: false,
        plan_info: false,
        live_usage: false,
        event_usage: false,
        native_session_transfer: false,
    };
}

/// What `provider` officially supports, as of the documentation this module cites in
/// `docs/account-management.md`.
#[must_use]
pub fn capabilities(provider: AgentKind) -> AccountCapabilities {
    match provider {
        // Claude Code documents one `CLAUDE_CONFIG_DIR` per account, its own `claude auth login`,
        // `claude auth status`, `claude auth logout`, and reports rate limits in its stream.
        // Anthropic does not permit third parties to read or intermediate its subscription
        // credentials or to call usage endpoints with them, so there is no live usage call.
        AgentKind::Claude => AccountCapabilities {
            simultaneous_profiles: true,
            per_task_selection: true,
            project_preference: true,
            native_sign_in: true,
            // Its sign-in completes in the unmodified CLI, run in a terminal.
            in_app_sign_in: false,
            native_sign_out: true,
            identity_info: true,
            plan_info: true,
            live_usage: false,
            event_usage: true,
            native_session_transfer: false,
        },
        // Codex documents `CODEX_HOME` per profile, `account/read`, `account/login/start` with the
        // device-code flow, `account/login/cancel`, `account/logout`, `account/rateLimits/read`
        // and `account/usage/read` on its app-server interface. Grok Build documents `GROK_HOME`
        // per profile, its own `grok login` (a browser loopback flow and a device-code flow for
        // remote machines), `grok logout`, and account identity, plan and billing through the
        // official `x.ai/auth/info`, `x.ai/auth/check_subscription` and `x.ai/billing` ACP
        // extension methods. Both keep their credentials to themselves; Patchwork reads no
        // `auth.json`.
        AgentKind::Codex | AgentKind::Grok => AccountCapabilities {
            simultaneous_profiles: true,
            per_task_selection: true,
            project_preference: true,
            native_sign_in: true,
            in_app_sign_in: true,
            native_sign_out: true,
            identity_info: true,
            plan_info: true,
            live_usage: true,
            event_usage: true,
            native_session_transfer: false,
        },
        // Antigravity's own sign-in is one unified session in the operating system keyring.
        // Added accounts each use their own Antigravity CLI profile home with the CLI's own
        // file token storage (`AGY_CLI_FORCE_FILE_TOKEN_STORAGE`, used by the unmodified CLI on
        // hosts without a keyring) and sign in through `agy acp --login`. Patchwork never reads
        // or copies credentials, and never runs tokens outside the Antigravity runtime.
        AgentKind::Antigravity => AccountCapabilities {
            simultaneous_profiles: true,
            per_task_selection: true,
            project_preference: true,
            native_sign_in: true,
            in_app_sign_in: true,
            native_sign_out: true,
            identity_info: true,
            plan_info: true,
            live_usage: true,
            event_usage: false,
            native_session_transfer: false,
        },
        _ => AccountCapabilities::UNSUPPORTED,
    }
}
