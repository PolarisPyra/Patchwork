//! Antigravity ACP sign-in (`agy acp --login`) and sign-out (`logout`) controls in Settings.

use std::path::PathBuf;

use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use quilt::Sizable as _;
use patchwork_ui::icons::Spinner;
use std::sync::Arc;

use gpui::{Div, Role, Window, div, prelude::*, px};
use patchwork_client::local::core::provider::{AgentKind, antigravity};
use patchwork_ui::{fs_sm, theme};

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, alert};

/// The text field where the user pastes the Google sign-in code or callback URL.
const AUTH_CODE_FIELD: &str = "antigravity-auth-code";

/// Lifecycle of an Antigravity ACP sign-in or sign-out flow.
pub(super) enum AntigravityAuth {
    /// Waiting for `agy acp --login` to emit the Google OAuth URL.
    Starting,
    /// Browser sign-in link opened; waiting for the user to paste the code or callback URL.
    WaitingCode {
        session: Arc<antigravity::LoginSession>,
        url: String,
        code: String,
        /// The added account's profile being signed in; None for the built-in sign-in.
        profile: Option<PathBuf>,
    },
    /// Code submitted; waiting for `agy acp --login` to store credentials.
    Verifying {
        session: Arc<antigravity::LoginSession>,
    },
    /// Running the official ACP `logout` RPC.
    SigningOut,
    /// The last sign-in or sign-out attempt failed.
    Failed(String),
}

impl SettingsDialog {
    /// Starts `agy acp --login` for Antigravity's built-in unified sign-in.
    pub(in crate::settings) fn start_antigravity_login(&mut self, cx: &mut Context<Self>) {
        let own = patchwork_client::local::core::accounts::own_id(AgentKind::Antigravity);
        self.start_antigravity_login_for(Some(own), cx);
    }

