//! Drawing the card: panels for the orchestrator and its executor, and the buttons under them.

use quilt::ScrollableElement as _;
use quilt::button::Button;
use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::menu::DropdownMenu as _;
use patchwork_ui::logos::{agent_label, agent_logo};
use gpui::{AnyElement, FontWeight, Role, SharedString, Window, div, prelude::*, px};

use super::card::{GranularDialog, GranularScope, Part, Slot, agent_of, pick_of};
use patchwork_ui::text::effort_label;
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_md, fs_sm, radius, Theme, theme};
use patchwork_ui::icons::icon;

/// The height of every select on the card.
const SELECT_HEIGHT: f32 = 28.;

/// What a select shows.
struct Field {
    shown: SharedString,
    /// Nothing is picked, so what shows is what the agent would use itself, drawn muted.
    unset: bool,
    mark: Option<AnyElement>,
}

impl Field {
    /// A model or an effort, which is the agent's default until one is picked.
    fn value(picked: Option<String>) -> Self {
        Self {
            unset: picked.is_none(),
            shown: picked.unwrap_or_else(|| "Default".into()).into(),
            mark: None,
        }
    }
}

/// A bordered dropdown named `label`, with its value at the left and a caret at the right.
fn select(id: SharedString, label: String, field: Field, t: &Theme) -> Button {
    patchwork_ui::button(id)
        .ghost()
        .accessibility_label(label)
        .w_full()
        .h(px(SELECT_HEIGHT))
        .px_2()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border_strong)
        .bg(t.bg_editor)
        .text_color(if field.unset { t.text_muted } else { t.text })
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_md()))
                .children(field.mark)
                .child(div().flex_1().min_w_0().truncate().child(field.shown))
                .child(icon(IconName::CaretDown, 12.).text_color(t.text_subtle)),
        )
}

impl GranularDialog {
    /// One panel of the card: the agent of slot `main`, with its model, effort and what it does.
    fn panel(&self, main: Slot, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let dialog = self;
        let value = &dialog.value;
        let this = cx.entity().downgrade();
        let dropdown = |slot: Slot, part: Part, label: String, field: Field| {
            let key = SharedString::from(format!("granular-{label}"));
            // The menu hangs from the select it belongs to.
            div().min_w_0().child(
                select(key, label, field, t).dropdown_menu(GranularDialog::menu(
                    this.clone(),
                    slot,
                    part,
                )),
            )
        };
        // A select under its title.
        let row = |title: &'static str, field: gpui::Div| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(52.))
                        .flex_none()
                        .text_size(px(fs_md()))
                        .text_color(t.text_muted)
                        .child(title),
                )
                .child(field.flex_1().min_w_0())
                .into_any_element()
        };
        // A slot's model and effort, each a named row. Nothing for a slot that cannot be set.
        let rows = |slot: Slot| -> Vec<AnyElement> {
            let Some(agent) = agent_of(value, slot) else {
                return Vec::new();
            };
            let pick = pick_of(value, slot);
            let model = pick.and_then(|p| p.model.as_deref()).map(|id| {
                dialog
                    .models_of(agent)
                    .and_then(|models| models.iter().find(|m| m.id.as_deref() == Some(id)))
                    .map_or_else(|| id.to_string(), |m| m.label.clone())
            });
            let effort = pick.and_then(|p| p.effort.as_deref()).map(effort_label);
            [
                (Part::Model, "Model", model),
                (Part::Effort, "Effort", effort),
            ]
            .into_iter()
            .map(|(part, title, shown)| {
                let label = format!("{} {}", slot.name(), title.to_lowercase());
                row(title, dropdown(slot, part, label, Field::value(shown)))
            })
            .collect()
        };
        let agent = agent_of(value, main);
        let model = pick_of(value, main).and_then(|p| p.model.as_deref());
        let mark = match agent {
            Some(agent) => agent_logo(agent, model, 16.),
            None => icon(IconName::Prohibit, 16.).into_any_element(),
        };
        let name = agent.map_or("None", agent_label);
        let picker = if main == Slot::Main && dialog.agent_fixed {
            // A started conversation stays with its agent, so it is shown, not picked.
            div()
                .flex()
                .min_w_0()
                .items_center()
                .h(px(SELECT_HEIGHT))
                .gap_2()
                .px_2()
                .rounded(px(radius()))
                .bg(t.bg_hover)
                .text_size(px(fs_md()))
                .font_weight(FontWeight::MEDIUM)
                .child(mark)
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(icon(IconName::LockSimple, 14.).text_color(t.text_subtle))
        } else {
            let field = Field {
                shown: name.into(),
                unset: agent.is_none(),
                mark: Some(mark),
            };
            dropdown(main, Part::Agent, main.name().to_string(), field)
        };
        let reset = patchwork_ui::button(SharedString::from(format!(
            "granular-reset-{}",
            main.name()
        )))
        .ghost()
        .small()
        .icon(IconName::ArrowCounterClockwise)
        .accessibility_label(format!("Reset {}", main.name().to_lowercase()))
        .on_click(cx.listener(move |this, _, _, cx| this.reset(main, cx)));
        let project_simple =
            matches!(dialog.scope, GranularScope::Project(_)) && !dialog.settings.granular_chats;
        let heading = if main == Slot::Main && project_simple {
            "Default model"
        } else {
            main.name()
        };
        let description = if main == Slot::Main && project_simple {
            "Used for new tasks in this project instead of your global default."
        } else {
            main.description()
        };
        div()
            .id(SharedString::from(format!("granular-{}", main.name())))
            .role(Role::Group)
            .aria_label(heading)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2p5()
            .p_3()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h_5()
                    .text_size(px(fs_md()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading)
                    .child(reset),
            )
            .child(
                div()
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    .child(description),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(row("Agent", picker))
                    .children(rows(main)),
            )
            .into_any_element()
    }
}

