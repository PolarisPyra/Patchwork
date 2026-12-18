//! Settings → About: the running version, the platform and the data folder, then where updating
//! stands and the action that moves it on, how often to look for a new version, and the notes of
//! the newest releases.

use gpui::component::accordion::Accordion;
use patchwork_ui::Clipboard;
use gpui::component::description_list::DescriptionList;
use quilt::button::{Button, ButtonVariants as _};
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui::{AnyElement, App, ElementId, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::MessageStatus;
use patchwork_client::local::core::updates::{ReleaseNotes, UpdateChannel, UpdateState, UpdateStatus};

use patchwork_ui::text::markdown::markdown;
use crate::settings::controls::{Section, anchored, minutes_stepper, token_row};
use crate::settings::{SettingsDialog, SettingsEvent};
use patchwork_ui::{font_mono, fs_md, fs_sm, fs_xs, tabular_figures, theme};

#[derive(Clone, Debug)]
struct HealthReport {
    db_bytes: Option<u64>,
    projects_total: usize,
    projects_missing: usize,
    chats_total: usize,
    chats_running: usize,
    chats_interrupted: usize,
    vault_locked: bool,
    agents_configured: usize,
    agents_disconnected: usize,
}

#[derive(Default)]
pub struct UpdatesState {
    open: Option<HashSet<String>>,
    health: Option<HealthReport>,
    health_loading: bool,
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        let tenths = (bytes * 10) >> 10;
        format!("{}.{} KB", tenths / 10, tenths % 10)
    } else {
        let tenths = (bytes * 10) >> 20;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    }
}

fn collect_health(
    core: &patchwork_client::local::core::Core,
    projects: &[patchwork_client::local::core::projects::Project],
    agents_configured: usize,
    agents_disconnected: usize,
) -> HealthReport {
    let db_bytes = core
        .backgrounds_dir()
        .parent()
        .map(|dir| dir.join("patchwork.db"))
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| meta.len());
    let projects_missing = projects
        .iter()
        .filter(|project| project.host().is_none() && !Path::new(&project.path).exists())
        .count();
    let chats = core.list_chats();
    let chats_running = chats
        .iter()
        .filter(|chat| {
            chat.messages
                .iter()
                .any(|message| message.status == MessageStatus::Streaming)
        })
        .count();
    let chats_interrupted = chats
        .iter()
        .filter(|chat| chat.interrupted_reply().is_some())
        .count();
    HealthReport {
        db_bytes,
        projects_total: projects.len(),
        projects_missing,
        chats_total: chats.len(),
        chats_running,
        chats_interrupted,
        vault_locked: core.secret_needs_password(),
        agents_configured,
        agents_disconnected,
    }
}

fn redacted_diagnostics(report: &HealthReport, status: &UpdateStatus) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "App: {}", version_copy_text());
    let _ = writeln!(
        out,
        "Database: {}",
        report
            .db_bytes
            .map_or_else(|| "unavailable".to_string(), format_bytes)
    );
    let _ = writeln!(
        out,
        "Projects: {} ({} missing local folders)",
        report.projects_total, report.projects_missing
    );
    let _ = writeln!(
        out,
        "Chats: {} ({} running, {} interrupted)",
        report.chats_total, report.chats_running, report.chats_interrupted
    );
    let _ = writeln!(
        out,
        "Vault: {}",
        if report.vault_locked {
            "locked"
        } else {
            "unlocked"
        }
    );
    let _ = writeln!(
        out,
        "Agents: {} enabled ({} disconnected)",
        report.agents_configured, report.agents_disconnected
    );
    let _ = writeln!(out, "Updates: {}", status_text(status));
    out
}

impl SettingsDialog {
    fn refresh_health(&mut self, cx: &mut Context<Self>) {
        if self.updates.health_loading {
            return;
        }
        self.updates.health_loading = true;
        let core = Arc::clone(&self.core);
        let projects = self.settings.projects.clone();
        let agents_configured = self.settings.agents.len();
        let agents_disconnected = self.settings.disconnected_agents.len();
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_spawn(async move {
                    collect_health(&core, &projects, agents_configured, agents_disconnected)
                })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.updates.health = Some(report);
                d.updates.health_loading = false;
                cx.notify();
            });
        })
        .detach();
    }
}

