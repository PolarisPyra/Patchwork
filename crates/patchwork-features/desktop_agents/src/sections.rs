//! The agent details' This conversation and Routines sections, and the Activity and Inspector
//! pages they open in place of the tab.

// Rust guideline compliant 2026-11-28

use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::description_list::{DescriptionItem, DescriptionList};
use gpui::component::kbd::Kbd;
use patchwork_design_theme::icons::Spinner;
use patchwork_client::AppState;
use std::sync::Arc;
use gpui::{AnyElement, Keystroke, PromptLevel, Role, SharedString, Window, div, prelude::*, px};
use patchwork_model::chats::TokenUsage;
use patchwork_client::local::core::agents::AgentUsage;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{Theme, font_mono, fs_md, fs_sm, radius_sm, tabular_figures};
use patchwork_design_theme::text::{display_title, format_relative, format_tokens};
use patchwork_design_theme::icons::icon;
use super::details::heading;
use super::home::AgentPage;
use crate::host::AgentEvent;

/// A page the details open in place of the tab.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drill {
    Activity,
    Inspector,
}

/// A row of the details that acts when pressed: an icon, its name, and what is on its right.
fn row(
    id: impl Into<SharedString>,
    label: &str,
    glyph: IconName,
    trailing: Option<AnyElement>,
    t: &Theme,
) -> Button {
    patchwork_design_theme::button(id.into())
        .ghost()
        .accessibility_label(label.to_string())
        .h_8()
        .px_2()
        // Its icon lines up with the first letter of the section's heading.
        .mx_neg_2()
        .rounded(px(radius_sm()))
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_md()))
                .child(div().text_color(t.text_muted).child(icon(glyph, 15.)))
                .child(div().flex_1().min_w_0().truncate().child(label.to_string()))
                .children(trailing),
        )
}

/// A row that opens a page or another place, with a caret on its right.
fn link(id: &'static str, label: &str, glyph: IconName, t: &Theme) -> Button {
    let caret = div()
        .text_color(t.text_muted)
        .child(icon(IconName::CaretRight, 12.))
        .into_any_element();
    row(id, label, glyph, Some(caret), t)
}

/// What the agent's runs used, as name and value: the newest conversation's figures, then all of
/// them. A chat app's agent keeps one conversation, so it is neither named nor counted.
fn activity_facts(usage: &AgentUsage, gateway: bool) -> Vec<(&'static str, String)> {
    let sum = |u: &TokenUsage| u.input + u.cache_read + u.cache_write + u.output;
    let mut facts = Vec::new();
    if let Some(run) = usage.runs.first() {
        if !gateway {
            facts.push(("Conversation", display_title(&run.title)));
        }
        facts.extend([
            ("Started", format_relative(run.started_at)),
            ("Input", format_tokens(run.usage.input)),
            ("Output", format_tokens(run.usage.output)),
            ("Cache read", format_tokens(run.usage.cache_read)),
            ("Cache write", format_tokens(run.usage.cache_write)),
        ]);
    }
    if !gateway {
        facts.push(("Conversations", usage.runs.len().to_string()));
    }
    facts.push(("All tokens", format_tokens(sum(&usage.total))));
    facts
}

