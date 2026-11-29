//! Around every setup step: the header with the logo, the steps and the theme,
//! the step's title, and the footer that moves between steps.

// Rust guideline compliant 2026-11-28

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use patchwork_design_icons::Spinner;
use gpui::component::stepper::{Stepper, StepperItem};
use gpui::{AnyElement, FontWeight, Role, Window, div, img, prelude::*, px, relative};

use super::{
    IMPORTS_STEP, LAST_STEP, Onboarding, OnboardingEvent, PROJECTS_STEP, STEPS, agent_step,
    imports_step, projects_step, ready_step,
};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{Theme, fs_lg, fs_xl, fs_xxl, radius_lg, theme};

use patchwork_design_icons::icon;

/// The steps across the header; a step not reached yet can't be picked.
fn stepper(this: &Onboarding, cx: &mut Context<Onboarding>) -> impl IntoElement {
    let reached = this.reached;
    let items = STEPS.iter().enumerate().map(|(i, step)| {
        StepperItem::new()
            .when(i < this.step, |item| item.icon(IconName::CheckBold))
            .disabled(!step_pickable(i, reached))
            .child(step.label)
    });
    let view = cx.entity().downgrade();
    div()
        .id("setup-steps")
        .role(Role::Navigation)
        .aria_label("Setup steps")
        .flex_none()
        .w_128()
        .child(
            Stepper::new("setup-step-list")
                .small()
                .text_center(true)
                .selected_index(this.step)
                .items(items)
                .on_click(move |&index, window, cx| {
                    if step_pickable(index, reached) {
                        _ = view.update(cx, |this, cx| this.go_to(index, window, cx));
                    }
                }),
        )
}

/// Whether the step at `index` can be picked: only steps already reached can.
fn step_pickable(index: usize, reached: usize) -> bool {
    index <= reached
}

impl Render for Onboarding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let light = t.bg_app == Theme::light().bg_app;
        let current = &STEPS[self.step];
        let can_continue = self.can_continue();
        let is_last = self.step == LAST_STEP;
        let body: AnyElement = match self.step {
            0 => agent_step::agent_step(self, &t, cx),
            IMPORTS_STEP => imports_step::imports_step(self, &t, cx),
            PROJECTS_STEP => projects_step::projects_step(self, &t, cx),
            _ => ready_step::ready_step(self, &t, cx),
        };

        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(88.))
            .px_6()
            .border_b_1()
            .border_color(t.border)
            .bg(t.bg_app)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        img(patchwork_design_theme::asset("logos/logo.svg"))
                            .size_9()
                            .flex_none(),
                    )
                    .child(
                        div()
                            .text_size(px(fs_xl()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Patchwork"),
                    ),
            )
            .child(stepper(self, cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        patchwork_design_theme::button("setup-theme")
                            .ghost()
                            .small()
                            .icon(if light { IconName::Sun } else { IconName::Moon })
                            .accessibility_label("Dark theme")
                            .tooltip("Dark theme")
                            .toggled(!light)
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::ToggleTheme)),
                            ),
                    )
                    .child(
                        patchwork_design_theme::button("setup-skip")
                            .small()
                            .accessibility_label("Skip setup")
                            .bg(gpui::transparent_black())
                            .border_color(gpui::transparent_black())
                            .text_color(t.text_muted)
                            .child("Skip setup")
                            .on_click(cx.listener(|this, _, _, cx| this.complete(cx))),
                    ),
            );

        // The projects step is two buttons and a list, which need no box around them.
        let section = div()
            .mt_6()
            .flex()
            .flex_col()
            .gap_4()
            .when(self.step != PROJECTS_STEP, |s| {
                s.min_h(px(520.))
                    .rounded(px(radius_lg()))
                    .bg(t.bg_editor)
                    .p_6()
            })
            .child(body);

        let main = div()
            .id("setup-main")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .vertical_scrollbar(&self.scroll)
            .py_10()
            .child(
                div()
                    .w_full()
                    .max_w(px(820.))
                    .mx_auto()
                    .px_6()
                    .child(
                        div()
                            .id("setup-heading")
                            .track_focus(&self.heading)
                            .role(Role::Heading)
                            .aria_level(1)
                            .text_size(px(fs_xxl()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.25))
                            .child(current.title),
                    )
                    .child(
                        div()
                            .mt_2()
                            .text_size(px(fs_lg()))
                            .text_color(t.text_muted)
                            .child(current.subtitle),
                    )
                    .child(section)
                    .when_some(self.save_error.clone(), |col, e| {
                        col.child(
                            div()
                                .id("setup-save-error")
                                .role(Role::Alert)
                                .mt_4()
                                .text_color(t.danger)
                                .child(e),
                        )
                    }),
            );

        let step = self.step;
        let continue_label = if is_last && self.restarts() {
            "Restart and start a task"
        } else if is_last {
            "Start your first task"
        } else {
            "Continue"
        };
        let footer = div()
            .flex_none()
            .h(px(84.))
            .border_t_1()
            .border_color(t.border)
            .bg(t.bg_app)
            .child(
                div()
                    .w_full()
                    .max_w(px(820.))
                    .mx_auto()
                    .px_6()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .when(step > 0, |row| {
                                row.child(
                                    large(
                                        patchwork_design_theme::button("setup-back")
                                            .small()
                                            .accessibility_label("Back"),
                                    )
                                    .child("Back")
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.go_to(step - 1, window, cx);
                                        },
                                    )),
                                )
                            })
                            // Moves on without importing, also while the scans still run, or
                            // without adding a project.
                            .when(step == IMPORTS_STEP || step == PROJECTS_STEP, |row| {
                                let skip = large(
                                    patchwork_design_theme::button("setup-skip-step")
                                        .small()
                                        .disabled(self.saving)
                                        .accessibility_label("Skip"),
                                )
                                .child("Skip");
                                row.child(if self.saving {
                                    skip
                                } else {
                                    skip.on_click(cx.listener(move |this, _, window, cx| {
                                        this.go_to(step + 1, window, cx);
                                    }))
                                })
                            })
                            .child({
                                let go = large(
                                    patchwork_design_theme::button("setup-continue")
                                        .primary()
                                        .small()
                                        .disabled(!can_continue)
                                        .accessibility_label(continue_label),
                                )
                                .min_w(px(190.))
                                .child(continue_label)
                                .child(if self.saving {
                                    Spinner::new()
                                        .with_size(gpui::px(16.))
                                        .color(t.text_on_accent)
                                        .into_any_element()
                                } else {
                                    icon(IconName::ArrowRight, 16.).into_any_element()
                                });
                                if can_continue {
                                    go.on_click(
                                        cx.listener(|this, _, window, cx| this.next(window, cx)),
                                    )
                                } else {
                                    go
                                }
                            }),
                    ),
            );

        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "enter" && !e.keystroke.modifiers.modified() {
                    this.on_enter(window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_app)
            .text_color(t.text)
            .child(header)
            .child(main)
            .child(footer)
    }
}

/// `.btn-lg`: a taller, wider button.
fn large(b: Button) -> Button {
    b.h_9().px_5()
}

#[cfg(test)]
mod tests {
    use super::step_pickable;

    #[test]
    fn only_reached_steps_can_be_picked() {
        assert!(step_pickable(0, 2));
        assert!(step_pickable(2, 2));
        assert!(!step_pickable(3, 2));
    }
}
