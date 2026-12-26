//! The pane's state: the connections' status, the saved credentials, the pairings and the
//! personalities on offer, and the operations that read and change them off the main thread.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use patchwork_client::local::core::gateway::{Pairing, Personality, Platform, PlatformSettings, Status};
use patchwork_services::platform::now_ms;

use super::paired::pairing_minutes_left;
use crate::settings::SettingsDialog;

/// How often the open pane reads the connections' status while a pairing code is active or a
/// chat app is connecting.
const POLL_ACTIVE: Duration = Duration::from_secs(1);

/// How often the open pane reads the connections' status at rest.
const POLL_IDLE: Duration = Duration::from_secs(2);

/// How many poll ticks pass between rescans of the `personalities/` folder on disk.
const PERSONALITIES_EVERY_TICKS: u64 = 10;

#[derive(Default)]
pub struct GatewayState {
    /// Whether the pane is reading the status on a timer.
    pub(super) polling: bool,
    pub(super) statuses: HashMap<Platform, Status>,
    /// The chat app whose settings are open under the tiles.
    pub(super) selected: Option<Platform>,
    /// The credentials that are saved, by platform and key, once they have been read.
    pub(super) saved: Option<HashSet<(Platform, &'static str)>>,
    /// The credentials saved since the pane opened, by platform and key.
    pub(super) just_saved: HashSet<(Platform, &'static str)>,
    pub(super) pairings: Vec<Pairing>,
    /// The pairing code and when it stops working, in epoch milliseconds.
    pub(super) code: Option<(String, u64)>,
    /// The last rendered whole minutes left on `code`, so the countdown redraws only when it
    /// ticks down or expires.
    pub(super) code_minutes_left: Option<u64>,
    /// The personalities a chat app's chats can talk in, and the folder they are in.
    pub(super) personalities: Vec<Personality>,
    pub(super) personalities_dir: String,
    /// Why the last credential or removal failed.
    pub(super) error: Option<String>,
}

impl SettingsDialog {
    /// The chat app whose page is open, if any.
    pub(in crate::settings) fn chat_app(&self) -> Option<Platform> {
        self.gateway.selected
    }

    /// Opens `platform`'s page, or with None goes back to the grid.
    pub(in crate::settings) fn show_chat_app(
        &mut self,
        platform: Option<Platform>,
        cx: &mut Context<Self>,
    ) {
        self.gateway.selected = platform;
        cx.notify();
    }

    /// Goes back from a chat app's page to the grid. False when none is open.
    pub(crate) fn close_gateway(&mut self, cx: &mut Context<Self>) -> bool {
        if self.gateway.selected.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    /// Saves `platform`'s settings as `change` leaves them.
    pub(super) fn set_platform(
        &mut self,
        platform: Platform,
        change: impl FnOnce(&mut PlatformSettings),
        cx: &mut Context<Self>,
    ) {
        self.update(
            |s| change(s.gateway.platforms.entry(platform).or_default()),
            cx,
        );
    }

    /// Reads which credentials are saved, off the main thread.
    pub(super) fn read_credentials(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        self.run(
            move || core.chat_app_credentials(),
            |d, saved, _| d.gateway.saved = Some(saved.into_iter().collect()),
            cx,
        );
    }

    /// Saves or, when `value` is empty, removes a credential, off the main thread.
    pub(super) fn save_credential(
        &mut self,
        platform: Platform,
        key: &'static str,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let removed = value.trim().is_empty();
        self.gateway.just_saved.remove(&(platform, key));
        let core = Arc::clone(&self.core);
        self.run(
            move || core.set_chat_app_credential(platform, key, &value),
            move |d, out, cx| {
                if out.is_ok() && !removed {
                    d.gateway.just_saved.insert((platform, key));
                    // A saved credential is not kept in the window, or read into it.
                    d.clear_field(&format!("gw-{}-{key}", platform.id()), cx);
                }
                d.gateway.error = out.err().map(|e| e.to_string());
                d.read_credentials(cx);
            },
            cx,
        );
    }

    pub(super) fn remove_paired(&mut self, platform: Platform, id: String, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        self.run(
            move || core.remove_pairing(platform, &id).map(|()| core.pairings()),
            |d, out, _| match out {
                Ok(paired) => {
                    d.gateway.pairings = paired;
                    d.gateway.error = None;
                }
                Err(e) => d.gateway.error = Some(e.to_string()),
            },
            cx,
        );
    }

    /// Creates a new one-time pairing code and updates the displayed countdown.
    pub(super) fn new_pairing_code(&mut self, cx: &mut Context<Self>) {
        let code = self.core.new_pairing_code();
        self.gateway.code_minutes_left = pairing_minutes_left(Some(&code), now_ms());
        self.gateway.code = Some(code);
        cx.notify();
    }

    /// Reads the status, the pairing code and the pairings while the pane is open, redrawing
    /// only when something shown changes and rescanning the personalities folder periodically.
    pub(super) fn poll_gateway(&mut self, cx: &mut Context<Self>) {
        self.gateway.polling = true;
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let mut tick: u64 = 0;
            loop {
                let open = this.read_with(cx, |d, _| d.section == "chat-apps");
                if !open.unwrap_or(false) {
                    let _ = this.update(cx, |d, _| d.gateway.polling = false);
                    return;
                }
                let scan_personalities = tick.is_multiple_of(PERSONALITIES_EVERY_TICKS);
                tick = tick.wrapping_add(1);
                let core = Arc::clone(&core);
                let (statuses, pairing, paired, personalities) = cx
                    .background_spawn(async move {
                        let personalities = scan_personalities.then(|| {
                            (
                                core.personalities(),
                                core.personalities_dir().to_string_lossy().into_owned(),
                            )
                        });
                        (
                            core.gateway_status(),
                            core.pairing_code(),
                            core.pairings(),
                            personalities,
                        )
                    })
                    .await;
                let next_delay = this.update(cx, |d, cx| {
                    let mut changed = false;
                    let statuses: HashMap<Platform, Status> = statuses.into_iter().collect();
                    if d.gateway.statuses != statuses {
                        d.gateway.statuses = statuses;
                        changed = true;
                    }
                    if d.gateway.code != pairing {
                        d.gateway.code = pairing;
                        changed = true;
                    }
                    let minutes_left = pairing_minutes_left(d.gateway.code.as_ref(), now_ms());
                    if d.gateway.code_minutes_left != minutes_left {
                        d.gateway.code_minutes_left = minutes_left;
                        changed = true;
                    }
                    if d.gateway.pairings != paired {
                        d.gateway.pairings = paired;
                        changed = true;
                    }
                    if let Some((personalities, dir)) = personalities {
                        if d.gateway.personalities != personalities {
                            d.gateway.personalities = personalities;
                            changed = true;
                        }
                        if d.gateway.personalities_dir != dir {
                            d.gateway.personalities_dir = dir;
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                    let active = d.gateway.code.is_some()
                        || d.gateway
                            .statuses
                            .values()
                            .any(|status| matches!(status, Status::Connecting));
                    if active { POLL_ACTIVE } else { POLL_IDLE }
                });
                let Ok(delay) = next_delay else {
                    return;
                };
                cx.background_executor().timer(delay).await;
            }
        })
        .detach();
    }
}
