//! Settings → About: the running version, the platform and the data folder, then where updating
//! stands and the action that moves it on, how often to look for a new version, and the notes of
//! the newest releases.

use patchwork_ui::icons::{icon, IconName};
use quilt::DescriptionList;
use quilt::button::{Button, ButtonVariants as _};
use quilt::Disableable as _;
use quilt::Sizable as _;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use gpui::{AnyElement, App, ElementId, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::MessageStatus;
use patchwork_client::local::core::updates::{ReleaseNotes, UpdateChannel, UpdateState, UpdateStatus};

use patchwork_ui::text::markdown::markdown;
use crate::settings::controls::{Section, anchored, minutes_stepper, token_row};
use crate::settings::{SettingsDialog, SettingsEvent};
use patchwork_ui::{font_mono, fs_md, fs_sm, fs_xs, tabular_figures, theme};

/// Reclaimable freelist threshold (16 MiB) at which Settings > About offers manual compaction.
const SHOW_COMPACT_RECLAIMABLE: u64 = 16 << 20;

#[derive(Clone, Debug)]
struct HealthReport {
    db_bytes: Option<u64>,
    db_reclaimable_bytes: u64,
    db_incremental_vacuum: bool,
    projects_total: usize,
    projects_missing: usize,
    chats_total: usize,
    chats_running: usize,
    chats_interrupted: usize,
    vault_locked: bool,
}

#[derive(Default)]
pub struct UpdatesState {
    open: Option<HashSet<String>>,
    opened_channel_version: Option<String>,
    health: Option<HealthReport>,
    health_loading: bool,
    compacting_db: bool,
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
) -> HealthReport {
    let storage = core.store().database_storage_stats();
    let db_bytes = storage.map(|s| s.file_bytes).or_else(|| {
        core.backgrounds_dir()
            .parent()
            .map(|dir| dir.join("patchwork.db"))
            .and_then(|path| std::fs::metadata(path).ok())
            .map(|meta| meta.len())
    });
    let db_reclaimable_bytes = storage.map_or(0, |s| s.reclaimable_bytes);
    let db_incremental_vacuum = storage.is_some_and(|s| s.incremental_vacuum);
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
        db_reclaimable_bytes,
        db_incremental_vacuum,
        projects_total: projects.len(),
        projects_missing,
        chats_total: chats.len(),
        chats_running,
        chats_interrupted,
        vault_locked: core.secret_needs_password(),
    }
}