/// How wide the About list's names are: room for "Data folder" with the list's padding.
const ABOUT_LABEL_W: f32 = 160.;

/// A name in the About list, which a search for it scrolls to and lights.
fn about_label(name: &'static str) -> AnyElement {
    anchored(div().id(SharedString::new_static(name)), name)
        .child(name)
        .into_any_element()
}

/// The versions of the releases at `opened`, places in the list of releases.
fn open_versions(opened: &[usize]) -> HashSet<String> {
    versions_at(releases(), opened)
}

/// The versions of `all` at the places `opened`; a place past the end is skipped.
fn versions_at(all: &[Release], opened: &[usize]) -> HashSet<String> {
    opened
        .iter()
        .filter_map(|&i| all.get(i).map(|r| r.version.clone()))
        .collect()
}

/// The diagnostic version string the Version row's Copy button copies.
fn version_copy_text() -> String {
    let caps = patchwork_client::Capabilities::current();
    format!(
        "Patchwork {} ({} · {}, cap v{} min v{}, features {:#x})",
        patchwork_services::platform::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH,
        caps.current.0,
        caps.min.0,
        caps.effective_features().bits(),
    )
}

/// Where updating stands, in one line.
fn status_text(status: &UpdateStatus) -> String {
    match &status.state {
        UpdateState::Idle if status.can_install => "Updates download when you choose".into(),
        UpdateState::Idle => "This copy can't install updates".into(),
        UpdateState::Checking => "Checking for updates…".into(),
        UpdateState::UpToDate => "Up to date".into(),
        UpdateState::Available { version } => format!("Patchwork {version} is available"),
        UpdateState::Downloading {
            version,
            downloaded,
            total,
        } => {
            let progress = match total {
                Some(total) if *total > 0 => format!("{}%", downloaded * 100 / total),
                // Tenths of a MiB.
                Some(_) | None => {
                    let tenths = (downloaded * 10) >> 20;
                    format!("{}.{} MB", tenths / 10, tenths % 10)
                }
            };
            format!("Downloading Patchwork {version} · {progress}")
        }
        UpdateState::Ready { version } => {
            format!("Patchwork {version} is installed. Restart to use it.")
        }
        UpdateState::Failed { message } => message.clone(),
    }
}

/// A release's section of CHANGELOG.md, its `## [0.2.0] - 2026-01-02` heading read as
/// `## 0.2.0 · 2026-01-02`.
fn release_notes(section: &str) -> String {
    let Some(rest) = section.strip_prefix("## [") else {
        return section.to_string();
    };
    match rest.split_once("] - ") {
        Some((version, rest)) if !version.contains('\n') => format!("## {version} · {rest}"),
        _ => section.to_string(),
    }
}

struct Release {
    version: String,
    date: String,
    notes: ReleaseNotes,
}

