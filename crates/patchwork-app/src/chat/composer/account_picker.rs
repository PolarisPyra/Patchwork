//! The account menu: the provider's own sign-in and each account added in Settings, the active
//! one checked. A draft's pick is also what its new chats start on.
//!
//! In a started Claude chat, the others can be invited to share it; a shared chat lists its
//! members, and the ones left to invite.

use gpui::{App, Context, Window};
use patchwork_client::AppState;
use patchwork_client::local::core::accounts::{supports_accounts, Account};
use patchwork_client::local::core::chats::Chat;
use patchwork_client::local::core::projects::Project;
use patchwork_client::local::core::provider::AgentKind;
use patchwork_ui::icons::IconName;

use patchwork_ui::Choice;
use crate::chat::host::ChatEvent;
use super::menus::Pick;
use super::{Composer, Picks};

/// One account the switcher can pick: its id (None for the provider's own sign-in), the name it
/// shows under, and whether it is the active one.
pub(crate) struct SwitchChoice {
    pub(crate) account: Option<String>,
    pub(crate) name: String,
    pub(crate) active: bool,
}

/// The accounts of one provider, as the sidebar's account switcher lists them.
pub(crate) struct SwitchGroup {
    pub(crate) agent: AgentKind,
    pub(crate) choices: Vec<SwitchChoice>,
}

/// An account switch that needs the person's confirmation before it is saved.
pub(super) struct AccountSwitch {
    pub chat_id: String,
    pub account: Option<String>,
    pub reason: String,
}

/// What the account button says, None when there is nothing to pick: an agent that keeps no
/// accounts here, a provider with one sign-in only, or a single account.
pub(super) fn account_label(state: &AppState, picks: &Picks) -> Option<String> {
    let provider = picks.agent;
    let capabilities = state.core().account_capabilities(provider);
    if !supports_accounts(provider) || !capabilities.per_task_selection {
        return None;
    }
    let accounts = state.core().accounts_of(provider);
    if accounts.len() <= 1 {
        return None;
    }
    Some(match picks.account.as_deref() {
        Some(id) => accounts
            .iter()
            .find(|account| account.id == id)
            .map_or_else(|| "Removed".into(), |account| account.name.clone()),
        None => accounts
            .iter()
            .find(|account| account.is_own())
            .map_or_else(|| "Own sign-in".into(), |account| account.name.clone()),
    })
}

fn bound(account: &Account) -> Option<String> {
    (!account.is_own()).then(|| account.id.clone())
}

/// The name `account` (None for the provider's own sign-in) shows under for `agent`.
fn account_name(
    core: &patchwork_services::core::Core,
    agent: AgentKind,
    account: Option<&str>,
) -> Option<String> {
    core.accounts_of(agent)
        .into_iter()
        .find(|candidate| bound(candidate).as_deref() == account)
        .map(|candidate| candidate.name)
}

impl Composer {
    /// Every provider's accounts for the sidebar's switcher: those of the enabled providers, the
    /// open chat's agent among them, each list marking the account it runs as. Empty when no
    /// provider keeps accounts in Patchwork.
    pub(crate) fn switch_groups(
        &self,
        chat: Option<&Chat>,
        project: Option<&Project>,
        cx: &App,
    ) -> Vec<SwitchGroup> {
        let state = AppState::get(cx);
        let picks = self.picks_for(chat, project, cx);
        let current = chat.map_or(picks.agent, |chat| chat.agent);
        let project_id = project.map(|project| project.id.as_str());
        let core = state.core();
        patchwork_client::local::core::accounts::ACCOUNT_PROVIDERS
            .into_iter()
            .filter(|&agent| {
                supports_accounts(agent)
                    && core.account_capabilities(agent).per_task_selection
                    && (agent == current || state.settings.agents.contains(&agent))
            })
            .map(|agent| {
                let active = if agent == current {
                    picks.account.clone()
                } else {
                    core.default_account_id(agent, project_id)
                };
                let choices = core
                    .accounts_of(agent)
                    .into_iter()
                    .map(|account| {
                        let id = bound(&account);
                        SwitchChoice {
                            active: active == id,
                            account: id,
                            name: account.name,
                        }
                    })
                    .collect();
                SwitchGroup { agent, choices }
            })
            .filter(|group: &SwitchGroup| !group.choices.is_empty())
            .collect()
    }

