//! Extensions → Agents: the custom agents that `&name` summons, kept up
//! to date as their folder changes.

use quilt::button::ButtonVariants as _;
use quilt::Disableable as _;
use quilt::Sizable as _;
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{AnyElement, FontWeight, SharedString, Window, div, prelude::*, px};

use crate::settings::SettingsDialog;
use crate::settings::controls::{FieldKind, Section, accent_tag, letter_badge, token_row};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_xs, theme};

use patchwork_ui::icons::icon;

use patchwork_ui::chat::{sigils::SigilKind, sigils::default_sigil};
use crate::settings::extensions::{empty, example, filter_select};

/// The field a new agent's name is typed in.
const DRAFT_FIELD: &str = "agent-draft";

/// How the agents folder is laid out: one Markdown file per agent, named like the agent.
const AGENTS_EXAMPLE: &str = "agents/
├── dev-engineer.md
└── doc-scout.md

dev-engineer.md
---
name: DevEngineer
description: Senior developer: plans, implements features and fixes with explicit risk control
mode: primary
model: claude-sonnet-5-5
---
You are DevEngineer. Plan before you change anything…";

impl SettingsDialog {
    /// Redraws the dialog after each change to the agents folder.
    fn watch_agents(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.extensions.watching_agents, true) {
            return;
        }
        let (changed, mut received) = mpsc::unbounded::<()>();
        self.core.agents.subscribe(move |_| {
            let _ = changed.unbounded_send(());
        });
        cx.spawn(async move |this, cx| {
            while received.next().await.is_some() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.extensions.error = None;
        self.extensions.draft = Some(String::new());
        self.drop_fields(DRAFT_FIELD);
        // The field exists once drawn, so it takes focus as the web's `autoFocus` gives it.
        let _ = render(self, window, cx);
        if let Some(focus) = self.field_focus(DRAFT_FIELD, cx) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// Closes the new agent's row, if it is open; whether it was.
    pub(crate) fn cancel_draft(&mut self, cx: &mut Context<Self>) -> bool {
        if self.extensions.draft.take().is_none() {
            return false;
        }
        self.drop_fields(DRAFT_FIELD);
        cx.notify();
        true
    }

    fn create_agent(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self
            .extensions
            .draft
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        else {
            return;
        };
        let name = name.to_string();
        let core = std::sync::Arc::clone(&self.core);
        self.extensions.error = None;
        self.run(
            move || core.agents.create(&name),
            |d, out, cx| match out {
                Ok(()) => {
                    d.cancel_draft(cx);
                }
                Err(e) => d.extensions.error = Some(e.to_string()),
            },
            cx,
        );
    }
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    d.watch_agents(cx);
    let t = *theme(cx);
    let agents = d.core.agents.list();
    let state = &d.extensions;
    let (query, primary_only) = (state.agent_query.trim().to_lowercase(), state.primary_only);
    let primaries = agents.iter().filter(|a| a.primary).count();
    let shown: Vec<_> = agents
        .iter()
        .filter(|a| {
            (!primary_only || a.primary)
                && (query.is_empty()
                    || format!(
                        "{} {} {}",
                        a.name,
                        a.title.as_deref().unwrap_or(""),
                        a.description.as_deref().unwrap_or("")
                    )
                    .to_lowercase()
                    .contains(&query))
        })
        .cloned()
        .collect();
    let typed = state.agent_query.clone();
    let draft = state.draft.clone();

    let search = d.search_field(
        "agent-search",
        "Search agents",
        &typed,
        |s, text| s.agent_query = text,
        window,
        cx,
    );
    let filter = filter_select(
        d,
        "agents-filter",
        "Show",
        vec![(false, "All", agents.len()), (true, "Primary", primaries)],
        &primary_only,
        |d, primary, cx| {
            d.extensions.primary_only = primary;
            cx.notify();
        },
        window,
        cx,
    );
    let tools = div()
        .flex()
        .flex_wrap()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(filter)
        .child(search)
        .child(
            patchwork_ui::action_button("agent-new")
                .accessibility_label("New agent")
                .child(icon(IconName::Plus, 16.))
                .child("New agent")
                .on_click(cx.listener(|d, _, window, cx| d.open_draft(window, cx))),
        );

    let mut rows: Vec<AnyElement> = Vec::new();
    if let Some(draft) = &draft {
        let field = d.field(
            DRAFT_FIELD,
            "New agent's name",
            draft,
            "agent-name",
            FieldKind {
                live: true,
                mono: true,
                ..Default::default()
            },
            |d, text, cx| {
                if d.extensions.draft.is_some() {
                    d.extensions.draft = Some(text);
                }
                cx.notify();
            },
            window,
            cx,
        );
        d.on_submit(DRAFT_FIELD, |d, _, cx| d.create_agent(cx));
        let name = draft.trim();
        rows.push(
            div()
                .flex()
                .items_center()
                .gap_2p5()
                .px_4()
                .py_2p5()
                .child(letter_badge(
                    if name.is_empty() { "?" } else { name },
                    24.,
                    &t,
                ))
                .child(field.flex_1())
                .child(
                    patchwork_ui::action_button("agent-create")
                        .disabled(name.is_empty())
                        .label("Create")
                        .when(!name.is_empty(), |b| {
                            b.on_click(cx.listener(|d, _, _, cx| d.create_agent(cx)))
                        }),
                )
                .child(
                    patchwork_ui::button("agent-cancel")
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .accessibility_label("Cancel")
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.cancel_draft(cx);
                        })),
                )
                .into_any_element(),
        );
    }
    for agent in &shown {
        let path = agent.path.clone();
        rows.push(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_2p5()
                .px_4()
                .py_2p5()
                .child(letter_badge(&agent.name, 24., &t))
                .child(
                    div().min_w_0().flex_1().child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(
                                format!("{}{}", default_sigil(SigilKind::Agents), agent.name),
                            ))
                            .when(agent.primary, |row| row.child(accent_tag("Primary", &t))),
                    ),
                )
                .children(agent.model.clone().map(|model| {
                    div()
                        .flex_none()
                        .max_w(px(180.))
                        .truncate()
                        .font_family(font_mono())
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(model)
                }))
                .child(
                    patchwork_ui::action_button(SharedString::from(format!(
                        "agent-edit-{}",
                        agent.path
                    )))
                    .accessibility_label(format!("Edit {}", agent.name))
                    .child("Edit")
                    .on_click(cx.listener(move |d, _, _, cx| d.edit_file(&path, cx))),
                )
                .into_any_element(),
        );
    }

    let list = if rows.is_empty() {
        vec![
            empty(
                if !query.is_empty() {
                    format!("Nothing matches “{}”", typed.trim())
                } else if primary_only {
                    "No primary agents".into()
                } else {
                    "No agents".into()
                },
                &t,
            )
            .into_any_element(),
        ]
    } else {
        rows
    };
    let agents_dir = patchwork_services::platform::files::dirs::dirs()
        .config
        .join("agents");
    let open_dir = agents_dir.clone();
    let folder_row = token_row("Folder", &t)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .child(agents_dir.display().to_string()),
        )
        .child(
            patchwork_ui::action_button("agents-open-folder")
                .label("Open")
                .on_click(cx.listener(move |d, _, _, cx| d.open_folder(open_dir.clone(), cx))),
        );
    let project_row = token_row("In a project", &t).child(
        div()
            .min_w_0()
            .truncate()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(".patchwork/agents"),
    );
    div()
        .flex()
        .flex_col()
        .child(Section::new("Custom agents").action(tools).children(list))
        .child(
            Section::new("Where they live")
                .child(folder_row)
                .child(project_row),
        )
        .child(example(AGENTS_EXAMPLE, &t))
        .into_any_element()
}
