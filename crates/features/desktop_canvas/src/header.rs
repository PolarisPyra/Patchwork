//! The canvas's header and tabs.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::clipboard::Clipboard;
use gpui::component::tab::{self, TabBar};
use gpui::{FontWeight, div, prelude::*, px};
use patchwork_model::chats::Message;
use patchwork_design_text::highlight::file_label;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_lg, fs_sm, fs_xs, radius_lg, tabular_figures};
use patchwork_design_text::{base_name, dir_name};
use patchwork_design_icons::icon;
use super::diff::Review;
use super::open_file::{Canvas, CanvasTab};

impl Canvas {
    pub(super) fn header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = self
            .path
            .as_deref()
            .map_or("No file selected", base_name)
            .to_string();
        let subtitle = self.path.as_deref().map(|path| {
            let dir = dir_name(path);
            let mut parts: Vec<String> = Vec::new();
            if !dir.is_empty() {
                parts.push(dir.to_string());
            }
            parts.push(file_label(path));
            if let Some(Ok(_)) = &self.file {
                parts.push(format!("{} lines", self.lines.len()));
            }
            parts.join(" · ")
        });
        let review = cx
            .try_global::<Review>()
            .map_or(0, |r| r.notes(&self.project_id).len());
        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_none()
            .py_3()
            .px_5()
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_none()
                    .size_9()
                    .rounded(px(radius_lg()))
                    .bg(t.bg_accent_soft)
                    .text_color(t.accent_text)
                    .child(icon(IconName::Code, 18.)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("canvas-name")
                            .text_size(px(fs_lg()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(name),
                    )
                    .children(subtitle.map(|s| {
                        div()
                            .truncate()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .font_features(tabular_figures())
                            .child(s)
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .when(review > 0, |d| {
                        d.child(
                            patchwork_design_theme::button("send-review")
                                .primary()
                                .small()
                                .accessibility_label(format!("Send review ({review})"))
                                .child(icon(IconName::ChatText, 14.))
                                .child(format!("Send review ({review})"))
                                .on_click(cx.listener(|this, _, _, cx| this.send_review(cx))),
                        )
                    })
                    .when(
                        self.path.is_some() && !patchwork_platform::ssh::is_remote(&self.root),
                        |d| {
                            d.child(
                                patchwork_design_theme::button("open-in-editor")
                                    .small()
                                    .accessibility_label("Open in editor")
                                    .child(icon(IconName::ArrowSquareOut, 14.))
                                    .child("Open in editor")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_in_editor(cx)),
                                    ),
                            )
                            .when_some(
                                self.file.as_ref().and_then(|f| f.as_ref().ok()).cloned(),
                                |d, content| {
                                    d.child(
                                        Clipboard::new("copy-file")
                                            .small()
                                            .label("Copy")
                                            .accessibility_label("Copy")
                                            .value(content),
                                    )
                                },
                            )
                        },
                    )
                    .child(
                        patchwork_design_theme::button("close-canvas")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label("Close canvas")
                            .tooltip("Close canvas")
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    ),
            )
    }

    pub(super) fn tabs(
        &self,
        message: Option<&Message>,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let active = self.active_tab();
        let plan = message.map_or(0, |m| m.plan.len());
        let change = self.change(cx);
        let diff_count = if self.turn(cx).is_some() {
            match &self.diff {
                Some(Ok(diff)) => diff
                    .lines()
                    .filter(|l| {
                        (l.starts_with('+') || l.starts_with('-'))
                            && !l.starts_with("+++ ")
                            && !l.starts_with("--- ")
                    })
                    .count(),
                _ => 0,
            }
        } else {
            change.map_or(0, |c| (c.additions + c.deletions) as usize)
        };
        let tabs = tab_list(self.path.is_some(), self.preview(), plan, diff_count);
        let ids: Vec<CanvasTab> = tabs.iter().map(|(id, _, _)| *id).collect();
        let (fg, selected) = (t.text, t.bg_selected_muted);
        // Holds its width while the controls beside it change with the tab, so the tabs and
        // the sliding pill are never cut off.
        let bar = TabBar::new("canvas-tabs")
            .pill()
            .small()
            .flex_none()
            .when_some(
                ids.iter().position(|id| *id == active),
                TabBar::selected_index,
            )
            .children(tabs.into_iter().map(|(_, label, count)| {
                let aria = if count > 0 {
                    format!("{label} ({count})")
                } else {
                    label.to_string()
                };
                tab::Tab::new()
                    .label(label)
                    .aria_label(aria)
                    // The count reads as part of the label, inside the tab's padding, and takes
                    // the label's colour as the pill slides under it.
                    .when(count > 0, |tab| {
                        tab.child(
                            div()
                                .ml_1p5()
                                .text_size(px(fs_xs()))
                                .font_features(tabular_figures())
                                .opacity(0.75)
                                .child(count.to_string()),
                        )
                    })
            }))
            .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                let Some(&id) = ids.get(*ix) else {
                    return;
                };
                this.tab = id;
                if id == CanvasTab::History && this.history.is_none() {
                    this.load_history(false, cx);
                }
                cx.notify();
            }));
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_none()
            .h_10()
            .px_3()
            .border_b_1()
            .border_color(t.border)
            .child(bar)
            .when(active == CanvasTab::Code, |d| {
                let on = self.blame_on;
                d.child(div().ml_auto().children(self.conflict_nav(t, cx)))
                    .child(
                        patchwork_design_theme::button("toggle-blame")
                            .small()
                            .accessibility_label("Blame")
                            .toggled(on)
                            .when(on, |b| b.bg(selected).text_color(fg))
                            .child(icon(IconName::GitCommit, 14.))
                            .child("Blame")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_blame(cx))),
                    )
            })
            .when(active == CanvasTab::Diff, |d| {
                d.child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_none()
                        .gap_1()
                        .child(
                            patchwork_design_theme::button("previous-change")
                                .ghost()
                                .small()
                                .icon(IconName::CaretUp)
                                .accessibility_label("Previous change")
                                .tooltip("Previous change")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.jump_to_change(-1, cx)),
                                ),
                        )
                        .child(
                            patchwork_design_theme::button("next-change")
                                .ghost()
                                .small()
                                .icon(IconName::CaretDown)
                                .accessibility_label("Next change")
                                .tooltip("Next change")
                                .on_click(cx.listener(|this, _, _, cx| this.jump_to_change(1, cx))),
                        ),
                )
            })
    }

    /// The file's entry in the project's uncommitted changes.
    pub(super) fn change(
        &self,
        cx: &Context<Self>,
    ) -> Option<patchwork_client::local::core::source_control::FileChange> {
        let path = self.path.as_ref()?;
        self.host.change(path, cx)
    }
}

