//! Subscription usage limits per agent.

use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::methods::GetUsage;
use patchwork_protocol::usage::UsageParams;

use crate::session::{Session, now_ms};

impl Session {
    /// Loads subscription usage limits from the Patchwork. When `agent` is `Some`, refreshes only
    /// that agent and briefly shows "Up to date" if `refresh` returned unchanged percentages.
    pub fn load_usage(refresh: bool, agent: Option<String>, cx: &mut App) {
        const UP_TO_DATE_FOR: Duration = Duration::from_millis(1200);

        let session = Self::get(cx);
        let Some(transport) = session.connection.transport.clone() else {
            return;
        };
        let generation = session.connection.connection_id;
        if let Some(id) = agent.as_deref() {
            if session.usage.pending.contains(id) {
                return;
            }
        } else if session.usage.loading {
            return;
        }

        let agent_for_state = agent.clone();
        cx.update_global::<Self, _>(|session, _| {
            if let Some(id) = agent_for_state {
                if session.usage.up_to_date.as_deref() == Some(id.as_str()) {
                    session.usage.up_to_date = None;
                }
                session.usage.pending.insert(id);
            } else {
                session.usage.loading = true;
                session.usage.error = None;
            }
        });

        let source = Arc::downgrade(&transport);
        let params = UsageParams {
            refresh,
            agent: agent.clone(),
        };
        let task = cx.background_spawn(async move { transport.call::<GetUsage>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            let clear_up_to_date = cx.update(|cx| {
                let conn = &Self::get(cx).connection;
                if conn.connection_id != generation || !conn.is_through(&source) {
                    return None;
                }
                let mut flash = None;
                cx.update_global::<Self, _>(|session, _| match answer {
                    Ok(snapshot) => {
                        let unchanged =
                            session
                                .usage
                                .apply(snapshot, agent.as_deref(), refresh, now_ms());
                        if unchanged && let Some(id) = agent {
                            session.usage.up_to_date = Some(id.clone());
                            flash = Some(id);
                        }
                    }
                    Err(e) => {
                        if let Some(id) = &agent {
                            session.usage.pending.remove(id);
                            // One agent failing leaves the others on screen. The failure state
                            // is for when nothing came back.
                            let busy = session.usage.loading || !session.usage.pending.is_empty();
                            if !busy && session.usage.agents.iter().all(|entry| !entry.installed) {
                                session.usage.error = Some(e.to_string());
                                session.usage.loaded = true;
                            }
                        } else {
                            session.usage.loading = false;
                            session.usage.error = Some(e.to_string());
                        }
                    }
                });
                flash
            });
            if let Some(id) = clear_up_to_date {
                cx.background_executor().timer(UP_TO_DATE_FOR).await;
                cx.update(|cx| {
                    let conn = &Self::get(cx).connection;
                    if conn.connection_id == generation && conn.is_through(&source) {
                        cx.update_global::<Self, _>(|session, _| {
                            if session.usage.up_to_date.as_deref() == Some(id.as_str()) {
                                session.usage.up_to_date = None;
                            }
                        });
                    }
                });
            }
        })
        .detach();
    }
}