impl AgentPage {
    /// The newest conversation: find in it, clear it, see what it used, see what the agent is told.
    /// None while the agent has none.
    pub(super) fn this_conversation(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let run = self.usage.as_ref()?.runs.first()?;
        let clear_id = run.chat_id.clone();
        let title = display_title(&run.title);
        Some(
            div()
                .flex()
                .flex_col()
                .child(heading("This conversation", t))
                .child(
                    row(
                        "agent-find",
                        "Find in conversation",
                        IconName::MagnifyingGlass,
                        Some(
                            Kbd::new(Keystroke::parse("ctrl-f").unwrap_or_default())
                                .into_any_element(),
                        ),
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.find_in_newest(cx);
                    })),
                )
                .child(
                    row(
                        "agent-start-fresh",
                        "Start fresh…",
                        IconName::ArrowCounterClockwise,
                        None,
                        t,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_fresh(clear_id.clone(), &title, window, cx);
                    })),
                )
                .child(
                    link("agent-activity", "Activity", IconName::ChartBar, t)
                        .on_click(cx.listener(|this, _, _, cx| this.drill(Drill::Activity, cx))),
                )
                .child(
                    link("agent-inspector", "Inspector", IconName::Eye, t)
                        .on_click(cx.listener(|this, _, _, cx| this.drill(Drill::Inspector, cx))),
                )
                .into_any_element(),
        )
    }

    /// Opens the agent's newest conversation with the find field open.
    pub(super) fn find_in_newest(&self, cx: &mut Context<Self>) {
        let Some(id) = self
            .usage
            .as_ref()
            .and_then(|u| u.runs.first())
            .map(|r| r.chat_id.clone())
        else {
            return;
        };
        cx.emit(AgentEvent::OpenChat { id, find: true });
    }

    /// The agent's scheduled tasks: all of them in Settings, or a new one.
    pub(super) fn routines(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .child(heading("Routines", t))
            .child(
                link(
                    "agent-automations",
                    "Automations",
                    IconName::CalendarBlank,
                    t,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentEvent::OpenRoutines))),
            )
            .child(
                row(
                    "agent-add-routine",
                    "Add a routine…",
                    IconName::Plus,
                    None,
                    t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.emit(AgentEvent::AddRoutine(Box::new(this.agent.clone())));
                })),
            )
            .into_any_element()
    }

    /// Opens page `to` in place of the tab, and reads what the agent is told for the Inspector.
    fn drill(&mut self, to: Drill, cx: &mut Context<Self>) {
        self.drill = Some(to);
        if to == Drill::Inspector {
            self.brief = None;
            let (core, id) = (Arc::clone(&self.core), self.agent.id.clone());
            let task = cx.background_spawn(async move { core.agent_brief_text(&id) });
            cx.spawn(async move |this, cx| {
                let brief = task.await.map_err(|e| e.to_string());
                let _ = this.update(cx, |this, cx| {
                    this.brief = Some(brief);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Asks, then deletes conversation `id`'s messages so the agent starts it over.
    fn start_fresh(&self, id: String, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            "Start fresh",
            Some(&format!(
                "Clear {title}? Its messages are deleted and the agent forgets this conversation."
            )),
            &["Clear", "Cancel"],
            cx,
        );
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let cleared = cx
                .background_spawn(async move { core.clear_chat(&id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = &cleared {
                    log::warn!(error:% = e; "could not clear the agent's conversation: {{error}}");
                }
                if let Err(e) = cleared {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                cx.emit(AgentEvent::ChatCleared);
                this.load_usage(cx);
            });
        })
        .detach();
    }

    /// Page `to` with a Back button over it.
    pub(super) fn drill_page(&self, to: Drill, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let title = match to {
            Drill::Activity => "Activity",
            Drill::Inspector => "Inspector",
        };
        let body = match to {
            Drill::Activity => self.activity(t),
            Drill::Inspector => self.inspector(t, cx),
        };
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .pt_2()
                    .ml_neg_1p5()
                    .child(
                        patchwork_design_theme::button("agent-drill-back")
                            .ghost()
                            .small()
                            .icon(IconName::CaretLeft)
                            .accessibility_label("Back")
                            .tooltip("Back")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.drill = None;
                                cx.notify();
                            })),
                    )
                    .child(heading(title, t).pt_0().pb_0()),
            )
            .child(body)
            .into_any_element()
    }

    /// What the newest conversation and all of the agent's conversations used.
    fn activity(&self, t: &Theme) -> AnyElement {
        let Some(usage) = &self.usage else {
            return div()
                .id("agent-activity-loading")
                .role(Role::Status)
                .aria_label("Loading")
                .p_2()
                .child(Spinner::new().with_size(gpui::px(16.)).color(t.text_muted))
                .into_any_element();
        };
        let facts = activity_facts(usage, self.agent.chat_app.is_some());
        div()
            .id("agent-activity-facts")
            .aria_label("Activity")
            .pt_2()
            .font_features(tabular_figures())
            .child(
                DescriptionList::new()
                    .columns(1)
                    .bordered(false)
                    .label_width(px(112.))
                    .children(
                        facts
                            .into_iter()
                            .map(|(label, value)| DescriptionItem::new(label).value(value)),
                    ),
            )
            .into_any_element()
    }

    /// What the agent is told at the start of each conversation.
    fn inspector(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match &self.brief {
            None => div()
                .id("agent-brief-loading")
                .role(Role::Status)
                .aria_label("Loading")
                .p_2()
                .child(Spinner::new().with_size(gpui::px(16.)).color(t.text_muted))
                .into_any_element(),
            Some(Err(e)) => div()
                .id("agent-brief-error")
                .role(Role::Alert)
                .pt_2()
                .flex()
                .flex_col()
                .items_start()
                .gap_2()
                .text_size(px(fs_sm()))
                .child(
                    div()
                        .text_color(t.text)
                        .child("Couldn't read what the agent is told."),
                )
                .child(div().text_color(t.text_muted).child(e.clone()))
                .child(
                    patchwork_design_theme::button("agent-brief-retry")
                        .label("Retry")
                        .small()
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| this.drill(Drill::Inspector, cx))),
                )
                .into_any_element(),
            Some(Ok(brief)) => div()
                .id("agent-brief")
                .aria_label("What the agent is told")
                .mt_2()
                .p_2()
                .rounded(px(radius_sm()))
                .bg(t.bg_input)
                .border_1()
                .border_color(t.border)
                .font_family(font_mono())
                .text_size(px(fs_sm()))
                .whitespace_normal()
                .child(brief.trim().to_string())
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AgentUsage, activity_facts};
    use patchwork_client::local::core::agents::AgentRun;
    use patchwork_model::chats::TokenUsage;

    fn usage() -> AgentUsage {
        AgentUsage {
            runs: vec![AgentRun {
                chat_id: "c1".into(),
                title: "Fix the build".into(),
                started_at: 0,
                usage: TokenUsage::default(),
            }],
            total: TokenUsage::default(),
        }
    }

    #[test]
    fn activity_names_and_counts_conversations() {
        let labels: Vec<_> = activity_facts(&usage(), false)
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(
            labels,
            [
                "Conversation",
                "Started",
                "Input",
                "Output",
                "Cache read",
                "Cache write",
                "Conversations",
                "All tokens"
            ]
        );
    }

    #[test]
    fn a_chat_apps_agent_neither_names_nor_counts_its_conversation() {
        let labels: Vec<_> = activity_facts(&usage(), true)
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert!(!labels.contains(&"Conversation"));
        assert!(!labels.contains(&"Conversations"));
        assert_eq!(labels.last(), Some(&"All tokens"));
    }

    #[test]
    fn an_agent_without_runs_shows_only_totals() {
        let facts = activity_facts(&AgentUsage::default(), false);
        assert_eq!(facts.len(), 2);
    }
}