impl Render for GranularDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dialog = &*self;
        let t = *theme(cx);
        let viewport = quilt::window_inner_size(window);
        let project = matches!(dialog.scope, GranularScope::Project(_));
        let show_executor = dialog.settings.granular_chats || !project;
        // Stacked, the card can outgrow the window, so its panels scroll under the title.
        let panels = div()
            .id("granular-panels")
            .flex()
            .flex_col()
            .gap_3()
            .max_h((viewport.height - px(180.)).max(px(120.)))
            .overflow_y_scrollbar()
            .child(dialog.panel(Slot::Main, &t, cx))
            .when(show_executor, |d| {
                d.child(dialog.panel(Slot::Executor, &t, cx))
            });
        let save = if dialog.first.is_some() {
            "Send"
        } else if project && dialog.settings.granular_chats {
            "Apply to all chats"
        } else {
            "Save"
        };
        // A project's settings, or a new chat's in a project with none, can be kept for the
        // project's new chats alone.
        // Lit while the card shows what the project's new chats start with.
        let is_default = dialog.default.as_ref() == Some(&dialog.value);
        let make_default = if project && !dialog.settings.granular_chats {
            dialog.default.is_some().then(|| {
                patchwork_ui::action_button("granular-clear-default")
                    .label("Reset to global")
                    .on_click(cx.listener(|this, _, _, cx| this.clear_project_default(cx)))
            })
        } else {
            dialog.default_for.is_some().then(|| {
                let shown = if is_default {
                    "Default"
                } else {
                    "Make default"
                };
                patchwork_ui::action_button("granular-default")
                    .accessibility_label("Default for new chats")
                    .toggled(is_default)
                    .when(is_default, |b| {
                        b.border_color(t.accent)
                            .bg(t.bg_accent_soft)
                            .text_color(t.accent_text)
                            .child(icon(IconName::Check, 16.))
                    })
                    .child(shown)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_default(cx)))
            })
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_2()
            .child(
                patchwork_ui::action_button("granular-cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(false, cx);
                    })),
            )
            .children(make_default)
            .child(
                patchwork_ui::action_button("granular-save")
                    .primary()
                    .disabled(dialog.saving)
                    .loading(dialog.saving)
                    .label(save)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save(window, cx);
                    })),
            );
        div()
            .track_focus(&dialog.focus)
            .flex()
            .flex_col()
            .gap_3()
            .child(panels)
            .children(dialog.error.clone().map(|error| {
                div()
                    .id("granular-error")
                    .role(Role::Alert)
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(error)
            }))
            .child(buttons)
    }
}