    /// Switches to `account` (None for the provider's own sign-in) of `agent`, from the sidebar's
    /// switcher. Accounts of the chat's or draft's own agent switch as the account chip does;
    /// another provider's account moves the chat (or the draft) to that provider and model, then
    /// to the account. Shows a toast naming the account when the switch lands at once.
    pub(crate) fn choose_account_for(
        &mut self,
        agent: AgentKind,
        account: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        if self.picks(cx).agent == agent {
            self.commit_account(account, window, cx);
            return;
        }
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        let name = account_name(&core, agent, account);
        let model = AppState::get(cx)
            .settings
            .tokens
            .default_models
            .get(&agent)
            .cloned();
        let Some(id) = self.host.chat(cx).map(|chat| chat.id.clone()) else {
            // A draft moves to the provider first, then picks the account for it.
            self.commit(Pick::Model(agent, model), cx);
            self.commit_account(account, window, cx);
            return;
        };
        if let Err(e) = core.chats().set_model(&id, agent, model) {
            AppState::set_error(cx, Some(e.to_string()));
            return;
        }
        // The chat runs on that provider now, so the account switch asks what any switch of a
        // started chat asks: confirmation first when the chat has something to carry over.
        match core.account_switch_confirmation(&id, account) {
            Ok(Some(reason)) => {
                self.account_switch = Some(AccountSwitch {
                    chat_id: id.clone(),
                    account: account.map(str::to_owned),
                    reason,
                });
            }
            Ok(None) => {
                if let Err(e) = core.set_chat_account(&id, account, false) {
                    AppState::set_error(cx, Some(e.to_string()));
                } else if let Some(name) = name {
                    patchwork_ui::push_toast(
                        patchwork_ui::Toast::new(format!("Switched to {name}")),
                        window,
                        cx,
                    );
                }
            }
            Err(e) => AppState::set_error(cx, Some(e.to_string())),
        }
        AppState::update(cx, AppState::reload_settings);
        cx.emit(ChatEvent::Reload);
        cx.notify();
    }

    /// Applies an account pick and, when it switches at once, shows a toast naming the account.
    pub(super) fn commit_account(
        &mut self,
        account: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self.picks(cx).agent;
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        let name = account_name(&core, agent, account);
        let account = account.map(str::to_owned);
        let changed = self.picks(cx).account != account;
        self.commit(Pick::Account(account.clone()), cx);
        if changed
            && self.account_switch.is_none()
            && self.picks(cx).account == account
            && let Some(name) = name
        {
            patchwork_ui::push_toast(
                patchwork_ui::Toast::new(format!("Switched to {name}")),
                window,
                cx,
            );
        }
    }
}

impl Composer {
    /// The account menu's rows for `agent`, with `current` checked.
    pub(super) fn account_items(
        &self,
        agent: AgentKind,
        current: Option<&str>,
        cx: &Context<Self>,
    ) -> Vec<Choice> {
        let state = AppState::get(cx);
        let capabilities = state.core().account_capabilities(agent);
        if !supports_accounts(agent) || !capabilities.per_task_selection {
            return Vec::new();
        }
        let accounts = state.core().accounts_of(agent);
        let started = (agent == AgentKind::Claude)
            .then(|| self.host.chat(cx).filter(|chat| !chat.messages.is_empty()))
            .flatten()
            .map(|chat| chat.id.clone());
        let room = started
            .as_deref()
            .and_then(|chat_id| state.core().room(chat_id));
        // A shared chat lists the accounts sharing it; one without a room lists them all.
        let mut rows: Vec<Choice> = accounts
            .iter()
            .filter(|account| {
                room.as_ref()
                    .is_none_or(|room| room.has(bound(account).as_deref()))
            })
            .map(|account| {
                let id = bound(account);
                let checked = current == id.as_deref();
                let detail = account
                    .plan
                    .clone()
                    .or_else(|| account.kind.label().map(str::to_owned));
                let row = self
                    .pick_row(Pick::Account(id), account.name.clone(), cx)
                    .icon(IconName::CircleUser)
                    .radio(checked);
                match detail {
                    Some(detail) => row.detail(detail),
                    None => row,
                }
            })
            .collect();
        if started.is_none() {
            return rows;
        }
        let inviteable: Vec<(Option<String>, String)> = accounts
            .iter()
            .map(|account| (bound(account), account.name.clone()))
            .collect();
        let invited = inviteable.iter().filter(|(id, _)| match &room {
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
        rows
    }
}

impl Composer {
    /// Applies the account switch the person confirmed.
    pub(super) fn confirm_account_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.account_switch.take() else {
            return;
        };
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        let agent = self.picks(cx).agent;
        let name = account_name(&core, agent, pending.account.as_deref());
        match core.set_chat_account(&pending.chat_id, pending.account.as_deref(), true) {
            Ok(()) => {
                if let Some(name) = name {
                    patchwork_ui::push_toast(
                        patchwork_ui::Toast::new(format!("Switched to {name}")),
                        window,
                        cx,
                    );
                }
            }
            Err(e) => AppState::set_error(cx, Some(e.to_string())),
        }
        AppState::update(cx, AppState::reload_settings);
        cx.emit(ChatEvent::Reload);
        cx.notify();
    }
}
