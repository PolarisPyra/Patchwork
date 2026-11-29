//! Setup's third step: open a folder as a project, or make a new one, and
//! pick the one to start in.

// Rust guideline compliant 2026-11-28

use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::input::Input;
use gpui::component::tooltip::Tooltip;
use std::sync::Arc;

use gpui::{AnyElement, Focusable, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::Core;

use super::{Onboarding, OnboardingEvent};
use gpui::component::Colorize as _;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{font_mono, fs_lg, fs_sm, radius, radius_lg, radius_sm, Theme};
use patchwork_design_icons::icon;

impl Onboarding {
    /// Runs a project change in the background, then reads the projects again.
    pub(super) fn run_project(
        &mut self,
        task: impl FnOnce(&Core) -> Result<(), patchwork_client::local::core::Error> + Send + 'static,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.project_error = None;
        let core = Arc::clone(&self.core);
        patchwork_design_tasks::off_thread(
            cx,
            move || task(&core),
            move |this, out, cx| {
                this.busy = false;
                match out {
                    Ok(()) => {
                        this.settings = this.core.settings();
                        cx.emit(OnboardingEvent::Changed);
                        done(this, cx);
                    }
                    Err(e) => this.project_error = Some(e.to_string()),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Asks for a folder, then hands it to `then`.
    pub(super) fn pick_folder(
        &mut self,
        then: impl FnOnce(&mut Self, String, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Ok(Some(paths))) => paths.first().map(|p| p.to_string_lossy().into_owned()),
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.project_error = Some(e.to_string());
                        cx.notify();
                    });
                    None
                }
                _ => None,
            };
            if let Some(path) = path {
                let _ = this.update(cx, |this, cx| then(this, path, cx));
            }
        })
        .detach();
    }

    pub(super) fn open_existing(&mut self, cx: &mut Context<Self>) {
        self.pick_folder(
            |this, path, cx| {
                this.run_project(move |s| s.add_project(&path).map(|_| ()), |_, _| {}, cx);
            },
            cx,
        );
    }

    /// A new project is an empty folder with a git repository, made inside the folder picked here.
    pub(super) fn create_in(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() || self.busy {
            return;
        }
        self.pick_folder(
            move |this, parent, cx| {
                this.run_project(
                    move |s| s.create_project(&parent, &name).map(|_| ()),
                    |this, cx| {
                        let (field, window) = (this.name.clone(), this.window);
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, cx| {
                                field.update(cx, |field, cx| field.set_value("", window, cx));
                            });
                        });
                        this.creating = false;
                    },
                    cx,
                );
            },
            cx,
        );
    }

    /// Checks the project `id`, or clears the check when it is the one already checked.
    pub(super) fn set_active(&mut self, id: String, cx: &mut Context<Self>) {
        self.save(
            |s| {
                s.window.active_project_id =
                    (s.window.active_project_id.as_deref() != Some(id.as_str())).then_some(id);
            },
            cx,
        );
    }
}

/// A picked button: the same fill and border as `rows::picked` gives a picked row.
fn picked_button(button: Button, t: &Theme) -> Button {
    button
        .border_color(t.border_strong)
        .bg(t.text.mix_oklab(t.bg_editor, 0.06))
}

/// One of the projects step's two ways in: a large plain tile with an icon.
fn way_in(
    id: &'static str,
    label: &'static str,
    icon_name: patchwork_design_icons::IconName,
    busy: bool,
    t: &Theme,
) -> Button {
    patchwork_design_theme::button(id)
        .ghost()
        .accessibility_label(label)
        .flex_1()
        .flex_shrink(1.)
        .h_auto()
        .rounded(px(radius_lg()))
        .px_6()
        .py_7()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text)
        .bg(t.bg_panel)
        .child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_size(px(fs_lg()))
                .child(
                    div()
                        .size_12()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(radius()))
                        .bg(t.bg_selected_muted)
                        .text_color(t.text_muted)
                        .child(icon(icon_name, 22.)),
                )
                .child(label),
        )
        .when(busy, |b| b.opacity(0.6))
}

