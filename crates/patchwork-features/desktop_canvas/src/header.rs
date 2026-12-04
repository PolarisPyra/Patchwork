//! The canvas's header and tabs.

// Rust guideline compliant 2026-11-28

use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::component::{Selectable as _, Sizable as _};
use gpui::component::clipboard::Clipboard;

use gpui::{FontWeight, SharedString, div, prelude::*, px};
use patchwork_model::chats::Message;
use patchwork_design_theme::text::highlight::file_label;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, fs_lg, fs_sm, radius_lg, tabular_figures};
use patchwork_design_theme::text::{base_name, dir_name};
use patchwork_design_theme::icons::icon;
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
                        self.path.is_some()
                            && !patchwork_services::platform::ssh::is_remote(&self.root),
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
        let (fg, selected) = (t.text, t.bg_selected_muted);
        // Pills, not the kit's segmented tabs: those fix their highlight's corners and draw over
        // any style given them. A light track holds a pill per tab; the shown one is darker and
        // in the text colour, the others muted. Holds its width while the controls beside it
        // change with the tab, so the tabs are never cut off.
        let bar = div()
            .id("canvas-tabs")
            .flex()
            .items_center()
            .flex_none()
            .gap_0p5()
            .p(px(3.))
            .rounded_full()
            .bg(t.bg_hover)
            .children(tabs.into_iter().map(|(id, label, count)| {
                let on = id == active;
                let aria = if count > 0 {
                    format!("{label} ({count})")
                } else {
                    label.to_string()
                };
                patchwork_design_theme::button(SharedString::from(format!("canvas-tab-{label}")))
                    // Pressed, a tab takes the shown tab's pill rather than the kit's blue.
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .foreground(t.text_muted)
                            .hover(t.bg_hover)
                            .active(t.bg_app),
                    )
                    .accessibility_label(aria)
                    .toggled(on)
                    // Selected, so the kit leaves the shown tab's pill as it is under the
                    // pointer. The button sets its own hover style; a second one panics.
                    .selected(on)
                    .h(px(26.))
                    .px_4()
                    .rounded_full()
                    .text_sm()
                    .text_color(if on { t.text } else { t.text_muted })
                    .when(on, |b| b.bg(t.bg_app).shadow_xs())
                    // The count reads as part of the label, at its size and colour, so it sits
                    // on the label's line rather than above it.
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .child(label)
                            .when(count > 0, |d| {
                                d.child(
                                    div()
                                        .ml_1p5()
                                        .font_features(tabular_figures())
                                        .child(count.to_string()),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = id;
                        if id == CanvasTab::History && this.history.is_none() {
                            this.load_history(false, cx);
                        }
                        cx.notify();
                    }))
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
