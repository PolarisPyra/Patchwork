//! The canvas's header and tabs.

use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::{Selectable as _, Sizable as _};

use gpui::{FontWeight, SharedString, div, prelude::*, px};
use patchwork_ui::text::highlight::file_label;
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_lg, fs_sm, radius, radius_sm, tabular_figures};
use patchwork_ui::text::{base_name, dir_name};
use patchwork_ui::icons::{download_icon, download_progress, icon};
use super::diff::Review;
use super::host::CanvasEvent;
use super::open_file::{Canvas, CanvasTab};

impl Canvas {
    fn file_navigation(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let git = patchwork_client::GitModel::read(cx);
        let files = &git.changes;
        if files.len() < 2
            || git.git_root.as_deref() != Some(self.root.as_str())
            || self.message.is_some()
            || self.since.is_some()
            || self.revision.is_some()
            || self.side != patchwork_client::local::core::source_control::DiffSide::All
            || !matches!(self.tab, CanvasTab::Diff | CanvasTab::Code)
        {
            return None;
        }
        let path = self.path.as_ref()?;
        let index = files.iter().position(|file| &file.path == path)?;
        let button = |id: &'static str, icon, label: &'static str, target: usize| {
            use quilt::Disableable as _;
            let destination = files[target].path.clone();
            patchwork_ui::button(id)
                .ghost()
                .small()
                .icon(icon)
                .accessibility_label(label)
                .disabled(self.draft.is_some() || self.editing.is_some())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.draft.is_none() && this.editing.is_none() {
                        this.host.open_change(&this.root, &destination, window, cx);
                    }
                }))
        };
        Some(
            div()
                .flex()
                .items_center()
                .flex_none()
                .child(button(
                    "previous-file",
                    IconName::CaretLeft,
                    "Previous changed file",
                    (index + files.len() - 1) % files.len(),
                ))
                .child(button(
                    "next-file",
                    IconName::CaretRight,
                    "Next changed file",
                    (index + 1) % files.len(),
                )),
        )
    }

    pub(super) fn header(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let browsing = self.active_tab() == CanvasTab::Browser;
        let page = self
            .browser
            .as_ref()
            .filter(|_| browsing)
            .map(|pane| pane.read(cx).page().clone())
            .unwrap_or_default();
        let name = if browsing {
            if page.title.is_empty() {
                "Browser".to_string()
            } else {
                page.title.clone()
            }
        } else {
            self.path
                .as_deref()
                .map_or("No file selected", base_name)
                .to_string()
        };
        // The page's address is in the browser's own field below.
        let subtitle = self.path.as_deref().filter(|_| !browsing).map(|path| {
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
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1p5()
            .flex_none()
            .min_w_0()
            .py_3()
            .px_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w(px(96.))
                    .children(self.file_navigation(cx))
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
                    ),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_1p5()
                    .min_w_0()
                    .max_w_full()
                    .when(review > 0, |d| {
                        d.child(
                            patchwork_ui::button("send-review")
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
                            && !browsing
                            && !patchwork_services::platform::ssh::is_remote(&self.root),
                        |d| {
                            let diff_snippet = (self.tab == CanvasTab::Diff)
                                .then(|| {
                                    let path = self.path.as_deref()?;
                                    let diff = self.diff.as_ref()?.as_ref().ok()?;
                                    (!diff.trim().is_empty())
                                        .then(|| format!("```diff\n# {path}\n{diff}\n```"))
                                })
                                .flatten();
                            d.when_some(diff_snippet, |d, snippet| {
                                d.child(
                                    patchwork_ui::button("canvas-add-diff-to-draft")
                                        .small()
                                        .accessibility_label("Add diff to draft")
                                        .child(icon(IconName::ChatText, 14.))
                                        .child("Add diff")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(CanvasEvent::AddSnippet(snippet.clone()));
                                        })),
                                )
                            })
                            .child(
                                patchwork_ui::button("open-in-editor")
                                    .small()
                                    .accessibility_label("Open in editor")
                                    .child(icon(IconName::ArrowSquareOut, 14.))
                                    .child("Open in editor")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.open_in_editor(cx)),
                                    ),
                            )
                            .child(
                                patchwork_ui::button("download-file")
                                    .small()
                                    .accessibility_label("Download")
                                    .child(download_icon(
                                        14.,
                                        download_progress(self.downloaded, cx),
                                    ))
                                    .child("Download")
                                    .on_click(cx.listener(|this, _, _, cx| this.download(cx))),
                            )
                        },
                    )
                    .child(
                        patchwork_ui::button("close-canvas")
                            .ghost()
                            .small()
                            .icon(IconName::X)
                            .accessibility_label("Close canvas")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(CanvasEvent::Close))),
                    ),
            )
    }

    pub(super) fn tabs(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = self.active_tab();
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
        let tabs = tab_list(
            self.path.is_some(),
            self.outside(),
            self.preview(),
            self.is_markdown(),
            diff_count,
        );
        let (fg, selected) = (t.text, t.bg_selected_muted);
        // Rounded rectangles, not the kit's segmented tabs: those fix their highlight's corners and
        // draw over any style given them. A light track holds one per tab; the shown one is darker
        // and in the text colour, the others muted. Holds its width while the controls beside it
        // change with the tab, so the tabs are never cut off.
        let bar = div()
            .id("canvas-tabs")
            .flex()
            .flex_wrap()
            .items_center()
            .min_w_0()
            .max_w_full()
            .gap_0p5()
            .p(px(3.))
            .rounded(px(radius()))
            .bg(t.bg_hover)
            .children(tabs.into_iter().map(|(id, label, count)| {
                let on = id == active;
                let aria = if count > 0 {
                    format!("{label} ({count})")
                } else {
                    label.to_string()
                };
                patchwork_ui::button(SharedString::from(format!("canvas-tab-{label}")))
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
                    .px_3()
                    .rounded(px(radius_sm()))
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
                        if id == CanvasTab::Code {
                            this.ensure_highlights(cx);
                        }
                        cx.notify();
                    }))
            }));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_1()
            .gap_y_1p5()
            .flex_none()
            .min_w_0()
            // The header above ends in the same space, so the tabs sit evenly between it and the
            // line below.
            .pb_3()
            .px_3()
            .border_b_1()
            .border_color(t.border)
            .child(bar)
            .when(active == CanvasTab::Markdown, |d| {
                let unsaved = self.markdown_unsaved(cx);
                d.child(div().ml_auto().child({
                    use quilt::Disableable as _;
                    patchwork_ui::button("save-markdown")
                        .small()
                        .accessibility_label("Save")
                        .disabled(!unsaved)
                        .label("Save")
                        .on_click(cx.listener(|this, _, _, cx| this.save_markdown(cx)))
                }))
            })
            .when(active == CanvasTab::Code && !self.outside(), |d| {
                let on = self.blame_on;
                d.child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .min_w_0()
                        .max_w_full()
                        .children(self.conflict_nav(t, cx))
                        .child(
                            patchwork_ui::button("toggle-blame")
                                .small()
                                .accessibility_label("Blame")
                                .toggled(on)
                                .when(on, |b| b.bg(selected).text_color(fg))
                                .child(icon(IconName::GitCommit, 14.))
                                .child("Blame")
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_blame(cx))),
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

/// The canvas's tabs in order, each with its label and the count its badge shows: none with no
/// file, only the preview for a file the canvas previews, Code for a file outside the project,
/// else Code, Diff and History, with Markdown first for a Markdown file. Browser always ends
/// the list.
fn tab_list(
    has_file: bool,
    outside: bool,
    preview: Option<CanvasTab>,
    markdown: bool,
    diff: usize,
) -> Vec<(CanvasTab, &'static str, usize)> {
    let preview_tab = |preview: CanvasTab| {
        (
            preview,
            match preview {
                CanvasTab::Image => "Image",
                CanvasTab::Pdf => "PDF",
                _ => "Video",
            },
            0,
        )
    };
    let markdown = markdown.then_some((CanvasTab::Markdown, "Markdown", 0));
    let mut tabs = match (has_file, preview) {
        (false, _) => Vec::new(),
        (true, Some(preview)) => vec![preview_tab(preview)],
        (true, None) if outside => markdown
            .into_iter()
            .chain([(CanvasTab::Code, "Code", 0)])
            .collect(),
        (true, None) => markdown
            .into_iter()
            .chain([
                (CanvasTab::Code, "Code", 0),
                (CanvasTab::Diff, "Diff", diff),
                (CanvasTab::History, "History", 0),
            ])
            .collect(),
    };
    tabs.push((CanvasTab::Browser, "Browser", 0));
    tabs
}