/// The canvas's tabs in order, each with its label and the count its badge shows: only Plan with
/// no file, Plan and the preview for a file the canvas previews, else Plan, Code, Diff and History.
fn tab_list(
    has_file: bool,
    preview: Option<CanvasTab>,
    plan: usize,
    diff: usize,
) -> Vec<(CanvasTab, &'static str, usize)> {
    match (has_file, preview) {
        (false, _) => vec![(CanvasTab::Plan, "Plan", plan)],
        (true, Some(preview)) => vec![
            (CanvasTab::Plan, "Plan", plan),
            (
                preview,
                match preview {
                    CanvasTab::Image => "Image",
                    CanvasTab::Pdf => "PDF",
                    _ => "Video",
                },
                0,
            ),
        ],
        (true, None) => vec![
            (CanvasTab::Plan, "Plan", plan),
            (CanvasTab::Code, "Code", 0),
            (CanvasTab::Diff, "Diff", diff),
            (CanvasTab::History, "History", 0),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::{CanvasTab, tab_list};

    #[test]
    fn no_file_shows_only_the_plan() {
        assert_eq!(
            tab_list(false, None, 3, 9),
            vec![(CanvasTab::Plan, "Plan", 3)]
        );
    }

    #[test]
    fn a_previewed_file_shows_its_preview_after_the_plan() {
        let tabs = tab_list(true, Some(CanvasTab::Pdf), 0, 9);
        assert_eq!(
            tabs,
            vec![(CanvasTab::Plan, "Plan", 0), (CanvasTab::Pdf, "PDF", 0)]
        );
    }

    #[test]
    fn a_code_file_counts_its_diff_on_the_diff_tab() {
        let tabs = tab_list(true, None, 1, 7);
        let ids: Vec<_> = tabs.iter().map(|(id, _, _)| *id).collect();
        assert_eq!(
            ids,
            [
                CanvasTab::Plan,
                CanvasTab::Code,
                CanvasTab::Diff,
                CanvasTab::History
            ]
        );
        assert_eq!(tabs[2].2, 7);
    }
}
