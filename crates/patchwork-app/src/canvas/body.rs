//! The canvas's body: the diff, the code, or the plan, and its footer.

use patchwork_ui::text_tooltip;
use gpui::component::Colorize as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::empty::{
    Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle,
};
use patchwork_ui::icons::Spinner;
use std::path::PathBuf;
use gpui::{
    AnyElement, FontWeight, ListHorizontalSizingBehavior, ObjectFit, Role, SharedString,
    StyledText, div, img, Window, prelude::*, px, relative, uniform_list,
};
use patchwork_domain::chats::{Message, StepStatus};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_md, fs_sm, Theme, tabular_figures, theme};
use patchwork_ui::text::base_name;
use patchwork_ui::icons::icon;
use super::open_file::{Canvas, CanvasTab};

impl Canvas {
    /// A PDF's pages one under another, or why they could not be drawn, with a way to open it
    /// elsewhere.
    fn pdf_view(&self, path: &str, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let name = base_name(path).to_string();
        let open = self
            .media
            .as_ref()
            .map(|m| PathBuf::from(&m.absolute))
            .map(|file| {
                patchwork_ui::button("open-pdf")
                    .small()
                    .accessibility_label(format!("Open {name} in the default app"))
                    .child("Open in default app")
                    .on_click(move |_, _, cx| cx.open_with_system(&file))
            });
        match &self.pdf {
            None => centered(div())
                .id("pdf-loading")
                .role(Role::Status)
                .aria_label(format!("Drawing {name}"))
                .child(Spinner::new().with_size(gpui::px(18.)).color(t.text_subtle))
                .into_any_element(),
            Some(Err(e)) => centered(div())
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .id("pdf-error")
                        .role(Role::Alert)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .max_w(px(420.))
                        .text_center()
                        .child(
                            div()
                                .text_color(t.danger)
                                .child(format!("Couldn't draw the pages of {name}.")),
                        )
                        .child(div().text_color(t.text_muted).child(e.clone())),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            patchwork_ui::button("pdf-retry")
                                .small()
                                .label("Retry")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    // The spinner holds the place while the pages are drawn again.
                                    this.pdf = None;
                                    this.load_now(cx);
                                    cx.notify();
                                })),
                        )
                        .children(open),
                )
                .into_any_element(),
            Some(Ok(pages)) => {
                let count = pages.len();
                div()
                    .id("canvas-pdf")
                    .role(Role::List)
                    .aria_label(name.clone())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.body)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .p_4()
                    .children(pages.iter().enumerate().map(|(i, page)| {
                        img(page.clone())
                            .id(("pdf-page", i))
                            .role(Role::Image)
                            .aria_label(format!("Page {} of {count}", i + 1))
                            .w_full()
                            .max_w(px(960.))
                            .object_fit(ObjectFit::Contain)
                            .border_1()
                            .border_color(t.border)
                    }))
                    .vertical_scrollbar(&self.body)
                    .into_any_element()
            }
        }
    }

    pub(super) fn body(
        &mut self,
        message: Option<&Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *theme(cx);
        let active = self.active_tab();
        let path = match (&self.path, active) {
            (Some(path), tab) if tab != CanvasTab::Plan => path.clone(),
            _ => return plan_view(message, &t).into_any_element(),
        };
        match active {
            CanvasTab::Image => {
                let Some(media) = &self.media else {
                    // The file's kind is still being read; hold its place.
                    return centered(div())
                        .child(Spinner::new().with_size(gpui::px(18.)).color(t.text_muted))
                        .into_any_element();
                };
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(
                        img(PathBuf::from(&media.absolute))
                            .id("canvas-image")
                            .role(Role::Image)
                            .aria_label(base_name(&path).to_string())
                            .max_w_full()
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element();
            }
            CanvasTab::Video => {
                let Some(media) = &self.media else {
                    // The file's kind is still being read; hold its place.
                    return centered(div())
                        .child(Spinner::new().with_size(gpui::px(18.)).color(t.text_muted))
                        .into_any_element();
                };
                let file = PathBuf::from(&media.absolute);
                return centered(div())
                    .flex_col()
                    .gap_3()
                    .text_color(t.text_muted)
                    .child(icon(IconName::Play, 32.))
                    .child(base_name(&path).to_string())
                    .child(
                        patchwork_ui::button("play-video")
                            .small()
                            .accessibility_label("Play")
                            .child(icon(IconName::Play, 14.))
                            .child("Play")
                            .on_click(move |_, _, cx| cx.open_with_system(&file)),
                    )
                    .into_any_element();
            }
            CanvasTab::Pdf => return self.pdf_view(&path, &t, cx),
            CanvasTab::History => return self.history_view(&t, cx),
            _ => {}
        }
        let result = if active == CanvasTab::Code {
            &self.file
        } else {
            &self.diff
        };
        match result {
            None => centered(div())
                .text_color(t.text_subtle)
                .child(Spinner::new().with_size(gpui::px(18.)).color(t.text_subtle))
                .into_any_element(),
            Some(Err(e)) => centered(div())
                .id("canvas-error")
                .role(Role::Alert)
                .child(
                    Empty::new()
                        .header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new()
                                        .text_color(t.text_subtle)
                                        .child(icon(IconName::Warning, 24.)),
                                )
                                .title(
                                    EmptyTitle::new()
                                        .text_size(px(fs_md()))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(t.text)
                                        .child(if active == CanvasTab::Code {
                                            "Can't display this file"
                                        } else {
                                            "Can't load the diff"
                                        }),
                                )
                                .description(
                                    EmptyDescription::new()
                                        .text_size(px(fs_sm()))
                                        .text_color(t.text_muted)
                                        .child(e.clone()),
                                ),
                        )
                        .content(
                            EmptyContent::new().child(
                                patchwork_ui::button("canvas-retry")
                                    .label("Retry")
                                    .small()
                                    .outline()
                                    .on_click(cx.listener(|this, _, _, cx| this.load_now(cx))),
                            ),
                        ),
                )
                .into_any_element(),
            Some(Ok(text)) if active == CanvasTab::Code => {
                if text.is_empty() {
                    return centered(div())
                        .child(empty_state("This file is empty", &t))
                        .into_any_element();
                }
                self.code_view(&t, cx).into_any_element()
            }
            Some(Ok(_)) => {
                let bar = self.revision_bar(&t, cx);
                let diff = self.diff_view(&path, &t, window, cx);
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .children(bar)
                    .child(div().flex_1().min_h_0().child(diff))
                    .into_any_element()
            }
        }
    }

    pub(super) fn code_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = *t;
        // Coloured in gpui-kit's syntax theme, as its diff and code blocks are.
        let syntax =
            std::sync::Arc::clone(&gpui::component::ActiveTheme::theme(&**cx).highlight_theme);
        let (subtle, hover) = (t.text_subtle, t.bg_hover.mix_oklab(t.bg_editor, 0.4));
        let code = uniform_list(
            "canvas-code",
            self.lines.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let line = this.lines[i].clone();
                        let runs = this.runs.get(i).map_or_else(Vec::new, |runs| {
                            runs.iter()
                                .map(|(range, token)| {
                                    (range.clone(), token.style(&theme, &syntax.style.syntax))
                                })
                                .collect()
                        });
                        div()
                            .id(i)
                            .flex()
                            .line_height(relative(1.65))
                            .when_some(this.conflict_tint(i, &theme), gpui::Styled::bg)
                            .hover(move |s| s.bg(hover))
                            .children(this.blame_cell(i, &theme, cx))
                            .child(
                                div()
                                    .flex_none()
                                    .min_w_12()
                                    .pr_4()
                                    .flex()
                                    .justify_end()
                                    .text_color(subtle)
                                    .child((i + 1).to_string()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .pr_4()
                                    .child(StyledText::new(line).with_highlights(runs)),
                            )
                            .children(this.conflict_actions(i, &theme, cx))
                    })
                    .collect()
            }),
        )
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(self.widest)
        .track_scroll(&self.code_scroll)
        .size_full()
        .py_3()
        .font_family(font_mono())
        .text_size(px(fs_md()))
        .line_height(relative(1.65))
        .text_color(t.text);
        // The lines share one height and the widest sets the width, so both bars are exact.
        div().relative().size_full().child(code).scrollbar(
            &self.code_scroll,
            gpui::component::scroll::ScrollbarAxis::Both,
        )
    }

    pub(super) fn footer(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.path.as_ref()?;
        // A commit's changes, or a branch's, are not the file's to stage or reject.
        if (self.revision.is_some() || self.since.is_some()) && self.active_tab() == CanvasTab::Diff
        {
            return None;
        }
        let change = self.change(cx)?;
        let busy = self.busy;
        // Staging a file that was in conflict is what tells git it is resolved.
        let conflicted = change.status == "conflicted";
        let unsettled = conflicted && !self.conflicts.is_empty();
        let accept = if conflicted {
            "Mark resolved"
        } else {
            "Stage file"
        };
        let state = if conflicted {
            div().text_color(t.text_muted).child(if unsettled {
                change.conflict.unwrap_or_else(|| "In conflict".into())
            } else {
                "Conflicts settled".into()
            })
        } else if change.staged {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(IconName::Check, 14.).text_color(t.success))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.success)
                        .child("Changes applied"),
                )
        } else {
            div()
                .text_color(t.text_muted)
                .font_features(tabular_figures())
                .child(format!(
                    "Unstaged changes · +{} −{}",
                    change.additions, change.deletions
                ))
        };
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_none()
                .py_3()
                .px_5()
                .border_t_1()
                .border_color(t.border)
                .bg(t.bg_panel)
                .child(div().min_w_0().text_size(px(fs_sm())).child(state))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .gap_2()
                        .child(
                            patchwork_ui::button("reject-file")
                                .danger()
                                .small()
                                .disabled(busy)
                                .label("Reject…")
                                .when(!busy, |b| {
                                    b.on_click(
                                        cx.listener(|this, _, window, cx| this.reject(window, cx)),
                                    )
                                }),
                        )
                        .child(
                            patchwork_ui::button("stage-file")
                                .success()
                                .small()
                                .disabled(busy || unsettled)
                                .accessibility_label(accept)
                                .child(icon(
                                    if conflicted {
                                        IconName::Check
                                    } else {
                                        IconName::Plus
                                    },
                                    14.,
                                ))
                                .child(accept)
                                .when(!busy && !unsettled, |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| this.stage_file(cx)))
                                }),
                        ),
                ),
        )
    }
}

