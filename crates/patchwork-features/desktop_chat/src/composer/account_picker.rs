//! The account menu: Claude Code's own account and each one added in Settings, the active one
//! checked. A draft's pick is also what later chats start on.
//!
//! In a chat that has started, the others can be invited to share it; a shared chat lists its
//! members, and the ones left to invite, Claude Desktop's connected windows among them.

use gpui::Context;
use patchwork_client::AppState;
use patchwork_client::local::core::accounts::OWN_FOLDER;
use patchwork_client::local::core::desktop;
use patchwork_client::local::core::settings::Settings;
use patchwork_design_theme::icons::IconName;
use patchwork_model::provider::AgentKind;

use patchwork_design_theme::Choice;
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
        let state = AppState::get(cx);
        let accounts: Vec<(Option<String>, String)> = std::iter::once((None, OWN_FOLDER.into()))
            .chain(
                state
                    .settings
                    .claude_accounts
                    .iter()
                    .map(|account| (Some(account.id.clone()), account.name.clone())),
            )
            .collect();
        let started = self.host.chat(cx).filter(|chat| !chat.messages.is_empty());
        let room = started.and_then(|chat| state.core().room(&chat.id));
        let mut rows: Vec<Choice> = accounts
            .iter()
            .filter(|(id, _)| room.as_ref().is_none_or(|room| room.has(id.as_deref())))
            .map(|(id, name)| {
                let checked = current == id.as_deref();
                self.pick_row(Pick::Account(id.clone()), name.clone(), cx)
                    .icon(IconName::Key)
                    .radio(checked)
            })
            .collect();
        if started.is_some() {
            let windows: Vec<(Option<String>, String)> = desktop::windows()
                .into_iter()
                .filter(|w| w.connected)
                .map(|w| (Some(w.id()), format!("{} (Claude Desktop)", w.name)))
                .collect();
            let others = accounts.iter().chain(&windows);
            let invited = others.filter(|(id, _)| match &room {
                Some(room) => !room.has(id.as_deref()),
                None => current != id.as_deref(),
            });
            rows.extend(invited.enumerate().map(|(i, (id, name))| {
                let row = self
                    .pick_row(Pick::Invite(id.clone()), format!("Invite {name}"), cx)
                    .icon(IconName::Plus);
                if i == 0 {
                    row.separated().heading("Share this chat")
                } else {
                    row
                }
            }));
        }
        rows
    }
}
