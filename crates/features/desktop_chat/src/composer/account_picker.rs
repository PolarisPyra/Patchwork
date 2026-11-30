//! The account menu: Claude Code's own account and each one added in Settings, the active one
//! checked. A draft's pick is also what later chats start on.

use gpui::Context;
use patchwork_client::AppState;
use patchwork_client::local::core::accounts::OWN_FOLDER;
use patchwork_client::local::core::settings::Settings;
use patchwork_design_icons::IconName;
use patchwork_model::provider::AgentKind;

use super::choices::Choice;
use super::menus::Pick;
use super::{Composer, Picks};

/// What the account button says, None when there is nothing to pick: another agent's chat, or no
/// account added.
pub(super) fn account_label(settings: &Settings, picks: &Picks) -> Option<String> {
    if picks.agent != AgentKind::Claude {
        return None;
    }
    match picks.account.as_deref() {
        Some(id) => Some(
            settings
                .claude_accounts
                .iter()
                .find(|account| account.id == id)
                .map_or_else(|| "Removed".into(), |account| account.name.clone()),
        ),
        None if settings.claude_accounts.is_empty() => None,
        None => Some(OWN_FOLDER.into()),
    }
}

impl Composer {
    /// The account menu's rows, with `current` checked.
    pub(super) fn account_items(&self, current: Option<&str>, cx: &Context<Self>) -> Vec<Choice> {
        let accounts = AppState::get(cx)
            .settings
            .claude_accounts
            .iter()
            .map(|account| (Some(account.id.clone()), account.name.clone()));
        std::iter::once((None, OWN_FOLDER.to_string()))
            .chain(accounts)
            .map(|(id, name)| {
                let checked = current == id.as_deref();
                self.pick_row(Pick::Account(id), name, cx)
                    .icon(IconName::Key)
                    .radio(checked)
            })
            .collect()
    }
}
