//! Settings → Providers → Claude accounts: the accounts chats can run on, which one new chats
//! start on, and the signed-in folders that can be added.

use quilt::Disableable as _;
use gpui::{AnyElement, SharedString, div, prelude::*, px};
use patchwork_client::local::core::accounts::{ClaudeAccount, OWN_FOLDER};
use patchwork_client::local::core::usage::ProviderUsage;
use patchwork_ui::{fs_sm, theme};

use crate::settings::controls::{Section, tildify, token_row};
use crate::settings::{SettingsDialog, SettingsEvent};

fn limits(usage: &ProviderUsage) -> String {
    usage
        .windows
        .iter()
        .map(|w| {
            if w.disabled {
                format!("{} paused", w.label)
            } else {
                format!("{} {:.0}% used", w.label, w.used_percent)
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn render(d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> Section {
    let mut rows = Vec::new();
    if !d.settings.claude_accounts.is_empty() {
        rows.push(d.account_row(None, cx));
    }
    for account in d.settings.claude_accounts.clone() {
        rows.push(d.account_row(Some(&account), cx));
    }
    let t = *theme(cx);
    for folder in d.core.found_claude_folders() {
        let dir = folder.config_dir.clone();
        rows.push(
            token_row(folder.name.clone(), &t)
                .child(
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(tildify(&folder.config_dir.to_string_lossy())),
                )
                .child(
                    patchwork_ui::action_button(SharedString::from(format!(
                        "account-add-{}",
                        folder.name
                    )))
                    .label("Add")
                    .on_click(cx.listener(move |d, _, _, cx| {
                        let done = d.core.add_claude_account(&dir).map(|_| ());
                        d.accounts_changed(done.map_err(|e| e.to_string()), cx);
                    })),
                )
                .into_any_element(),
        );
    }
    rows.push(
        token_row("Another account", &t)
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child("Claude Code's own sign-in"),
            )
            .child(
                patchwork_ui::action_button("account-sign-in")
                    .label("Sign in…")
                    .on_click(cx.listener(|d, _, _, cx| d.sign_in_account(cx))),
            )
            .into_any_element(),
    );
    rows.push(
        div()
            .px_4()
            .py_2p5()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(
                "Sign in makes a new folder such as ~/.claude-account2 and runs Claude Code's \
                 sign-in there; Patchwork never sees your password or token. Once it is signed \
                 in, the folder shows here to add. Each account is used by the person it belongs \
                 to; Patchwork never moves a chat to another account by itself.",
            )
            .into_any_element(),
    );
    Section::new("Claude accounts").children(rows)
}

impl SettingsDialog {
    /// An account's row, or with None, the one of Claude Code's own folder.
    fn account_row(&self, account: Option<&ClaudeAccount>, cx: &mut Context<Self>) -> AnyElement {
        let t = *theme(cx);
        let id = account.map(|a| a.id.clone());
        let is_default = self.settings.claude_account == id;
        let name = account.map_or_else(|| OWN_FOLDER.to_string(), |a| a.name.clone());
        let detail = match account {
            Some(a) => self
                .core
                .account_usage(&a.id)
                .map(|usage| limits(&usage))
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| tildify(&a.config_dir.to_string_lossy())),
            None => "Its usual sign-in".to_string(),
        };
        let slug = id.clone().unwrap_or_else(|| "own".into());
        let (picked, removed) = (id.clone(), id);
        token_row(name, &t)
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(detail),
            )
            .child(
                patchwork_ui::action_button(SharedString::from(format!("account-default-{slug}")))
                    .label(if is_default {
                        "Default"
                    } else {
                        "Make default"
                    })
                    .disabled(is_default)
                    .when(!is_default, |b| {
                        b.on_click(cx.listener(move |d, _, _, cx| {
                            let done = d.core.set_default_claude_account(picked.as_deref());
                            d.accounts_changed(done.map_err(|e| e.to_string()), cx);
                        }))
                    }),
            )
            .children(removed.map(|id| {
                patchwork_ui::action_button(SharedString::from(format!("account-remove-{slug}")))
                    .label("Remove")
                    .on_click(cx.listener(move |d, _, _, cx| {
                        let done = d.core.remove_claude_account(&id);
                        d.accounts_changed(done.map_err(|e| e.to_string()), cx);
                    }))
            }))
            .into_any_element()
    }

    /// Makes a folder for another account and has Claude Code sign it in, in a terminal.
    fn sign_in_account(&mut self, cx: &mut Context<Self>) {
        let started = self.core.start_claude_sign_in().and_then(|sign_in| {
            let in_console = sign_in.open_in_console()?;
            Ok((sign_in, in_console))
        });
        match started {
            Ok((_, true)) => self.accounts_changed(Ok(()), cx),
            Ok((sign_in, false)) => cx.emit(SettingsEvent::RunInTerminal {
                env: sign_in.env(),
                cwd: sign_in
                    .config_dir
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_default(),
                program: sign_in.program,
                args: sign_in.args,
                name: "Claude sign-in".into(),
            }),
            Err(e) => self.accounts_changed(Err(e.to_string()), cx),
        }
    }

    /// Shows the accounts as they are saved now, or why a change to them was not made.
    pub(super) fn accounts_changed(&mut self, done: Result<(), String>, cx: &mut Context<Self>) {
        self.providers.error = done.err();
        self.settings = self.core.settings();
        cx.emit(SettingsEvent::Changed);
        cx.notify();
    }
}
