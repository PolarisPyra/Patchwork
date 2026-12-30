//! Updating Patchwork on the computer from the phone.

use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::app::DesktopUpdate;
use patchwork_protocol::methods::{GetUpdate, InstallUpdate};
use patchwork_protocol::{Features, Method, NoParams};

use crate::session::Session;

/// How long to wait before asking again while the computer checks or downloads an update.
const DESKTOP_UPDATE_POLL: Duration = Duration::from_secs(1);

impl Session {
    /// Loads where updating Patchwork on the computer stands, and asks again while it checks or
    /// downloads. A Patchwork that can't update from here leaves it empty.
    pub fn load_desktop_update(cx: &mut App) {
        let unsupported = Self::get(cx)
            .server
            .as_ref()
            .is_some_and(|s| !s.has_feature(Features::UPDATES));
        if !unsupported {
            Self::ask_desktop_update::<GetUpdate>(cx);
        }
    }

    /// Asks the computer to download the newest Patchwork and restart into it.
    pub fn install_desktop_update(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| session.desktop_update_error = None);
        Self::ask_desktop_update::<InstallUpdate>(cx);
    }

    fn ask_desktop_update<M: Method<Params = NoParams, Output = DesktopUpdate>>(cx: &mut App) {
        let (transport, target) = {
            let session = Self::get(cx);
            let Some(transport) = session.connection.transport.clone() else {
                return;
            };
            let target = session
                .sync_target
                .as_ref()
                .map(|(generation, versions)| (generation.clone(), versions.updates));
            (transport, target)
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<M>(&NoParams {}) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            let poll = cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return false;
                }
                cx.update_global::<Self, _>(|session, _| {
                    match answer {
                        Ok(update) => {
                            session.desktop_update_error = None;
                            session.desktop_update = Some(update);
                            if let Some((generation, version)) = target {
                                session.commit_sync(&generation, |cp| cp.updates = Some(version));
                            }
                        }
                        Err(e) if M::NAME == InstallUpdate::NAME => {
                            session.desktop_update_error = Some(e.to_string());
                        }
                        Err(_) => session.desktop_update = None,
                    }
                    let poll = !session.polling_desktop_update
                        && session
                            .desktop_update
                            .as_ref()
                            .is_some_and(DesktopUpdate::is_busy);
                    session.polling_desktop_update |= poll;
                    poll
                })
            });
            if poll {
                cx.background_executor().timer(DESKTOP_UPDATE_POLL).await;
                cx.update(|cx| {
                    cx.update_global::<Self, _>(|session, _| {
                        session.polling_desktop_update = false;
                    });
                    if Self::get(cx).connection.is_through(&source) {
                        Self::load_desktop_update(cx);
                    }
                });
            }
        })
        .detach();
    }
}
