//! Settings → Logs: how much each log records, and the folder that holds them.

// Rust guideline compliant 2026-11-28

use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use std::sync::Arc;

use gpui::{AnyElement, SharedString, Window, div, prelude::*};
use patchwork_model::logging::{LOG_LEVELS, LogLevel, LoggingSettings};

use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, alert, switch_row, token_row};
use patchwork_design_theme::theme;

/// The log files Patchwork writes: their title, what each holds, and its field of the settings.
type LogField = fn(&mut LoggingSettings) -> &mut LogLevel;
const LOGS: [(&str, LogField); 6] = [
    ("Main", |l| &mut l.app),
    ("Window", |l| &mut l.window),
    ("Agents", |l| &mut l.agents),
    ("Imports", |l| &mut l.imports),
    ("Themes", |l| &mut l.themes),
    ("Chats", |l| &mut l.chats),
];

/// The pane's own state: what the log buttons are doing.
#[derive(Debug, Default)]
pub struct LogsState {
    exporting: bool,
    error: Option<String>,
}

impl SettingsDialog {
    /// Asks where to save a zip of the logs, and writes it there.
    fn export_logs(&mut self, cx: &mut Context<Self>) {
        let stamp = chrono::Local::now().format("%Y%m%dT%H%M%S");
        let home = patchwork_platform::files::paths::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&home, Some(&format!("patchwork-logs-{stamp}.zip")));
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let _ = this.update(cx, |d, cx| {
                d.logs.error = None;
                d.logs.exporting = true;
                cx.notify();
            });
            let exported = cx
                .background_spawn(async move { core.export_logs(&path) })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.logs.exporting = false;
                d.logs.error = exported.err().map(|e| e.to_string());
                cx.notify();
            });
        })
        .detach();
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let s = &d.settings;
    let log_rows = LOGS.iter().map(|&(title, field)| {
        let mut logging = s.logging.clone();
        let level = *field(&mut logging);
        let current = LOG_LEVELS
            .iter()
            .find(|(l, _)| *l == level)
            .map_or("", |(_, label)| label);
        let key = SharedString::from(format!("log-{title}"));
        token_row(title, &t).child(
            d.select(
                key,
                format!("{title} log level"),
                current,
                LOG_LEVELS
                    .iter()
                    .map(|&(l, label)| (l, label.into()))
                    .collect(),
                &level,
                move |d, l, cx| d.update(|s| *field(&mut s.logging) = l, cx),
                window,
                cx,
            ),
        )
    });
    let log_rows: Vec<_> = log_rows.collect();

    let exporting = d.logs.exporting;
    let levels = Section::new("Log levels").children(log_rows);
    let folder = Section::new("Log folder")
        .child(switch_row("chat-menu", "Open logs in chat menus", s.logging.chat_menu,
            |d, on, cx| d.update(|s| s.logging.chat_menu = on, cx),
            cx,
        ))
        .child(
            token_row(
                "Log folder",&t,
            )
            .child(
                // The label stays while exporting, so the row doesn't shift; the spinner says it's
                // working.
                patchwork_design_theme::button("export-logs").small().loading(exporting).disabled(exporting).label("Export…")
                    .when(!exporting, |b| {
                        b.on_click(cx.listener(|d, _, _, cx| d.export_logs(cx)))
                    }),
            )
            .child(
                patchwork_design_theme::button("open-logs").small().label("Open")
                    .on_click(cx.listener(|d, _, _, cx| {
                        match patchwork_client::local::core::logging::logs_folder() {
                            Ok(folder) => {
                                d.logs.error = None;
                                cx.open_with_system(&folder);
                            }
                            Err(e) => {
                                log::warn!(error:% = e; "could not open the logs folder: {{error}}");
                                // Said where the user can see it, not only in the log.
                                d.logs.error = Some(format!("Couldn't open the log folder: {e}"));
                            }
                        }
                        cx.notify();
                    })),
            ),
        );
    div()
        .flex()
        .flex_col()
        .children(
            d.logs
                .error
                .clone()
                .map(|e| alert("log-error", e).pt_0().pb_3()),
        )
        .child(levels)
        .child(folder)
        .into_any_element()
}
