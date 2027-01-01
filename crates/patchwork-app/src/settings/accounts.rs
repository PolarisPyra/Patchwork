//! Settings → Accounts: every provider's accounts, what each reports, and which a new task runs
//! as. Provider-specific restrictions are shown beside the controls they disable.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Anchor, AnyElement, Role, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::accounts::{
    ACCOUNT_PROVIDERS, AccountStatus, AccountView, CodexSignIn, own_id, provider_id,
    supports_accounts,
};
use patchwork_client::local::core::provider::AgentKind;
use patchwork_services::providers::grok::{LoginFlow, LoginSession};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::radius;
use patchwork_ui::{Theme, fs_md, fs_sm, fs_xs, theme};
use quilt::menu::{DropdownMenu as _, PopupMenuItem};

use crate::settings::controls::{FieldKind, Section, alert, tildify, token_row};
use crate::settings::{SettingsDialog, SettingsEvent};
use quilt::button::ButtonVariants as _;

/// A Codex device-code sign-in being waited on.
pub(super) struct CodexSignInState {
    pub profile: Option<std::path::PathBuf>,
    pub url: String,
    pub code: String,
    pub sign_in: Arc<CodexSignIn>,
}

/// A Grok sign-in being waited on.
pub(super) struct GrokSignInState {
    pub login: Arc<LoginSession>,
    pub profile: Option<std::path::PathBuf>,
    pub flow: LoginFlow,
}

/// A disruptive account change waiting for the person's confirmation.
pub(super) enum AccountConfirm {
    Remove { id: String },
    SignOut { id: String, name: String },
    SwitchAntigravity,
}

pub(super) struct Confirm {
    title: String,
    reason: String,
    action: AccountConfirm,
}

/// An account's display name being edited.
pub(super) struct Rename {
    pub id: String,
    pub draft: String,
}

#[derive(Default)]
pub(super) struct AccountsState {
    /// Whether the accounts were read since the dialog opened.
    pub(super) started: bool,
    /// Each provider's accounts as last read, with what their providers reported.
    pub(super) views: HashMap<AgentKind, Vec<AccountView>>,
    /// Signed-in profile folders not added yet.
    pub(super) found: Vec<patchwork_client::local::core::accounts::FoundAccount>,
    /// Whether the first read is still running.
    pub(super) loading: bool,
    /// The project whose new-task accounts are being chosen, None for the global defaults.
    pub(super) project: Option<String>,
    pub(super) rename: Option<Rename>,
    pub(super) codex: Option<CodexSignInState>,
    pub(super) codex_error: Option<String>,
    pub(super) grok: Option<GrokSignInState>,
    pub(super) grok_error: Option<String>,
    pub(super) confirm: Option<Confirm>,
    pub(super) error: Option<String>,
    /// Text for the page's one busy action.
    pub(super) busy: Option<String>,
}

/// A Settings row whose left column holds a name and its detail, with controls at the right.
/// The left column is the row's only flexible item, so long detail text never squeezes the name.
fn list_row(
    key: SharedString,
    name: String,
    detail: AnyElement,
    actions: Vec<AnyElement>,
    t: &Theme,
) -> AnyElement {
    let mut row = div()
        .id(key)
        .role(Role::Group)
        .aria_label(name.clone())
        .flex()
        .items_center()
        .gap_4()
        .px_4()
        .py_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(name),
                )
                .child(detail),
        );
    if !actions.is_empty() {
        row = row.child(
            div()
                .flex_none()
                .max_w(gpui::relative(0.6))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_2()
                .children(actions),
        );
    }
    row.into_any_element()
}

/// The one muted line under an account's name: its email and its plan. A status that needs the
/// person's attention, such as a signed-out or expired sign-in, is added; the steady states and
/// the default scope are not, since the limits and the menu already show them.
fn detail_line(view: &AccountView) -> String {
    let mut parts = Vec::new();
    if let Some(identity) = &view.account.identity {
        parts.push(identity.clone());
    }
    if let Some(plan) = &view.plan {
        parts.push(format!("{plan} plan"));
    }
    if matches!(
        view.status,
        AccountStatus::SignedOut | AccountStatus::Expired | AccountStatus::Unavailable
    ) {
        parts.push(view.detail.clone());
    }
    parts.join(" · ")
}

