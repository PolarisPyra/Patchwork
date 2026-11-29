//! Setup's last step: what was chosen, and where tasks run.

// Rust guideline compliant 2026-11-29

use patchwork_views_logos::agent_label;
use gpui::component::Sizable as _;
use gpui::component::description_list::{DescriptionItem, DescriptionList};
use gpui::base::{Radio, RadioGroup};
use gpui::{AnyElement, FontWeight, SharedString, div, prelude::*, px};

use super::{ImportResult, Onboarding};
use super::rows::{heading, picked};
use patchwork_design_theme::{fs_lg, radius, Theme};
use patchwork_design_icons::{Spinner, icon};

fn describe_import(imported: Option<ImportResult>) -> String {
    let Some(imported) = imported.filter(|i| i.chats > 0) else {
        return "None imported".into();
    };
    let plural = if imported.chats == 1 {
        "conversation"
    } else {
        "conversations"
    };
    let chats = format!("{} {plural}", imported.chats);
    if imported.projects == 0 {
        return format!("{chats} imported");
    }
    let plural = if imported.projects == 1 {
        "project"
    } else {
        "projects"
    };
    format!("{chats} imported into {} new {plural}", imported.projects)
}

pub fn ready_step(this: &Onboarding, t: &Theme, cx: &mut Context<Onboarding>) -> AnyElement {
    let agents = this
        .ordered_agents()
        .iter()
        .enumerate()
        .map(|(i, k)| {
            if i == 0 {
                format!("{} (default)", agent_label(*k))
            } else {
                agent_label(*k).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let project = this
        .settings
        .projects
        .iter()
        .find(|p| this.settings.window.active_project_id.as_deref() == Some(p.id.as_str()))
        .map_or_else(|| "None yet".to_string(), |p| p.name.clone());
    let rows = [
        ("Agents", agents),
        ("Conversations", describe_import(this.imported)),
        ("Project", project),
    ];
    let list = DescriptionList::new()
        .columns(1)
        .large()
        .label_width(px(160.))
        .children(
            rows.into_iter()
                .map(|(term, value)| DescriptionItem::new(term).value(value)),
        );
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(list)
        .child(runs_on(this, t, cx))
        .when(this.restarts(), |d| {
            d.child(
                div()
                    .text_color(t.text_muted)
                    .child("Patchwork restarts once to finish setting up the CLI it installed."),
            )
        })
        .into_any_element()
}

/// Where tasks run: this computer, or one of the SSH hosts in `~/.ssh/config`, which Add Project
/// then opens on. With no hosts, a greyed row says so, and the arrow keys still reach it so
/// keyboard users and agents can read it.
fn runs_on(this: &Onboarding, t: &Theme, cx: &mut Context<Onboarding>) -> impl IntoElement {
    let hosts = this.hosts.clone().unwrap_or_default();
    let current = this
        .settings
        .window
        .default_machine
        .clone()
        .filter(|d| hosts.contains(d));
    // The kit's unstyled radio carries the role, the checked state and the focus; the row
    // draws itself as a card. Tab stops on the picked place, and the arrow keys reach the rest.
    let option = |i: usize, label: &str, checked: bool| {
        Radio::new(SharedString::from(format!("setup-runs-on-{i}")))
            .accessibility_label(SharedString::from(label.to_string()))
            .checked(checked)
            .tab_stop(checked)
            .when_some(this.runs_on.get(i), Radio::track_focus)
            .flex()
            .w_full()
            .items_center()
            .gap_4()
            .rounded(px(radius()))
            .border_1()
            .p_4()
            .text_color(t.text)
    };
    let tile = |name: patchwork_design_icons::IconName| {
        div()
            .size_10()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius()))
            .bg(t.bg_selected_muted)
            .text_color(t.accent_text)
            .child(icon(name, 20.))
    };
    let label = |text: &str| {
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(fs_lg()))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text.to_string())
    };
    let hover = t.bg_hover;
    let choices = std::iter::once(None)
        .chain(hosts.iter().cloned().map(Some))
        .collect::<Vec<_>>();
    let rows = choices
        .iter()
        .enumerate()
        .map(|(i, machine)| {
            let checked = *machine == current;
            let name = machine.as_deref().unwrap_or("This computer");
            let pick = machine.clone();
            let row = option(i, name, checked)
                .child(tile(if machine.is_some() {
                    patchwork_design_icons::IconName::HardDrives
                } else {
                    patchwork_design_icons::IconName::Laptop
                }))
                .child(label(name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let pick = pick.clone();
                    this.save(|s| s.window.default_machine = pick, cx);
                }));
            if checked {
                picked(row, t).into_any_element()
            } else {
                row.border_color(t.border)
                    .hover(move |s| s.bg(hover))
                    .into_any_element()
            }
        })
        .collect::<Vec<_>>();
    // While ~/.ssh/config is read, the row says so, rather than "none" before the hosts arrive.
    let reading = this.hosts.is_none();
    let none = hosts.is_empty().then(|| {
        let text = if reading {
            "Looking for remote devices…"
        } else {
            "No remote devices available"
        };
        option(1, text, false)
            .border_color(t.border)
            .child(tile(patchwork_design_icons::IconName::HardDrives).opacity(0.6))
            .child(label(text).text_color(t.text_muted))
            .when(reading, |row| {
                row.child(Spinner::new().with_size(gpui::px(12.)).color(t.text_muted))
            })
    });
    div()
        .mt_2()
        .flex()
        .flex_col()
        .gap_4()
        .child(heading("Where tasks run"))
        .child(
            RadioGroup::new("setup-runs-on")
                .aria_label("Where tasks run")
                .flex()
                .flex_col()
                .gap_2()
                // Arrow keys pick the next or previous place, as in any radio group. With no
                // hosts they only move between the two rows.
                .on_key_down(
                    cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                        let step: isize = match e.keystroke.key.as_str() {
                            "left" | "up" => -1,
                            "right" | "down" => 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        if choices.len() == 1 {
                            let at = usize::from(
                                this.runs_on.get(1).is_some_and(|f| f.is_focused(window)),
                            );
                            if let Some(next) = this.runs_on.get(1 - at).cloned() {
                                window.focus(&next, cx);
                            }
                            return;
                        }
                        let current = this.settings.window.default_machine.clone();
                        let at = choices.iter().position(|c| *c == current).unwrap_or(0) as isize;
                        let len = choices.len() as isize;
                        let next = ((at + step + len) % len) as usize;
                        let pick = choices.get(next).cloned().flatten();
                        this.save(|s| s.window.default_machine = pick, cx);
                        if let Some(focus) = this.runs_on.get(next).cloned() {
                            window.focus(&focus, cx);
                        }
                    }),
                )
                .children(rows)
                .children(none),
        )
}

#[cfg(test)]
mod tests {
    use super::{ImportResult, describe_import};

    #[test]
    fn imports_are_described_in_words() {
        assert_eq!(describe_import(None), "None imported");
        assert_eq!(
            describe_import(Some(ImportResult {
                chats: 1,
                projects: 0
            })),
            "1 conversation imported"
        );
        assert_eq!(
            describe_import(Some(ImportResult {
                chats: 3,
                projects: 2
            })),
            "3 conversations imported into 2 new projects"
        );
    }
}