/// The link under notes that leave changes out, to the release's page.
fn read_more(id: impl Into<ElementId>, url: &str, cx: &App) -> Button {
    let url = url.to_string();
    patchwork_ui::button(id)
        .text()
        .cursor_pointer()
        .role(Role::Link)
        .accessibility_label("Read more")
        .group("read-more")
        .mt_1p5()
        .child(
            div()
                .text_size(px(fs_md()))
                .text_color(theme(cx).accent_text)
                .group_hover("read-more", gpui::Styled::underline)
                .child("Read more"),
        )
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// The newest three releases in CHANGELOG.md as it was when this copy was built, newest first.
fn releases() -> &'static [Release] {
    static RELEASES: OnceLock<Vec<Release>> = OnceLock::new();
    RELEASES.get_or_init(|| {
        include_str!("../../../../CHANGELOG.md")
            .split("\n## [")
            .skip(1)
            .take(3)
            .map(|section| {
                let (heading, notes) = section.split_once('\n').unwrap_or((section, ""));
                let (version, rest) = heading.split_once(']').unwrap_or((heading, ""));
                Release {
                    version: version.to_string(),
                    date: rest.trim_start_matches(" - ").trim().to_string(),
                    notes: patchwork_client::local::core::updates::notes(version, notes),
                }
            })
            .collect()
    })
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut gpui::Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let current = d.core.update_channel();
    let channel = d.select(
        "update-channel",
        "Update channel",
        current.label(),
        UpdateChannel::ALL
            .into_iter()
            .map(|channel| (channel, channel.label().into()))
            .collect(),
        &current,
        |d, selected, cx| {
            if let Err(message) = d.core.select_update_channel(selected) {
                patchwork_client::AppState::set_error(cx, Some(message));
            }
            cx.notify();
        },
        window,
        cx,
    );
    let t = *theme(cx);
    if d.updates.health.is_none() && !d.updates.health_loading {
        d.refresh_health(cx);
    }
    let open = d.updates.open.get_or_insert_with(|| {
        releases()
            .iter()
            .take(1)
            .map(|r| r.version.clone())
            .collect()
    });
    let list = releases().iter().enumerate().fold(
        Accordion::new("releases").multiple(true).bordered(false),
        |list, (i, r)| {
            let is_open = open.contains(&r.version);
            list.item(|item| {
                item.open(is_open)
                    .title_style(gpui::StyleRefinement::default().cursor_pointer())
                    .title(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_base()
                            .text_color(t.text)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(r.version.clone()),
                            )
                            .when(!r.date.is_empty(), |b| {
                                b.child(div().text_color(t.text_muted).child(r.date.clone()))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .child(markdown(r.notes.text.clone(), format!("release-notes-{i}")))
                            .children(
                                r.notes
                                    .more
                                    .as_deref()
                                    .map(|url| read_more(("release-more", i), url, cx)),
                            ),
                    )
            })
        },
    );
    let dialog = cx.entity().downgrade();
    let list = list.large().on_toggle_click(move |opened, _, cx| {
        let opened = open_versions(opened);
        let _ = dialog.update(cx, |d, cx| {
            d.updates.open = Some(opened);
            cx.notify();
        });
    });
    let status = d.core.update_status();
    let failed = matches!(status.state, UpdateState::Failed { .. });
    let action = match &status.state {
        UpdateState::Ready { .. } => patchwork_ui::action_button("update-action")
            .label("Restart to update")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::RestartToUpdate))),
        UpdateState::Available { .. } if status.can_install => {
            patchwork_ui::action_button("update-action")
                .label("Download")
                .on_click(cx.listener(|d, _, _, _| Arc::clone(&d.core).check_for_updates()))
        }
        UpdateState::Available { .. } => patchwork_ui::action_button("update-action")
            .label("Download")
            .on_click(cx.listener(|d, _, _, cx| cx.open_url(d.core.update_download_url()))),
        UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate
        | UpdateState::Downloading { .. }
        | UpdateState::Failed { .. } => {
            let working = matches!(
                status.state,
                UpdateState::Checking | UpdateState::Downloading { .. }
            );
            // The label stays put while checking, so the button keeps its width; the spinner
            // says it's working.
            patchwork_ui::action_button("update-action")
                .loading(status.state == UpdateState::Checking)
                .disabled(working)
                .label("Check for updates")
                .when(!working, |b| {
                    b.on_click(cx.listener(|d, _, _, _| Arc::clone(&d.core).check_for_updates()))
                })
        }
    };
    // The newer release's notes, which an up-to-date copy has no use for.
    let notes = status
        .notes
        .as_ref()
        .filter(|_| status.state != UpdateState::UpToDate);
    let data = d
        .core
        .backgrounds_dir()
        .parent()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mono = |text: String| {
        div()
            .min_w_0()
            .max_w(px(280.))
            .truncate()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(text)
    };
    let (copy_data, open_data) = (data.clone(), data.clone());
    let about = Section::untitled().bare().child(
        DescriptionList::new()
            .columns(1)
            .large()
            .label_width(px(ABOUT_LABEL_W))
            .item(
                about_label("Version"),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(mono(patchwork_services::platform::VERSION.to_string())),
                    )
                    .child(
                        Clipboard::new("about-copy-version")
                            .small()
                            .label("Copy")
                            .accessibility_label("Copy the version info")
                            .value(version_copy_text()),
                    )
                    .into_any_element(),
                1,
            )
            .item(
                about_label("Platform"),
                mono(format!(
                    "{} · {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                ))
                .into_any_element(),
                1,
            )
            .item(
                about_label("Data folder"),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child({
                        div()
                            .id("about-data-path")
                            .min_w_0()
                            .flex_1()
                            .child(mono(data))
                    })
                    .child(
                        Clipboard::new("about-copy-data")
                            .small()
                            .label("Copy")
                            .accessibility_label("Copy the data folder")
                            .value(copy_data),
                    )
                    .child(
                        patchwork_ui::action_button("about-open-data")
                            .accessibility_label("Open the data folder")
                            .child("Open")
                            .on_click(move |_, _, cx| cx.open_with_system(open_data.as_ref())),
                    )
                    .into_any_element(),
                1,
            ),
    );
    let health_section = {
        let mut actions = div().flex().items_center().gap_2();
        if let Some(report) = &d.updates.health {
            actions = actions.child(
                Clipboard::new("about-copy-diagnostics")
                    .small()
                    .label("Copy diagnostics")
                    .accessibility_label("Copy redacted diagnostics")
                    .value(redacted_diagnostics(report, &status)),
            );
        }
        actions = actions.child(
            patchwork_ui::action_button("about-refresh-health")
                .loading(d.updates.health_loading)
                .disabled(d.updates.health_loading)
                .accessibility_label("Refresh application health")
                .label("Refresh")
                .on_click(cx.listener(|d, _, _, cx| d.refresh_health(cx))),
        );
        let body = if let Some(report) = &d.updates.health {
            let project_summary = if report.projects_missing > 0 {
                format!(
                    "{} configured · {} missing",
                    report.projects_total, report.projects_missing
                )
            } else {
                format!("{} configured", report.projects_total)
            };
            let mut chat_parts = vec![format!("{} total", report.chats_total)];
            if report.chats_running > 0 {
                chat_parts.push(format!("{} running", report.chats_running));
            }
            if report.chats_interrupted > 0 {
                chat_parts.push(format!("{} interrupted", report.chats_interrupted));
            }
            let db_summary = report
                .db_bytes
                .map_or_else(|| "Unavailable".to_string(), format_bytes);
            let vault_summary = if report.vault_locked {
                "Locked"
            } else {
                "Unlocked"
            };
            DescriptionList::new()
                .columns(1)
                .large()
                .label_width(px(ABOUT_LABEL_W))
                .item(
                    about_label("Database"),
                    mono(db_summary).into_any_element(),
                    1,
                )
                .item(
                    about_label("Projects"),
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(if report.projects_missing > 0 {
                            t.danger
                        } else {
                            t.text_muted
                        })
                        .child(project_summary)
                        .into_any_element(),
                    1,
                )
                .item(
                    about_label("Chats"),
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(chat_parts.join(" · "))
                        .into_any_element(),
                    1,
                )
                .item(
                    about_label("Vault"),
                    div()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(vault_summary)
                        .into_any_element(),
                    1,
                )
                .into_any_element()
        } else {
            patchwork_ui::loading_row("Checking application health…", &t).into_any_element()
        };
        Section::new("Health").bare().action(actions).child(body)
    };
    div()
        .flex()
        .flex_col()
        .child(about)
        .child(health_section)
        .child(
            Section::new("Updates")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_2p5()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                                    "Patchwork {}",
                                    patchwork_services::platform::VERSION
                                )))
                                // Always there, so the row keeps its height as checking starts
                                // and ends, and "Up to date" shows once it has.
                                .child(
                                    div()
                                        .id("update-status")
                                        .role(if failed { Role::Alert } else { Role::Status })
                                        .text_size(px(fs_sm()))
                                        .text_color(if failed { t.danger } else { t.text_muted })
                                        // The download's percentage ticks in place.
                                        .font_features(tabular_figures())
                                        .child(status_text(&status)),
                                ),
                        )
                        .child(action),
                )
                .child(token_row("Update channel", &t).child(channel))
                .child(
                    token_row("Check for updates every", &t).child(minutes_stepper(
                        "Check for updates every",
                        d.settings.updates.check_every_minutes,
                        &t,
                        |d, minutes, cx| d.update(|s| s.updates.check_every_minutes = minutes, cx),
                        cx,
                    )),
                )
                .children(notes.map(|notes| {
                    div()
                        .px_4()
                        .pt_1()
                        .pb_3()
                        .flex()
                        .flex_col()
                        .items_start()
                        .child(markdown(release_notes(&notes.text), "update-notes"))
                        .children(
                            notes
                                .more
                                .as_deref()
                                .map(|url| read_more("update-more", url, cx)),
                        )
                })),
        )
        .child(Section::new("Release notes").child(list))
        .into_any_element()
}