/// A message in the middle of the body.
/// gpui-kit's [`Empty`] with `title` as the reason the canvas has nothing to show.
pub(super) fn empty_state(title: &'static str, t: &Theme) -> Empty {
    Empty::new().header(
        EmptyHeader::new().title(
            EmptyTitle::new()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::NORMAL)
                .text_color(t.text_muted)
                .child(title),
        ),
    )
}

pub(super) fn centered(d: gpui::Div) -> gpui::Div {
    d.size_full()
        .min_h(px(120.))
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .text_center()
}

/// The reply's plan and the files it changed.
pub(super) fn plan_view(message: Option<&Message>, t: &Theme) -> gpui::Div {
    let steps = message.map(|m| m.plan.as_slice()).unwrap_or_default();
    let files = message.map(|m| m.files.as_slice()).unwrap_or_default();
    div()
        .py_4()
        .px_5()
        .child(if steps.is_empty() {
            centered(div()).child(empty_state(
                "The agent hasn't shared a plan for this task",
                t,
            ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(steps.iter().map(|step| {
                    let mark = match step.status {
                        StepStatus::Done => icon(IconName::Check, 14.)
                            .text_color(t.accent_text)
                            .into_any_element(),
                        StepStatus::Running => Spinner::new()
                            .with_size(gpui::px(14.))
                            .color(t.accent_text)
                            .into_any_element(),
                        StepStatus::Error => icon(IconName::X, 14.)
                            .text_color(t.danger)
                            .into_any_element(),
                        StepStatus::Pending => icon(IconName::Circle, 14.)
                            .text_color(t.text_subtle)
                            .into_any_element(),
                    };
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().mt_1().flex_none().child(mark))
                        .child(div().min_w_0().child(step.text.clone()))
                }))
        })
        .when(!files.is_empty(), |d| {
            d.child(
                div()
                    .mt_6()
                    .mb_2()
                    .text_size(px(patchwork_ui::fs_xs()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_muted)
                    .child("Files changed"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(files.iter().map(|file| {
                        div()
                            .id(SharedString::from(format!("changed-{file}")))
                            .py_1()
                            .px_2()
                            .font_family(font_mono())
                            .text_size(px(fs_sm()))
                            .truncate()
                            .tooltip(text_tooltip(file.clone()))
                            .child(file.clone())
                    })),
            )
        })
}
