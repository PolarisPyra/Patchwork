//! Settings → Models: which model does what. The model each agent starts new tasks with, the
//! small model that writes titles (and commit messages and goal reviews), the one that writes
//! handoff briefs, and the one that reads images for API chats.

// Rust guideline compliant 2026-10-09

use gpui::{AnyElement, Window, div, prelude::*};
use patchwork_client::local::core::settings::TokenSettings;
use patchwork_domain::provider::AgentKind;
use patchwork_ui::logos::{AGENT_KINDS, agent_label};
use patchwork_ui::theme;

use crate::settings::SettingsDialog;
use crate::settings::controls::{Section, described_token_row, switch_row, token_row};

/// What the empty choice of the title and handoff pickers means.
const CHATS_MODEL: &str = "The chat's model";

/// The Models page: New tasks, Titles, Handoffs, and Vision when an API provider is on.
pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let tokens = d.settings.tokens.clone();
    let connected: Vec<AgentKind> = AGENT_KINDS
        .into_iter()
        .filter(|k| d.settings.agents.contains(k))
        .collect();
    let token_switch = |id: &'static str,
                        title: &'static str,
                        on: bool,
                        flip: fn(&mut TokenSettings, bool),
                        cx: &mut Context<SettingsDialog>| {
        switch_row(
            id,
            title,
            on,
            move |d, on, cx| d.update(|s| flip(&mut s.tokens, on), cx),
            cx,
        )
    };

    let mut global_defaults: Vec<AnyElement> = Vec::new();
    let mut per_provider: Vec<AnyElement> = Vec::new();
    if !connected.is_empty() {
        let default_agent = d.settings.default_agent();
        let default_model_id = tokens.default_models.get(&default_agent).cloned();
        let provider_picker = d.default_picker(window, cx);
        global_defaults.push(
            token_row("Default provider", &t)
                .child(provider_picker)
                .into_any_element(),
        );
        let default_model_picker = d.default_model(
            default_agent,
            "Default model",
            "Default",
            default_model_id.as_deref(),
            move |s, id| match id {
                Some(id) => {
                    s.tokens.default_models.insert(default_agent, id);
                }
                None => {
                    s.tokens.default_models.remove(&default_agent);
                }
            },
            window,
            cx,
        );
        global_defaults.push(
            token_row("Default model", &t)
                .child(default_model_picker)
                .into_any_element(),
        );
        if let Some(effort_picker) =
            d.default_effort(default_agent, default_model_id.as_deref(), window, cx)
        {
            global_defaults.push(
                token_row("Default effort", &t)
                    .child(effort_picker)
                    .into_any_element(),
            );
        }
        for &kind in &connected {
            if kind == default_agent {
                continue;
            }
            let name = agent_label(kind);
            let picker = d.default_model(
                kind,
                &format!("{name} default model"),
                "Default",
                tokens.default_models.get(&kind).map(String::as_str),
                move |s, id| match id {
                    Some(id) => {
                        s.tokens.default_models.insert(kind, id);
                    }
                    None => {
                        s.tokens.default_models.remove(&kind);
                    }
                },
                window,
                cx,
            );
            per_provider.push(
                token_row(format!("{name} model"), &t)
                    .child(picker)
                    .into_any_element(),
            );
        }
    }

    let mut titles: Vec<AnyElement> = vec![
        token_switch(
            "generate-titles",
            "Generate chat and task titles",
            tokens.generate_titles,
            |t, on| t.generate_titles = on,
            cx,
        )
        .into_any_element(),
    ];
    if tokens.generate_titles {
        let picker = d.default_model(
            AgentKind::Api,
            "Write titles with",
            CHATS_MODEL,
            tokens.title_model.as_deref(),
            |s, id| s.tokens.title_model = id,
            window,
            cx,
        );
        titles.push(
            described_token_row(
                "write-titles-with",
                "Write titles with",
                "Also writes commit messages and goal reviews",
                &t,
            )
            .child(picker)
            .into_any_element(),
        );
        titles.push(
            token_switch(
                "titles-local",
                "Only local models write titles",
                tokens.titles_local_only,
                |t, on| t.titles_local_only = on,
                cx,
            )
            .into_any_element(),
        );
    }

    let handoff_picker = d.default_model(
        AgentKind::Api,
        "Write handoffs with",
        CHATS_MODEL,
        tokens.handoff_model.as_deref(),
        |s, id| s.tokens.handoff_model = id,
        window,
        cx,
    );
    let handoffs = [
        described_token_row(
            "write-handoffs-with",
            "Write handoffs with",
            "Summarizes a chat you bring in with #, so its transcript is not sent",
            &t,
        )
        .child(handoff_picker)
        .into_any_element(),
        token_switch(
            "handoffs-local",
            "Only local models write handoffs",
            tokens.handoffs_local_only,
            |t, on| t.handoffs_local_only = on,
            cx,
        )
        .into_any_element(),
    ];

    // The vision model reads images for API chats, so it shows once an API provider is on.
    let vision = d.settings.agents.contains(&AgentKind::Api).then(|| {
        if !d.providers.started {
            d.start_providers(cx);
        }
        Section::new("Vision").child(token_row("Vision model", &t).child(d.vision_picker(cx)))
    });

    div()
        .flex()
        .flex_col()
        .when(!global_defaults.is_empty(), |d| {
            d.child(Section::new("Defaults for new chats and tasks").children(global_defaults))
        })
        .when(!per_provider.is_empty(), |d| {
            d.child(Section::new("Models per provider").children(per_provider))
        })
        .child(Section::new("Titles").children(titles))
        .child(Section::new("Handoffs").children(handoffs))
        .children(vision)
        .into_any_element()
}