/// An account's reported limits as the Usage popover draws them: a bar for each limit, with any
/// credits or billing note the provider sent as one muted line under them. None while the
/// account is signed out or its provider reported nothing, so a row with no numbers carries no
/// empty space.
fn usage_limits(view: &AccountView, t: &Theme) -> Vec<AnyElement> {
    if !matches!(
        view.status,
        AccountStatus::Active | AccountStatus::Expired | AccountStatus::RateLimited
    ) {
        return Vec::new();
    }
    let Some(usage) = view.usage.as_ref() else {
        return Vec::new();
    };
    let now = patchwork_services::platform::now_ms();
    let mut rows: Vec<AnyElement> = usage
        .windows
        .iter()
        .map(|window| crate::usage::limit_bar("account-limit", window, now, t))
        .collect();
    // Credits and billing notes are the Usage popover's to spell out; the page keeps to bars,
    // and says only why there are none when a limit read failed.
    if rows.is_empty()
        && let Some(error) = usage.error.as_deref()
    {
        rows.push(
            div()
                .truncate()
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .child(error.to_owned())
                .into_any_element(),
        );
    }
    rows
}

/// The one Refresh control in the page's header, which reads every provider's accounts again.
pub(super) fn refresh_button(cx: &mut gpui::Context<SettingsDialog>) -> AnyElement {
    patchwork_ui::action_button("accounts-refresh")
        .label("Refresh")
        .on_click(cx.listener(|d, _, _, cx| d.reload_accounts(true, cx)))
        .into_any_element()
}

/// What a row's overflow menu runs.
type AccountAct = Rc<dyn Fn(&mut SettingsDialog, &mut Window, &mut gpui::Context<SettingsDialog>)>;

pub(super) fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut gpui::Context<SettingsDialog>,
) -> AnyElement {
    if !d.accounts.started {
        d.accounts.started = true;
        d.reload_accounts(false, cx);
    }
    let t = *theme(cx);
    let mut sections = Vec::new();
    if let Some(confirm) = d.accounts.confirm.take() {
        sections.push(confirm_panel(d, confirm, cx));
    }
    for provider in ACCOUNT_PROVIDERS {
        sections.push(provider_section(d, provider, window, cx));
    }
    sections.push(project_section(d, window, cx));
    let busy = d.accounts.busy.clone().map(|text| {
        div()
            .px_4()
            .pb_2()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(text)
            .into_any_element()
    });
    div()
        .flex()
        .flex_col()
        .children(
            d.accounts
                .error
                .clone()
                .map(|e| alert("accounts-error", e).pb_3()),
        )
        .children(busy)
        .children(sections)
        .into_any_element()
}

fn confirm_panel(
    _d: &mut SettingsDialog,
    confirm: Confirm,
    cx: &mut gpui::Context<SettingsDialog>,
) -> Section {
    let t = *theme(cx);
    let action = std::rc::Rc::new(std::cell::RefCell::new(Some(confirm.action)));
    Section::new(confirm.title).children(vec![
        div()
            .px_4()
            .py_2p5()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(confirm.reason)
            .into_any_element(),
        div()
            .px_4()
            .pb_3()
            .flex()
            .gap_2()
            .child(
                patchwork_ui::action_button("account-confirm-yes")
                    .label("Continue")
                    .primary()
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if let Some(action) = action.borrow_mut().take() {
                            d.confirm_account_action(action, cx);
                        }
                    })),
            )
            .child(
                patchwork_ui::action_button("account-confirm-no")
                    .label("Cancel")
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.accounts.confirm = None;
                        cx.notify();
                    })),
            )
            .into_any_element(),
    ])
}

