//! The accounts a provider can run as, and what Patchwork knows of each.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::core::provider::AgentKind;
use crate::core::usage::ProviderUsage;

/// The providers whose accounts Patchwork manages, in the order the Accounts page lists them.
pub const ACCOUNT_PROVIDERS: [AgentKind; 4] = [
    AgentKind::Claude,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::Grok,
];

/// The stable id of a provider's own signed-in account, the one it keeps outside Patchwork's
/// added profiles. It never changes and is never an email address.
#[must_use]
pub fn own_id(provider: AgentKind) -> String {
    format!("{}:own", provider_id(provider))
}

/// The lowercase name a provider's accounts are keyed by in the settings.
#[must_use]
pub fn provider_id(provider: AgentKind) -> &'static str {
    provider.identity().id
}

/// Whether Patchwork manages accounts for `provider`.
#[must_use]
pub fn supports_accounts(provider: AgentKind) -> bool {
    ACCOUNT_PROVIDERS.contains(&provider)
}

/// What kind of account a provider says this is, when it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    #[default]
    Unknown,
    Personal,
    Business,
    Enterprise,
}

impl AccountKind {
    /// The words the interface uses for this kind, None when the provider does not say.
    #[must_use]
    pub const fn label(self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::Personal => Some("Personal"),
            Self::Business => Some("Business"),
            Self::Enterprise => Some("Enterprise"),
        }
    }
}

/// Where an account stands, as far as its provider reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountStatus {
    #[default]
    Unknown,
    Active,
    SignedOut,
    Expired,
    RateLimited,
    Unavailable,
}

impl AccountStatus {
    /// The words the interface uses for this status.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unknown => "Status unknown",
            Self::Active => "Signed in",
            Self::SignedOut => "Signed out",
            Self::Expired => "Sign-in expired",
            Self::RateLimited => "Usage limit reached",
            Self::Unavailable => "Unavailable",
        }
    }

    /// Whether a task can run on the account.
    #[must_use]
    pub const fn usable(self) -> bool {
        matches!(self, Self::Active | Self::RateLimited)
    }
}

/// An account chats and tasks can run as.
///
/// Its `id` is Patchwork's own stable identifier, generated once and never an email address. The
/// provider's label (such as an email) is shown beside it, and is never the identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub provider: AgentKind,
    /// The name the interface shows: Patchwork's name for an added account, else the provider's
    /// own label, else the provider's name.
    #[serde(default)]
    pub name: String,
    /// The label the provider reports for the signed-in account, such as an email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    #[serde(default)]
    pub kind: AccountKind,
    /// The plan or tier the provider reports, such as `plus` or `Google AI Pro`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// The folder of an added profile: `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. None for the
    /// provider's own profile, and for providers that do not support profiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<PathBuf>,
    /// True for the provider's own signed-in account, which Patchwork did not make and cannot
    /// remove.
    #[serde(default)]
    pub built_in: bool,
    /// The account id the provider itself reported when the profile was added, where it reports
    /// one. Used only to notice that a profile was signed in to another account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_account: Option<String>,
}

impl Account {
    /// The provider's own account, the one it keeps outside Patchwork's added profiles.
    #[must_use]
    pub fn own(provider: AgentKind) -> Self {
        // Named after its provider, as the section it sits in is, rather than "own sign-in".
        Self {
            id: own_id(provider),
            provider,
            name: provider.identity().name.to_owned(),
            identity: None,
            kind: AccountKind::Unknown,
            plan: None,
            profile: None,
            built_in: true,
            provider_account: None,
        }
    }

    /// Whether this is `provider`'s own account.
    #[must_use]
    pub fn is_own(&self) -> bool {
        self.built_in && self.id == own_id(self.provider)
    }

    /// The profile folder, for the providers that keep one.
    #[must_use]
    pub fn profile(&self) -> Option<&std::path::Path> {
        self.profile.as_deref()
    }
}

/// What a provider reports about one account, without any credential.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountProbe {
    pub status: AccountStatus,
    /// The provider's label for the signed-in account, such as an email.
    pub identity: Option<String>,
    pub plan: Option<String>,
    pub kind: AccountKind,
    /// One line saying where the account stands, for the interface.
    pub detail: Option<String>,
}

/// One account, as the accounts pages and pickers show it.
#[derive(Debug, Clone)]
pub struct AccountView {
    pub account: Account,
    pub status: AccountStatus,
    /// Where the account stands, in a line.
    pub detail: String,
    /// The provider's plan or tier, when it reports one.
    pub plan: Option<String>,
    pub kind: AccountKind,
    /// The account's own limits, when known.
    pub usage: Option<ProviderUsage>,
    /// Whether new chats start on this account.
    pub is_default: bool,
    /// Whether this account is the project's choice for its chats, when a project was asked for.
    pub is_project_default: bool,
}

/// A Claude account as earlier versions saved it: its config folder and the account Codex's
/// file named. Kept only so old settings can be read and migrated into [`Account`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyClaudeAccount {
    pub id: String,
    pub name: String,
    pub config_dir: PathBuf,
    pub account_id: String,
}
