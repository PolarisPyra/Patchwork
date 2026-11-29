//! Settings → About: the running version, the platform and the data folder, then where updating
//! stands and the action that moves it on, how often to look for a new version, and the notes of
//! the newest releases.

// Rust guideline compliant 2026-10-09

use gpui::component::accordion::Accordion;
use gpui::component::clipboard::Clipboard;
use gpui::component::description_list::DescriptionList;
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use gpui::{AnyElement, App, ElementId, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::updates::{RELEASES_URL, ReleaseNotes, UpdateState, UpdateStatus};

use patchwork_design_text::markdown::{Markdown, markdown};
use crate::settings::controls::{Section, anchored, minutes_stepper, token_row};
use crate::settings::{SettingsDialog, SettingsEvent};
use patchwork_design_theme::{font_mono, fs_md, fs_sm, fs_xs, theme};

/// The releases opened, by version; None until the pane first draws, which opens the newest.
#[derive(Default)]
pub struct UpdatesState {
    open: Option<HashSet<String>>,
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

/// Where updating stands, in one line.
fn status_text(status: &UpdateStatus) -> String {
    match &status.state {
        UpdateState::Idle if status.can_install => "Updates install on their own".into(),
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

/// Release notes as markdown, without the top margin a leading heading keeps: the row above
/// already spaces them.
fn notes_markdown(text: &str, key: impl Into<SharedString>) -> Markdown {
    markdown(text.to_owned(), key).when(text.starts_with('#'), |d| d.mt(px(-12.)))
}

/// The link under notes that leave changes out, to the release's page.
fn read_more(id: impl Into<ElementId>, url: &str, cx: &App) -> Button {
    let url = url.to_string();
    Button::new(id)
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
        include_str!("../../../../../CHANGELOG.md")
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

pub fn render(d: &mut SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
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
                            .child(notes_markdown(&r.notes.text, format!("release-notes-{i}")))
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
        UpdateState::Ready { .. } => Button::new("update-action")
            .small()
            .label("Restart to update")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::RestartToUpdate))),
        UpdateState::Available { .. } => Button::new("update-action")
            .small()
            .label("Download")
            .on_click(|_, _, cx| cx.open_url(RELEASES_URL)),
        UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate
        | UpdateState::Downloading { .. }
        | UpdateState::Failed { .. } => {
            let working = matches!(
                status.state,
                UpdateState::Checking | UpdateState::Downloading { .. }
            );
            let label = if status.state == UpdateState::Checking {
                "Checking…"
            } else {
                "Check for updates"
            };
            Button::new("update-action")
                .small()
                .loading(status.state == UpdateState::Checking)
                .disabled(working)
                .label(label)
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
                mono(patchwork_platform::VERSION.to_string()).into_any_element(),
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
                    .child(div().min_w_0().flex_1().child(mono(data)))
                    .child(
                        Clipboard::new("about-copy-data")
                            .small()
                            .label("Copy")
                            .accessibility_label("Copy the data folder")
                            .value(copy_data),
                    )
                    .child(
                        Button::new("about-open-data")
                            .small()
                            .accessibility_label("Open the data folder")
                            .child("Open")
                            .on_click(move |_, _, cx| cx.open_with_system(open_data.as_ref())),
                    )
                    .into_any_element(),
                1,
            ),
    );
    div()
        .flex()
        .flex_col()
        .child(about)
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
                                .child(
                                    div().font_weight(FontWeight::SEMIBOLD).child(format!(
                                        "Patchwork {}",
                                        patchwork_platform::VERSION
                                    )),
                                )
                                .when(
                                    !matches!(
                                        status.state,
                                        UpdateState::Idle | UpdateState::UpToDate
                                    ),
                                    |col| {
                                        col.child(
                                            div()
                                                .id("update-status")
                                                .role(if failed {
                                                    Role::Alert
                                                } else {
                                                    Role::Status
                                                })
                                                .text_size(px(fs_sm()))
                                                .text_color(if failed {
                                                    t.danger
                                                } else {
                                                    t.text_muted
                                                })
                                                .child(status_text(&status)),
                                        )
                                    },
                                ),
                        )
                        .child(action),
                )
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
                        .child(notes_markdown(&release_notes(&notes.text), "update-notes"))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            date: String::new(),
            notes: ReleaseNotes {
                text: String::new(),
                more: None,
            },
        }
    }

    #[test]
    fn the_opened_places_name_their_releases() {
        let all = [release("3.0"), release("2.0"), release("1.0")];
        let opened = versions_at(&all, &[0, 2]);
        assert_eq!(opened, HashSet::from(["3.0".to_owned(), "1.0".to_owned()]));
    }

    #[test]
    fn a_place_past_the_end_opens_nothing() {
        let all = [release("1.0")];
        assert!(versions_at(&all, &[4]).is_empty());
        assert!(versions_at(&all, &[]).is_empty());
    }
}