impl SettingsDialog {
    fn compact_database(&mut self, cx: &mut Context<Self>) {
        if self.updates.compacting_db {
            return;
        }
        self.updates.compacting_db = true;
        self.error = None;
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { core.store().compact_database() })
                .await;
            let _ = this.update(cx, |d, cx| {
                d.updates.compacting_db = false;
                if let Err(error) = result {
                    d.error = Some(error.to_string());
                } else {
                    d.refresh_health(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh_health(&mut self, cx: &mut Context<Self>) {
        if self.updates.health_loading {
            return;
        }
        self.updates.health_loading = true;
        let core = Arc::clone(&self.core);
        let projects = self.settings.projects.clone();
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_spawn(async move { collect_health(&core, &projects) })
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
        .on_click(move |_, _, cx| patchwork_ui::open_url(&url, cx))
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
    let dev_build = cfg!(debug_assertions);
    let status = d.core.update_status();
    let failed = !dev_build && matches!(status.state, UpdateState::Failed { .. });
    // The newer release's notes, which an up-to-date copy has no use for.
    let notes = (!dev_build)
        .then_some(status.notes.as_ref())
        .flatten()
        .filter(|_| status.state != UpdateState::UpToDate);
    let channel_entry = (!dev_build && notes.is_none())
        .then_some(status.channel_notes.as_ref())
        .flatten()
        .filter(|channel| !releases().iter().any(|r| r.version == channel.version));
    let mut entries: Vec<(&str, String, &ReleaseNotes)> = Vec::new();
    if let Some(channel) = channel_entry {
        let label = match UpdateChannel::of_version_name(&channel.version) {
            UpdateChannel::Stable => String::new(),
            other => other.label().to_string(),
        };
        entries.push((channel.version.as_str(), label, &channel.notes));
    }
    for r in releases() {
        entries.push((r.version.as_str(), r.date.clone(), &r.notes));
    }
    let open = d.updates.open.get_or_insert_with(|| {
        entries
            .iter()
            .take(1)
            .map(|(version, _, _)| (*version).to_string())
            .collect()
    });
    if let Some(channel) = channel_entry
        && d.updates.opened_channel_version.as_deref() != Some(channel.version.as_str())
    {
        open.insert(channel.version.clone());
        d.updates.opened_channel_version = Some(channel.version.clone());
    }
    let list = div()
        .id("releases")
        .flex()
        .flex_col()
        .px_4()
        .py_1()
        .children(
            entries
                .into_iter()
                .enumerate()
                .map(|(i, (ver, date, notes))| {
                    let is_open = open.contains(ver);
                    let version = ver.to_string();
                    let header = div()
                        .id(("release", i))
                        .role(Role::Button)
                        .aria_expanded(is_open)
                        .aria_label(version.clone())
                        .tab_index(0)
                        .cursor_pointer()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_base()
                        .text_color(t.text)
                        .child(icon(
                            if is_open {
                                IconName::CaretDown
                            } else {
                                IconName::CaretRight
                            },
                            14.,
                        ))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(version.clone()),
                        )
                        .when(!date.is_empty(), |b| {
                            b.child(div().text_color(t.text_muted).child(date))
                        })
                        .on_click(cx.listener(move |d, _, _, cx| {
                            let expanded = d.updates.open.get_or_insert_with(HashSet::new);
                            if !expanded.remove(&version) {
                                expanded.insert(version.clone());
                            }
                            cx.notify();
                        }));
                    quilt::Collapsible::new()
                        .open(is_open)
                        .child(header)
                        .when(is_open, |section| {
                            section.content(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .pl_5()
                                    .pb_3()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .child(markdown(
                                        notes.text.clone(),
                                        format!("release-notes-{i}"),
                                    ))
                                    .children(
                                        notes
                                            .more
                                            .as_deref()
                                            .map(|url| read_more(("release-more", i), url, cx)),
                                    ),
                            )
                        })
                }),
        );
    let action = if dev_build {
        patchwork_ui::action_button("update-action")
            .disabled(true)
            .label("Check for updates")
    } else {
        match &status.state {
            UpdateState::Ready { .. } => patchwork_ui::action_button("update-action")
                .label("Restart to update")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::RestartToUpdate))),
            UpdateState::Available { .. } if status.can_install => {
                patchwork_ui::action_button("update-action")
                    .label("Download")
                    .on_click(cx.listener(|d, _, _, _| Arc::clone(&d.core).download_update()))
            }
            UpdateState::Available { .. } => patchwork_ui::action_button("update-action")
                .label("Download")
                .on_click(cx.listener(|d, _, _, cx| {
                    patchwork_ui::open_url(d.core.update_download_url(), cx);
                })),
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
                        b.on_click(cx.listener(|d, _, _, _| Arc::clone(&d.core).download_update()))
                    })
            }
        }
    };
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
    let open_data = data.clone();
    let about = Section::untitled().bare().child(
        DescriptionList::new()
            .columns(1)
            .large()
            .label_width(px(ABOUT_LABEL_W))
            .item(
                about_label("Version"),
                mono(patchwork_services::platform::VERSION.to_string()).into_any_element(),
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
                        patchwork_ui::icon_button(
                            "about-open-data",
                            IconName::FolderOpen,
                            "Open the data folder",
                            false,
                            cx,
                        )
                        .tooltip("Open data folder")
                        .on_click(move |_, _, cx| {
                            patchwork_ui::open_with_system(open_data.as_ref(), cx);
                        }),
                    )
                    .into_any_element(),
                1,
            ),
    );
    let health_section = {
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
            let show_compact = report.db_reclaimable_bytes >= SHOW_COMPACT_RECLAIMABLE
                || (!report.db_incremental_vacuum && report.db_reclaimable_bytes > 0);
            let db_value =
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(mono(db_summary))
                    .when(report.db_reclaimable_bytes >= 1 << 20, |el| {
                        el.child(div().text_size(px(fs_sm())).text_color(t.text_muted).child(
                            format!(
                                "· {} reclaimable",
                                format_bytes(report.db_reclaimable_bytes)
                            ),
                        ))
                    })
                    .when(show_compact, |el| {
                        el.child(
                            Button::new("compact-database")
                                .xsmall()
                                .ghost()
                                .label(if d.updates.compacting_db {
                                    "Compacting…"
                                } else {
                                    "Compact"
                                })
                                .disabled(d.updates.compacting_db)
                                .on_click(cx.listener(|d, _, _, cx| d.compact_database(cx))),
                        )
                    })
                    .into_any_element();
            let vault_summary = if report.vault_locked {
                "Locked"
            } else {
                "Unlocked"
            };
            DescriptionList::new()
                .columns(1)
                .large()
                .label_width(px(ABOUT_LABEL_W))
                .item(about_label("Database"), db_value, 1)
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
        Section::new("Health").bare().child(body)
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
                                        .child(if dev_build {
                                            "Updates are disabled in dev mode".into()
                                        } else {
                                            status_text(&status)
                                        }),
                                ),
                        )
                        .child(action),
                )
                .when(!dev_build, |section| {
                    section
                        .child(token_row("Update channel", &t).child(channel))
                        .child(
                            token_row("Check for updates every", &t).child(minutes_stepper(
                                "Check for updates every",
                                d.settings.updates.check_every_minutes,
                                &t,
                                |d, minutes, cx| {
                                    d.update(|s| s.updates.check_every_minutes = minutes, cx);
                                },
                                cx,
                            )),
                        )
                })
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