pub fn projects_step(this: &Onboarding, t: &Theme, cx: &mut Context<Onboarding>) -> AnyElement {
    let busy = this.busy;
    let open = way_in(
        "setup-open-folder",
        "Open a folder",
        patchwork_design_icons::IconName::FolderOpen,
        busy,
        t,
    );
    let open = if busy {
        open
    } else {
        open.on_click(cx.listener(|this, _, _, cx| this.open_existing(cx)))
    };
    let new = way_in(
        "setup-new-project",
        "New project",
        patchwork_design_icons::IconName::Plus,
        busy,
        t,
    )
    .aria_expanded(this.creating);
    let new = if this.creating {
        picked_button(new, t)
    } else {
        new
    };
    let new = if busy {
        new
    } else {
        new.on_click(cx.listener(|this, _, window, cx| {
            this.creating = !this.creating;
            if this.creating {
                let field = this.name.read(cx).focus_handle(cx);
                window.focus(&field, cx);
            }
            cx.notify();
        }))
    };

    let create = this.creating.then(|| {
        let empty = this.name.read(cx).value().trim().is_empty();
        let off = busy || empty;
        let go = patchwork_design_theme::button("setup-create-in")
            .primary()
            .small()
            .disabled(off)
            .label("Create in…");
        let go = if off {
            go
        } else {
            go.on_click(cx.listener(|this, _, _, cx| this.create_in(cx)))
        };
        div()
            .flex()
            .gap_2()
            .rounded(px(radius_lg()))
            .bg(t.bg_panel)
            .p_3()
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.creating = false;
                    window.focus(&this.heading, cx);
                    cx.notify();
                }
            }))
            .child(
                Input::new(&this.name)
                    .xsmall()
                    .flex_1()
                    .aria_label("Project name"),
            )
            .child(go)
    });

    let active = this.settings.window.active_project_id.clone();
    let projects = this.settings.projects.iter().map(|p| {
        let is_active = active.as_deref() == Some(p.id.as_str());
        let id = p.id.clone();
        let row =
            patchwork_design_theme::button(SharedString::from(format!("setup-project-{}", p.id)))
                .ghost()
                .accessibility_label(p.name.clone())
                .toggled(is_active)
                .w_full()
                .h_auto()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(gpui::transparent_black())
                .px_3()
                .py_2()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w_3p5()
                                .flex_none()
                                .text_color(t.text)
                                .when(is_active, |d| d.child(icon(IconName::CheckBold, 14.))),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .max_w_1_2()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(p.name.clone()),
                        )
                        .child({
                            // The path is cut to fit; the whole of it shows on hover.
                            let full = p.path.clone();
                            div()
                                .id(SharedString::from(format!("setup-project-path-{}", p.id)))
                                .tooltip(move |window, cx| {
                                    Tooltip::new(full.clone()).build(window, cx)
                                })
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_right()
                                .font_family(font_mono())
                                .text_size(px(fs_sm()))
                                .text_color(t.text_muted)
                                .child(p.path.clone())
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_active(id.clone(), cx)));
        div()
            .id(SharedString::from(format!("setup-project-item-{}", p.id)))
            .role(Role::ListItem)
            .child(if is_active {
                picked_button(row, t)
            } else {
                row
            })
    });
    let has_projects = !this.settings.projects.is_empty();

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(div().flex().gap_3().child(open).child(new))
        .children(create)
        .when_some(this.project_error.clone(), |d, e| {
            d.child(
                div()
                    .id("setup-project-error")
                    .role(Role::Alert)
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(e),
            )
        })
        .when(has_projects, |d| {
            d.child(
                div()
                    .id("setup-projects")
                    .role(Role::List)
                    .aria_label("Projects")
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(projects),
            )
        })
        .into_any_element()
}