fn provider_section(
    d: &mut SettingsDialog,
    provider: AgentKind,
    window: &mut Window,
    cx: &mut gpui::Context<SettingsDialog>,
) -> Section {
    let t = *theme(cx);
    let views = d.accounts.views.get(&provider).cloned().unwrap_or_default();
    let capabilities = d.core.account_capabilities(provider);
    let project = d.accounts.project.clone();
    let mut rows: Vec<AnyElement> = Vec::new();
    if provider == AgentKind::Antigravity
        && let Some(session) = d.antigravity_auth_panel(window, cx)
    {
        rows.push(session.into_any_element());
    }
    if provider == AgentKind::Codex {
        rows.extend(codex_panel(d, cx));
    }
    if provider == AgentKind::Grok {
        rows.extend(grok_panel(d, cx));
    }
    if views.is_empty() && d.accounts.loading {
        rows.push(
            div()
                .px_4()
                .py_2p5()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("Reading accounts…")
                .into_any_element(),
        );
    }
    for view in &views {
        rows.push(d.account_row(view, provider, project.as_deref(), window, cx));
    }
    for found in d
        .accounts
        .found
        .iter()
        .filter(|found| found.provider == provider)
    {
        let (profile, name, provider) = (found.profile.clone(), found.name.clone(), found.provider);
        let add_name = name.clone();
        let detail = div()
            .truncate()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(tildify(&profile.to_string_lossy()))
            .into_any_element();
        let add = patchwork_ui::action_button(SharedString::from(format!(
            "account-add-{}-{}",
            provider.identity().id,
            name
        )))
        .label("Add")
        .on_click(cx.listener(move |d, _, _, cx| {
            let core = Arc::clone(&d.core);
            let (profile, add_name) = (profile.clone(), add_name.clone());
            d.run(
                move || {
                    core.add_account(provider, &profile, &add_name)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
                SettingsDialog::accounts_done,
                cx,
            );
        }))
        .into_any_element();
        let row_key = SharedString::from(format!("row-found-{}-{}", provider.identity().id, name));
        rows.push(list_row(row_key, name, detail, vec![add], &t));
    }
    let mut section = Section::new(provider.identity().name);
    if capabilities.native_sign_in {
        section = section.action(
            patchwork_ui::action_button(SharedString::from(format!(
                "account-sign-in-{}",
                provider.identity().id
            )))
            .label("Add account")
            .on_click(cx.listener(move |d, _, _, cx| d.start_add_account(provider, cx))),
        );
    }
    section.children(rows)
}

fn codex_panel(d: &mut SettingsDialog, cx: &mut gpui::Context<SettingsDialog>) -> Vec<AnyElement> {
    let t = *theme(cx);
    let mut rows = Vec::new();
    if let Some(error) = d.accounts.codex_error.clone() {
        rows.push(
            div()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .child(alert("codex-sign-in-error", error))
                .child(
                    patchwork_ui::action_button("codex-sign-in-dismiss")
                        .label("Dismiss")
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.accounts.codex_error = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
    }
    let Some(state) = d.accounts.codex.as_ref() else {
        return rows;
    };
    let url = state.url.clone();
    let code = state.code.clone();
    let profile = state.profile.clone();
    let sign_in = Arc::clone(&state.sign_in);
    rows.push(
        div()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().text_size(px(fs_sm())).text_color(t.text_muted).child(
                    "Open Codex's sign-in page in your browser and enter this one-time code:",
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(fs_sm()))
                            .font_family(patchwork_ui::font_mono())
                            .text_color(t.text)
                            .child(code),
                    )
                    .child(
                        patchwork_ui::action_button(SharedString::from("codex-sign-in-open"))
                            .label("Open sign-in page")
                            .on_click(move |_, _, cx| patchwork_ui::open_url(&url, cx)),
                    )
                    .child(
                        patchwork_ui::action_button("codex-sign-in-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(move |d, _, _, cx| {
                                sign_in.login.cancel();
                                d.accounts.codex = None;
                                d.accounts.busy = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .child(match &profile {
                        Some(profile) => {
                            format!("Signing in to {}", tildify(&profile.to_string_lossy()))
                        }
                        None => "Signing in to Codex's own profile".to_string(),
                    }),
            )
            .into_any_element(),
    );
    rows
}

fn grok_panel(d: &mut SettingsDialog, cx: &mut gpui::Context<SettingsDialog>) -> Vec<AnyElement> {
    let t = *theme(cx);
    let mut rows = Vec::new();
    if let Some(error) = d.accounts.grok_error.clone() {
        rows.push(
            div()
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .child(alert("grok-sign-in-error", error))
                .child(
                    patchwork_ui::action_button("grok-sign-in-dismiss")
                        .label("Dismiss")
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.accounts.grok_error = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
    }
    let Some(state) = d.accounts.grok.as_ref() else {
        return rows;
    };
    let url = state.login.url().to_string();
    let code = state.login.code().map(str::to_owned);
    let profile = state.profile.clone();
    let flow = state.flow;
    let login = Arc::clone(&state.login);
    let mut code_row = div().flex().items_center().gap_3().child(
        patchwork_ui::action_button(SharedString::from("grok-sign-in-open"))
            .label("Open sign-in page")
            .on_click(move |_, _, cx| patchwork_ui::open_url(&url, cx)),
    );
    if let Some(code) = &code {
        code_row = code_row.child(
            div()
                .text_size(px(fs_sm()))
                .font_family(patchwork_ui::font_mono())
                .text_color(t.text)
                .child(code.clone()),
        );
    }
    if flow == LoginFlow::Browser {
        let profile_for_device = profile.clone();
        code_row = code_row.child(
            patchwork_ui::action_button("grok-sign-in-device")
                .label("Use device code")
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.accounts.grok = None;
                    d.start_grok_login_in(profile_for_device.as_deref(), LoginFlow::Device, cx);
                })),
        );
    }
    code_row = code_row.child(
        patchwork_ui::action_button("grok-sign-in-cancel")
            .label("Cancel")
            .on_click(cx.listener(move |d, _, _, cx| {
                login.cancel();
                d.accounts.grok = None;
                d.accounts.busy = None;
                cx.notify();
            })),
    );
    rows.push(
        div()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(if code.is_some() {
                        "Open Grok's sign-in page in any browser and confirm this one-time code:"
                    } else {
                        "Finish signing in on Grok's sign-in page in your browser."
                    }),
            )
            .child(code_row)
            .child(
                div()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .child(match &profile {
                        Some(profile) => {
                            format!("Signing in to {}", tildify(&profile.to_string_lossy()))
                        }
                        None => format!("Signing in to {}", AgentKind::Grok.identity().name),
                    }),
            )
            .into_any_element(),
    );
    rows
}

impl SettingsDialog {
    /// Reads every provider's accounts and the signed-in folders that can be added, off the UI
    /// thread, since a provider probe starts a CLI.
    pub(super) fn reload_accounts(&mut self, force: bool, cx: &mut gpui::Context<SettingsDialog>) {
        if force {
            self.core.invalidate_account_probes();
            self.accounts.found.clear();
        }
        self.accounts.loading = true;
        let core = Arc::clone(&self.core);
        let project = self.accounts.project.clone();
        self.run(
            move || {
                let views: Vec<(AgentKind, Vec<AccountView>)> = ACCOUNT_PROVIDERS
                    .into_iter()
                    .map(|provider| {
                        (
                            provider,
                            core.account_views(provider, project.as_deref(), true),
                        )
                    })
                    .collect();
                let found = core.found_accounts();
                (views, found)
            },
            |d, (views, found), cx| {
                d.accounts.views = views.into_iter().collect();
                d.accounts.found = found;
                d.accounts.loading = false;
                d.accounts.busy = None;
                cx.notify();
            },
            cx,
        );
    }

    /// Shows the result of an account operation and reads the accounts again.
    pub(super) fn accounts_done(
        &mut self,
        done: Result<(), String>,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        self.accounts.busy = None;
        self.accounts.error = done.err();
        self.settings = self.core.settings();
        cx.emit(SettingsEvent::Changed);
        self.reload_accounts(false, cx);
        cx.notify();
    }

    /// Opens the confirmation for an account change, since it affects started chats or the only
    /// signed-in session of a provider.
    fn ask_confirm(
        &mut self,
        title: &str,
        reason: &str,
        action: AccountConfirm,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        self.accounts.confirm = Some(Confirm {
            title: title.to_string(),
            reason: reason.to_string(),
            action,
        });
        cx.notify();
    }

    pub(super) fn confirm_account_action(
        &mut self,
        action: AccountConfirm,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        self.accounts.confirm = None;
        match action {
            AccountConfirm::Remove { id } => {
                let core = Arc::clone(&self.core);
                self.run(
                    move || core.remove_account(&id).map_err(|e| e.to_string()),
                    SettingsDialog::accounts_done,
                    cx,
                );
            }
            AccountConfirm::SignOut { id, name } => {
                self.sign_out_account(id, &name, cx);
            }
            AccountConfirm::SwitchAntigravity => {
                let core = Arc::clone(&self.core);
                let id = own_id(AgentKind::Antigravity);
                self.run(
                    move || core.sign_out_account(&id).map_err(|e| e.to_string()),
                    |d, done, cx| {
                        d.accounts_done(done, cx);
                        if d.accounts.error.is_none() {
                            d.start_antigravity_login(cx);
                        }
                    },
                    cx,
                );
            }
        }
    }

    fn sign_out_account(&mut self, id: String, name: &str, cx: &mut gpui::Context<SettingsDialog>) {
        let core = Arc::clone(&self.core);
        self.accounts.busy = Some(format!("Signing out of {name}…"));
        self.run(
            move || core.sign_out_account(&id).map_err(|e| e.to_string()),
            SettingsDialog::accounts_done,
            cx,
        );
    }

    /// Starts adding another account for `provider` through its own sign-in.
    pub(super) fn start_add_account(
        &mut self,
        provider: AgentKind,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        match provider {
            AgentKind::Claude => self.start_claude_sign_in(None, cx),
            AgentKind::Codex => self.start_codex_sign_in(None, cx),
            AgentKind::Grok => {
                self.start_grok_sign_in(None, LoginFlow::Browser, cx);
            }
            AgentKind::Antigravity => self.start_antigravity_login_for(None, cx),
            _ => {}
        }
    }

    /// Starts Claude Code's own terminal sign-in in a new folder, or in `account`'s folder to sign
    /// it in again.
    fn start_claude_sign_in(
        &mut self,
        account: Option<&str>,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        let started = self.core.start_claude_sign_in(account).and_then(|sign_in| {
            let in_console = sign_in.open_in_console()?;
            Ok((sign_in, in_console))
        });
        match started {
            Ok((_, true)) => {
                self.accounts.error = None;
                self.accounts.busy = Some("Finish signing in, then Refresh".into());
                cx.notify();
            }
            Ok((sign_in, false)) => {
                self.accounts.error = None;
                cx.emit(SettingsEvent::RunInTerminal {
                    env: sign_in.env(),
                    cwd: sign_in
                        .profile
                        .as_deref()
                        .and_then(std::path::Path::parent)
                        .map(std::path::Path::to_path_buf)
                        .or_else(patchwork_services::platform::files::paths::home_dir)
                        .unwrap_or_default(),
                    program: sign_in.program,
                    args: sign_in.args,
                    name: "Claude sign-in".into(),
                });
            }
            Err(e) => {
                self.accounts.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    /// Starts Codex's device-code sign-in in a new or existing profile and shows its URL and
    /// code while it waits.
    pub(super) fn start_codex_sign_in(
        &mut self,
        account: Option<&str>,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        self.accounts.codex_error = None;
        let core = Arc::clone(&self.core);
        self.accounts.busy = Some("Starting Codex sign-in…".into());
        let wanted = account.map(str::to_owned);
        self.run(
            move || core.start_codex_sign_in(wanted.as_deref()),
            |d, started, cx| match started {
                Ok(sign_in) => {
                    let url = sign_in.login.url().to_string();
                    let one_time_code = sign_in.login.code().to_string();
                    let profile = sign_in.profile.clone();
                    patchwork_ui::open_url(&url, cx);
                    let wait = Arc::new(sign_in);
                    d.accounts.codex = Some(CodexSignInState {
                        profile: profile.clone(),
                        url,
                        code: one_time_code,
                        sign_in: Arc::clone(&wait),
                    });
                    d.accounts.busy = None;
                    let waiter = Arc::clone(&wait);
                    d.run(
                        move || waiter.login.wait().map_err(|e| e.to_string()),
                        move |d, done, cx| {
                            d.accounts.codex = None;
                            match done {
                                Ok(()) => {
                                    let core = Arc::clone(&d.core);
                                    let profile = profile.clone();
                                    d.run(
                                        move || {
                                            let done = match &profile {
                                                Some(profile) => {
                                                    core.finish_codex_sign_in(profile).map(|_| ())
                                                }
                                                None => Ok(()),
                                            };
                                            if done.is_ok() {
                                                core.note_account_changed(AgentKind::Codex);
                                            }
                                            done.map_err(|e| e.to_string())
                                        },
                                        SettingsDialog::accounts_done,
                                        cx,
                                    );
                                }
                                Err(e) => {
                                    if !e.contains("cancelled") {
                                        d.accounts.codex_error = Some(e);
                                    }
                                    d.accounts_done(Ok(()), cx);
                                }
                            }
                            cx.notify();
                        },
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => {
                    d.accounts.busy = None;
                    d.accounts.codex_error = Some(e.to_string());
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// Starts Grok's official sign-in for `account` (None for a new `GROK_HOME` profile) and
    /// shows its sign-in page and one-time code while the CLI waits.
    pub(super) fn start_grok_sign_in(
        &mut self,
        account: Option<&str>,
        flow: LoginFlow,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        let wanted = account.map(str::to_owned);
        self.run_grok_login(
            move |core| core.start_grok_sign_in(wanted.as_deref(), flow),
            flow,
            cx,
        );
    }

    /// Starts Grok's official sign-in in `profile` (None for Grok's own `~/.grok`).
    pub(super) fn start_grok_login_in(
        &mut self,
        profile: Option<&std::path::Path>,
        flow: LoginFlow,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        let profile = profile.map(std::path::Path::to_path_buf);
        self.run_grok_login(
            move |core| core.start_grok_login_in(profile.as_deref(), flow),
            flow,
            cx,
        );
    }

    fn run_grok_login(
        &mut self,
        start: impl FnOnce(
            &Arc<patchwork_services::core::Core>,
        ) -> Result<LoginSession, patchwork_services::platform::Error>
        + Send
        + 'static,
        flow: LoginFlow,
        cx: &mut gpui::Context<SettingsDialog>,
    ) {
        self.accounts.grok_error = None;
        let core = Arc::clone(&self.core);
        self.accounts.busy = Some("Starting Grok sign-in…".into());
        self.run(
            move || start(&core),
            move |d, started, cx| match started {
                Ok(session) => {
                    let profile = session.profile().map(std::path::Path::to_path_buf);
                    patchwork_ui::open_url(session.url(), cx);
                    let wait = Arc::new(session);
                    d.accounts.grok = Some(GrokSignInState {
                        login: Arc::clone(&wait),
                        profile: profile.clone(),
                        flow,
                    });
                    d.accounts.busy = None;
                    let waiter = Arc::clone(&wait);
                    d.run(
                        move || waiter.wait().map_err(|e| e.to_string()),
                        move |d, done, cx| {
                            d.accounts.grok = None;
                            match done {
                                Ok(()) => {
                                    let core = Arc::clone(&d.core);
                                    let profile = profile.clone();
                                    d.run(
                                        move || {
                                            let done = match &profile {
                                                Some(profile) => {
                                                    core.finish_grok_sign_in(profile).map(|_| ())
                                                }
                                                None => Ok(()),
                                            };
                                            if done.is_ok() {
                                                core.note_account_changed(AgentKind::Grok);
                                            }
                                            done.map_err(|e| e.to_string())
                                        },
                                        SettingsDialog::accounts_done,
                                        cx,
                                    );
                                }
                                Err(e) => {
                                    if !e.contains("cancelled") {
                                        d.accounts.grok_error = Some(e);
                                    }
                                    d.accounts_done(Ok(()), cx);
                                }
                            }
                            cx.notify();
                        },
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => {
                    d.accounts.busy = None;
                    d.accounts.grok_error = Some(e.to_string());
                    cx.notify();
                }
            },
            cx,
        );
        cx.notify();
    }

    /// One account's row: its name, what its provider reports, its limits, a Sign in button
    /// while it needs one, and a menu of everything else it can do.
    fn account_row(
        &mut self,
        view: &AccountView,
        provider: AgentKind,
        project: Option<&str>,
        window: &mut Window,
        cx: &mut gpui::Context<SettingsDialog>,
    ) -> AnyElement {
        let t = *theme(cx);
        let account = &view.account;
        let id = account.id.clone();
        let name = account.name.clone();
        let is_own = account.is_own();
        let capabilities = self.core.account_capabilities(provider);
        let is_renaming = self
            .accounts
            .rename
            .as_ref()
            .is_some_and(|rename| rename.id == id);
        let row = div()
            .id(SharedString::from(format!("row-account-{id}")))
            .role(Role::Group)
            .aria_label(name.clone())
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            // The bars end the row with no text leading under them, so the room below them
            // matches the room above the name once that leading is counted.
            .pt_2()
            .pb_2p5();
        if is_renaming {
            let draft = self
                .accounts
                .rename
                .as_ref()
                .map(|rename| rename.draft.clone())
                .unwrap_or_default();
            let field_id = id.clone();
            let field = self.field(
                "account-rename",
                "Display name",
                &draft,
                "Display name",
                FieldKind {
                    live: true,
                    ..FieldKind::default()
                },
                move |d, text, _| {
                    if let Some(rename) = &mut d.accounts.rename
                        && rename.id == field_id
                    {
                        rename.draft = text;
                    }
                },
                window,
                cx,
            );
            let save = id.clone();
            return row
                .child(div().flex_1().min_w_0().child(field))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            patchwork_ui::action_button("account-rename-save")
                                .label("Save")
                                .primary()
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    let draft = d
                                        .accounts
                                        .rename
                                        .as_ref()
                                        .map(|rename| rename.draft.clone())
                                        .unwrap_or_default();
                                    let done = d
                                        .core
                                        .rename_account(&save, &draft)
                                        .map_err(|e| e.to_string());
                                    d.accounts.rename = None;
                                    d.drop_fields("account-rename");
                                    d.accounts_done(done, cx);
                                })),
                        )
                        .child(
                            patchwork_ui::action_button("account-rename-cancel")
                                .label("Cancel")
                                .on_click(cx.listener(|d, _, _, cx| {
                                    d.accounts.rename = None;
                                    d.drop_fields("account-rename");
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element();
        }
        let signed_out = !matches!(
            view.status,
            AccountStatus::Active | AccountStatus::Expired | AccountStatus::RateLimited
        );
        let detail = detail_line(view);
        // The one action a row shows on its own: signing in again when it needs a sign-in.
        let own_sign_in = is_own && matches!(provider, AgentKind::Grok | AgentKind::Antigravity);
        let primary_sign_in =
            (signed_out && capabilities.native_sign_in && (!is_own || own_sign_in)).then(|| {
                let sign_in: AccountAct = if is_own && provider == AgentKind::Antigravity {
                    Rc::new(|d, _, cx| d.start_antigravity_login(cx))
                } else {
                    let id = id.clone();
                    Rc::new(move |d, _, cx| match provider {
                        AgentKind::Claude => d.start_claude_sign_in(Some(&id), cx),
                        AgentKind::Codex => d.start_codex_sign_in(Some(&id), cx),
                        AgentKind::Grok => {
                            d.start_grok_sign_in(Some(&id), LoginFlow::Browser, cx);
                        }
                        AgentKind::Antigravity => {
                            d.start_antigravity_login_for(Some(id.clone()), cx);
                        }
                        _ => {}
                    })
                };
                let button = match (provider, is_own) {
                    (AgentKind::Grok, true) => patchwork_ui::action_button("account-grok-sign-in"),
                    (AgentKind::Antigravity, true) => {
                        patchwork_ui::action_button("account-agy-sign-in")
                    }
                    _ => patchwork_ui::action_button(SharedString::from(format!(
                        "account-sign-in-row-{id}"
                    ))),
                };
                button
                    .label("Sign in…")
                    .primary()
                    .on_click(cx.listener(move |d, _, window, cx| sign_in(d, window, cx)))
                    .into_any_element()
            });
        let mut entries: Vec<(SharedString, AccountAct)> = Vec::new();
        if capabilities.per_task_selection && !view.is_default && project.is_none() {
            let target = if is_own { None } else { Some(id.clone()) };
            entries.push((
                "Make default".into(),
                Rc::new(move |d, _, cx| {
                    let done = d
                        .core
                        .set_default_account(provider, target.as_deref())
                        .map_err(|e| e.to_string());
                    d.accounts_done(done, cx);
                }),
            ));
        }
        if capabilities.native_sign_in && !is_own && !signed_out {
            let id = id.clone();
            let act: AccountAct = Rc::new(move |d, _, cx| match provider {
                AgentKind::Claude => d.start_claude_sign_in(Some(&id), cx),
                AgentKind::Codex => d.start_codex_sign_in(Some(&id), cx),
                AgentKind::Grok => {
                    d.start_grok_sign_in(Some(&id), LoginFlow::Browser, cx);
                }
                AgentKind::Antigravity => {
                    d.start_antigravity_login_for(Some(id.clone()), cx);
                }
                _ => {}
            });
            entries.push(("Sign in again".into(), act));
        }
        if provider == AgentKind::Antigravity && is_own && !signed_out {
            entries.push((
                "Switch account…".into(),
                Rc::new(|d, _, cx| {
                    d.ask_confirm(
                        "Switch Antigravity account",
                        "Antigravity's built-in sign-in is one unified account shared by its App, \
                         CLI and IDEs on this computer. Switching signs out of it now, then starts \
                         Google's own sign-in again. Added Antigravity profile accounts are \
                         separate and stay signed in. Started chats on the built-in account keep \
                         their conversation as local context in a new session.",
                        AccountConfirm::SwitchAntigravity,
                        cx,
                    );
                }),
            ));
        }
        if supports_accounts(provider) {
            let (rename_id, rename_name) = (id.clone(), name.clone());
            entries.push((
                "Rename".into(),
                Rc::new(move |d, _, cx| {
                    d.drop_fields("account-rename");
                    d.accounts.rename = Some(Rename {
                        id: rename_id.clone(),
                        draft: rename_name.clone(),
                    });
                    cx.notify();
                }),
            ));
        }
        if capabilities.native_sign_out && !signed_out {
            let (confirm_id, confirm_name) = (id.clone(), name.clone());
            let own_note = if is_own {
                " It is the provider's own sign-in, so tasks without another account use it."
            } else {
                ""
            };
            entries.push((
                "Sign out".into(),
                Rc::new(move |d, _, cx| {
                    d.ask_confirm(
                        &format!("Sign out of {confirm_name}"),
                        &format!(
                            "Signing out ends this account's session in its own provider. \
                             Running tasks on it are blocked until sign-in again.{own_note}"
                        ),
                        AccountConfirm::SignOut {
                            id: confirm_id.clone(),
                            name: confirm_name.clone(),
                        },
                        cx,
                    );
                }),
            ));
        }
        if !is_own {
            let (confirm_id, confirm_name) = (id.clone(), name.clone());
            entries.push((
                "Remove".into(),
                Rc::new(move |d, _, cx| {
                    d.ask_confirm(
                        &format!("Remove {confirm_name} from Patchwork"),
                        "The account's own sign-in and profile folder stay as they are. Chats \
                         that ran on it keep saying so until you pick another account for them.",
                        AccountConfirm::Remove {
                            id: confirm_id.clone(),
                        },
                        cx,
                    );
                }),
            ));
        }
        // A quiet dots button sized to the text line it sits beside, so the row's height comes
        // from its text and the bars below, not from a 28px button box.
        let more = (!entries.is_empty()).then(|| {
            let dialog = cx.entity().downgrade();
            let label = format!("More for {name}");
            patchwork_ui::button(SharedString::from(format!("account-more-{id}")))
                // The chrome buttons' neutral hover fill, open or not, rather than a ghost
                // button's blue selected tint while its menu is open.
                .custom(patchwork_ui::chrome_button_look(false, cx))
                .w(px(24.))
                .h(px(24.))
                .p_0()
                .flex_none()
                .rounded(px(radius()))
                .accessibility_label(label)
                .child(icon(IconName::DotsThree, 18.))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    for (entry, act) in &entries {
                        let (dialog, act) = (dialog.clone(), Rc::clone(act));
                        menu = menu.item(PopupMenuItem::new(entry.clone()).on_click(
                            move |_, window, cx| {
                                let _ = dialog.update(cx, |d, cx| act(d, window, cx));
                            },
                        ));
                    }
                    menu.min_w(px(180.))
                })
                .into_any_element()
        });
        let limits = usage_limits(view, &t);
        let mut row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_md()))
                        .text_color(t.text)
                        .child(name.clone()),
                )
                // The email and plan, with a Sign in button right beside them while it is needed.
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(fs_sm()))
                                .text_color(t.text_muted)
                                .child(detail),
                        )
                        .children(primary_sign_in),
                )
                // The bars stretch across the row rather than stopping short and leaving the
                // right of the card empty.
                .children(
                    (!limits.is_empty())
                        .then(|| div().flex().flex_col().gap_2().pt_1().children(limits)),
                ),
        );
        if let Some(more) = more {
            row = row.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .self_start()
                    .child(more),
            );
        }
        row.into_any_element()
    }
}

/// The project preferences section: which account each project's new tasks start on.
fn project_section(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut gpui::Context<SettingsDialog>,
) -> Section {
    let t = *theme(cx);
    let projects = d.settings.projects.clone();
    let current = d
        .accounts
        .project
        .as_ref()
        .and_then(|id| projects.iter().find(|p| &p.id == id))
        .map_or_else(|| "No project".to_string(), |p| p.name.clone());
    let options: Vec<(Option<String>, SharedString)> = std::iter::once((None, "No project".into()))
        .chain(
            projects
                .iter()
                .map(|p| (Some(p.id.clone()), SharedString::from(p.name.clone()))),
        )
        .collect();
    let chosen = d.accounts.project.clone();
    let mut rows: Vec<AnyElement> = Vec::new();
    rows.push(
        token_row("Project", &t)
            .child(
                d.select(
                    "accounts-project",
                    "Project",
                    current,
                    options,
                    &chosen,
                    |d, id, cx| {
                        d.accounts.project = id;
                        d.reload_accounts(false, cx);
                        cx.notify();
                    },
                    window,
                    cx,
                )
                .w(px(220.)),
            )
            .into_any_element(),
    );
    if let Some(project) = d.accounts.project.clone() {
        for provider in ACCOUNT_PROVIDERS {
            let capabilities = d.core.account_capabilities(provider);
            if !capabilities.project_preference {
                continue;
            }
            let views = d.accounts.views.get(&provider).cloned().unwrap_or_default();
            let mut options: Vec<(Option<String>, SharedString)> =
                vec![(None, "Follow default".into())];
            for view in &views {
                let label = if view.account.is_own() {
                    format!("{} (provider's own)", view.account.name)
                } else {
                    view.account.name.clone()
                };
                options.push((Some(view.account.id.clone()), SharedString::from(label)));
            }
            let stored = d.core.project_account_id(&project, provider);
            let current = stored
                .as_ref()
                .and_then(|id| views.iter().find(|v| &v.account.id == id))
                .map_or_else(|| "Follow default".to_string(), |v| v.account.name.clone());
            let project_id = project.clone();
            let key = SharedString::from(format!("project-account-{}", provider_id(provider)));
            rows.push(
                token_row(provider.identity().name, &t)
                    .child(
                        d.select(
                            key,
                            provider.identity().title,
                            current,
                            options,
                            &stored,
                            move |d, account: Option<String>, cx| {
                                let done = d
                                    .core
                                    .set_project_account(&project_id, provider, account.as_deref())
                                    .map_err(|e| e.to_string());
                                d.accounts_done(done, cx);
                            },
                            window,
                            cx,
                        )
                        .w(px(220.)),
                    )
                    .into_any_element(),
            );
        }
    }
    Section::new("Project accounts").children(rows)
}

impl SettingsDialog {
    /// Escape closes the rename, the Codex sign-in prompt or a confirmation, or clears the last
    /// error; returns whether it closed anything.
    pub(super) fn cancel_account_edits(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        if let Some(state) = self.accounts.codex.take() {
            state.sign_in.login.cancel();
            self.accounts.busy = None;
            cx.notify();
            return true;
        }
        if let Some(state) = self.accounts.grok.take() {
            state.login.cancel();
            self.accounts.busy = None;
            cx.notify();
            return true;
        }
        if self.accounts.confirm.take().is_some() {
            cx.notify();
            return true;
        }
        if self.accounts.rename.take().is_some() {
            self.drop_fields("account-rename");
            cx.notify();
            return true;
        }
        if self.accounts.error.take().is_some()
            || self.accounts.codex_error.take().is_some()
            || self.accounts.grok_error.take().is_some()
        {
            cx.notify();
            return true;
        }
        false
    }
}