    /// Starts `agy acp --login` off-thread for `account`: an added account id signs that
    /// profile in again, the built-in id signs in Antigravity's unified keyring sign-in, and None
    /// signs in a new profile account. Opens the Google sign-in URL and shows the code box.
    pub(in crate::settings) fn start_antigravity_login_for(
        &mut self,
        account: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.drop_fields(AUTH_CODE_FIELD);
        self.providers.antigravity_auth = Some(AntigravityAuth::Starting);
        let core = Arc::clone(&self.core);
        self.run(
            move || core.start_antigravity_sign_in(account.as_deref()),
            |d, started, cx| {
                // Ignore if the user already cancelled while `agy acp --login` was starting.
                if !matches!(
                    d.providers.antigravity_auth,
                    Some(AntigravityAuth::Starting)
                ) {
                    if let Ok(session) = started {
                        session.cancel();
                    }
                    return;
                }
                match started {
                    Ok(session) => {
                        let url = session.url().to_string();
                        let profile = session.profile().map(std::path::Path::to_path_buf);
                        patchwork_ui::open_url(&url, cx);
                        d.providers.antigravity_auth = Some(AntigravityAuth::WaitingCode {
                            session: Arc::new(session),
                            url,
                            code: String::new(),
                            profile,
                        });
                    }
                    Err(e) => {
                        d.providers.antigravity_auth = Some(AntigravityAuth::Failed(e.to_string()));
                    }
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Submits the pasted code or callback URL to `agy acp --login`.
    pub(super) fn submit_antigravity_code(&mut self, cx: &mut Context<Self>) {
        let Some(AntigravityAuth::WaitingCode {
            session,
            code,
            profile,
            ..
        }) = self.providers.antigravity_auth.take()
        else {
            return;
        };
        let submitted = code;
        let runner = Arc::clone(&session);
        self.providers.antigravity_auth = Some(AntigravityAuth::Verifying { session });
        self.run(
            move || runner.submit(&submitted),
            |d, done, cx| match done {
                Ok(()) => {
                    d.providers.antigravity_auth = None;
                    d.drop_fields(AUTH_CODE_FIELD);
                    let Some(profile) = profile else {
                        d.core.note_account_changed(AgentKind::Antigravity);
                        d.providers.status.remove(&AgentKind::Antigravity);
                        d.accounts.started = false;
                        d.detect(AgentKind::Antigravity, cx);
                        return;
                    };
                    let core = Arc::clone(&d.core);
                    d.run(
                        move || {
                            let done = core.finish_antigravity_sign_in(&profile).map(|_| ());
                            if done.is_ok() {
                                core.invalidate_account_probes();
                            }
                            done.map_err(|e| e.to_string())
                        },
                        SettingsDialog::accounts_done,
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => {
                    d.providers.antigravity_auth = Some(AntigravityAuth::Failed(e.to_string()));
                    d.drop_fields(AUTH_CODE_FIELD);
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Signs out of Antigravity via the official ACP `logout` RPC.
    pub(super) fn sign_out_antigravity(&mut self, cx: &mut Context<Self>) {
        if let Some(
            AntigravityAuth::WaitingCode { session, .. }
            | AntigravityAuth::Verifying { session, .. },
        ) = self.providers.antigravity_auth.take()
        {
            session.cancel();
        }
        self.drop_fields(AUTH_CODE_FIELD);
        self.providers.antigravity_auth = Some(AntigravityAuth::SigningOut);
        let core = Arc::clone(&self.core);
        let own = patchwork_client::local::core::accounts::own_id(AgentKind::Antigravity);
        self.run(
            move || core.sign_out_account(&own),
            |d, done, cx| match done {
                Ok(()) => {
                    d.providers.antigravity_auth = None;
                    d.providers.status.remove(&AgentKind::Antigravity);
                    d.accounts.started = false;
                    d.detect(AgentKind::Antigravity, cx);
                }
                Err(e) => {
                    d.providers.antigravity_auth = Some(AntigravityAuth::Failed(e.to_string()));
                }
            },
            cx,
        );
        cx.notify();
    }

    /// Escape cancels an open Antigravity sign-in panel unless verifying or signing out.
    pub(crate) fn cancel_antigravity_auth(&mut self, cx: &mut Context<Self>) -> bool {
        match self.providers.antigravity_auth.take() {
            None => false,
            Some(state @ (AntigravityAuth::Verifying { .. } | AntigravityAuth::SigningOut)) => {
                self.providers.antigravity_auth = Some(state);
                true
            }
            Some(AntigravityAuth::WaitingCode { session, .. }) => {
                session.cancel();
                self.drop_fields(AUTH_CODE_FIELD);
                cx.notify();
                true
            }
            Some(AntigravityAuth::Starting | AntigravityAuth::Failed(_)) => {
                self.drop_fields(AUTH_CODE_FIELD);
                cx.notify();
                true
            }
        }
    }

    /// Inline panel under the Antigravity row while signing in, signing out, or showing an error.
    pub(in crate::settings) fn antigravity_auth_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = *theme(cx);
        let state_code = match self.providers.antigravity_auth.as_ref()? {
            AntigravityAuth::WaitingCode { code, .. } => Some(code.clone()),
            AntigravityAuth::Starting
            | AntigravityAuth::Verifying { .. }
            | AntigravityAuth::SigningOut
            | AntigravityAuth::Failed(_) => None,
        };
        let field = state_code.map(|draft| {
            self.field(
                AUTH_CODE_FIELD,
                "Google authorization code or callback URL",
                &draft,
                "Paste the authorization code or callback URL from Google",
                FieldKind {
                    live: true,
                    ..Default::default()
                },
                |d, text, _| {
                    if let Some(AntigravityAuth::WaitingCode { code, .. }) =
                        &mut d.providers.antigravity_auth
                    {
                        *code = text;
                    }
                },
                window,
                cx,
            )
        });

        let panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(t.border)
            // The same side padding as the rows above and below it, so its text, field and
            // buttons line up with theirs inside the card.
            .px_4()
            .py_2p5();

        Some(match self.providers.antigravity_auth.as_ref()? {
            AntigravityAuth::Starting => panel.child(
                div()
                    .id("agy-auth-starting")
                    .flex()
                    .items_center()
                    .gap_2()
                    .role(Role::Status)
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
                    .child("Starting Antigravity ACP Google sign-in…")
                    .child(
                        patchwork_ui::action_button("agy-auth-cancel")
                            .label("Cancel")
                            .on_click(cx.listener(|d, _, _, cx| {
                                d.cancel_antigravity_auth(cx);
                            })),
                    ),
            ),
            AntigravityAuth::WaitingCode { url, code, .. } => {
                let open_url = url.clone();
                let empty = code.trim().is_empty();
                panel
                    .child(
                        div()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child("Complete sign-in in your browser, then paste the authorization code or callback URL from Google below."),
                    )
                    .children(field)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                patchwork_ui::action_button("agy-auth-open").label("Open Google sign-in")
                                    .on_click(move |_, _, cx| patchwork_ui::open_url(&open_url, cx)),
                            )
                            .child(
                                patchwork_ui::action_button("agy-auth-cancel").label("Cancel")
                                    .on_click(cx.listener(|d, _, _, cx| {
                                        d.cancel_antigravity_auth(cx);
                                    })),
                            )
                            .child(
                                patchwork_ui::action_button("agy-auth-submit").primary().disabled(empty).label("Complete sign-in")
                                .when(!empty, |b| {
                                    b.on_click(cx.listener(|d, _, _, cx| {
                                        d.submit_antigravity_code(cx);
                                    }))
                                }),
                            ),
                    )
            }
            AntigravityAuth::Verifying { .. } => panel.child(
                div()
                    .id("agy-auth-verifying")
                    .flex()
                    .items_center()
                    .gap_2()
                    .role(Role::Status)
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
                    .child("Verifying Google sign-in with Antigravity…"),
            ),
            AntigravityAuth::SigningOut => panel.child(
                div()
                    .id("agy-auth-signing-out")
                    .flex()
                    .items_center()
                    .gap_2()
                    .role(Role::Status)
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
                    .child("Signing out of Antigravity…"),
            ),
            AntigravityAuth::Failed(message) => panel
                .child(alert("agy-auth-failed", message.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            patchwork_ui::action_button("agy-auth-dismiss")
                                .label("Dismiss")
                                .on_click(cx.listener(|d, _, _, cx| {
                                    d.cancel_antigravity_auth(cx);
                                })),
                        )
                        .child(
                            patchwork_ui::action_button("agy-auth-retry")
                                .primary()
                                .label("Try again")
                                .on_click(cx.listener(|d, _, _, cx| {
                                    d.start_antigravity_login(cx);
                                })),
                        ),
                ),
        })
    }
}
