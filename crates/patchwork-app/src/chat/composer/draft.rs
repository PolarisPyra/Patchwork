//! The composer's state: its draft per chat, and the agent, model and options it sends with.

use patchwork_client::AppState;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use gpui::{App, Entity, EventEmitter, FocusHandle, Pixels, Point, Subscription, Window, prelude::*};
use patchwork_domain::chats::ModelChoice;
use patchwork_domain::provider::{AgentKind, ModelOption};
use patchwork_client::local::core::settings::Settings;
use patchwork_client::local::core::chats::{AccessMode, Attachment, NewChat};
use patchwork_ui::editor::{Arrow, Changed, Edge, Submitted, Tabbed, TextArea};
use crate::chat::host::{ChatEvent, ChatHost};
use super::menus::{Menu, Roles};
use super::model_picker::ordered;
use super::model_notice;
use super::sigil_menu;

/// What the empty editor says, as the web composer's.
pub(super) const PLACEHOLDER: &str = "What are we working on?";

/// What a new chat starts with, picked before its first message is sent.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Draft {
    #[serde(default)]
    pub(crate) agent: Option<AgentKind>,
    #[serde(default)]
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) model_picked: bool,
    pub(crate) effort: Option<String>,
    #[serde(default)]
    pub(crate) effort_picked: bool,
    pub(crate) access: AccessMode,
    pub(crate) compact: Option<u64>,
    pub(crate) role: Option<String>,
}

impl Draft {
    /// Clears one-off model and effort overrides after a draft is sent so the next draft
    /// cleanly inherits `Global default -> Project override`.
    pub(crate) fn clear_model_override(&mut self) {
        self.agent = None;
        self.model = None;
        self.model_picked = false;
        self.effort = None;
        self.effort_picked = false;
    }
}

/// The values the chips show: the open chat's, or the draft's before it starts.
#[derive(Clone, Debug)]
pub struct Picks {
    /// The agent the chat runs.
    pub agent: AgentKind,
    /// The model, or none for the agent's default.
    pub model: Option<String>,
    /// The reasoning effort, or none for the model's default.
    pub effort: Option<String>,
    /// What the agent may do without asking.
    pub access: AccessMode,
    /// Where the context compacts, or none for `fallback_window`.
    pub compact: Option<u64>,
    /// The size Settings → Tokens gives the agent, which `compact: None` follows.
    pub fallback_window: u64,
    /// The custom agent the chat runs as.
    pub role: Option<String>,
    /// The Claude account the chat runs on, by its id; none is Claude Code's own.
    pub account: Option<String>,
}

pub(super) const HEIGHT_EASE: Duration = Duration::from_millis(280);
const HEIGHT_SPRING: f32 = 22.;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct HeightEase {
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) since: Option<Instant>,
}

impl HeightEase {
    pub(super) fn at(self, now: Instant) -> (f32, bool) {
        let Some(since) = self.since else {
            return (self.to, false);
        };
        let elapsed = now.duration_since(since);
        if elapsed >= HEIGHT_EASE {
            return (self.to, false);
        }
        let wt = HEIGHT_SPRING * elapsed.as_secs_f32();
        let left = (1. + wt) * (-wt).exp();
        (self.to + (self.from - self.to) * left, true)
    }

    pub(super) fn ease_to(&mut self, to: f32, now: Instant) {
        let (shown, _) = self.at(now);
        *self = Self {
            from: shown,
            to,
            since: Some(now),
        };
    }

    pub(super) fn open_alpha(self, shown: f32) -> f32 {
        if self.from < 1. && self.to > 1. {
            (shown / self.to).clamp(0., 1.)
        } else {
            1.
        }
    }
}

/// Width tiers measured from the composer card, so the footer and workspace row stay single-row
/// at normal widths and wrap cleanly without tall stacks in narrow panes or minimum-size windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ComposerWidth {
    /// Full desktop layout (>= 660px): regular chips on one row.
    #[default]
    Wide,
    /// Medium split pane (540..660px): compact chips on one row without wrapping.
    Compact,
    /// Narrow pane (300..540px): compact chips that wrap onto two rows when busy.
    Narrow,
    /// Minimum-size window with sidebar (235..300px): compact chrome, tight workspace row, and
    /// icon-only access when busy so the footer stays on two clean rows.
    Tight,
    /// Extreme narrow or split pane (< 235px): hides inline effort and collapses secondary chip
    /// labels to icon + caret with full tooltips.
    UltraTight,
}

impl ComposerWidth {
    pub(super) fn of(width: f32) -> Self {
        if width >= 660. {
            Self::Wide
        } else if width >= 540. {
            Self::Compact
        } else if width >= 300. {
            Self::Narrow
        } else if width >= 235. {
            Self::Tight
        } else {
            Self::UltraTight
        }
    }

    /// Initial estimate before the first layout frame measures the card directly.
    pub(super) fn from_window(window_width: f32) -> Self {
        if window_width >= 900. {
            Self::Wide
        } else if window_width >= 740. {
            Self::Compact
        } else if window_width >= 560. {
            Self::Narrow
        } else {
            Self::Tight
        }
    }

    pub(super) const fn is_dense(self) -> bool {
        !matches!(self, Self::Wide)
    }

    pub(super) const fn wraps(self) -> bool {
        matches!(self, Self::Narrow | Self::Tight | Self::UltraTight)
    }

    pub(super) const fn is_tight(self) -> bool {
        matches!(self, Self::Tight | Self::UltraTight)
    }

    pub(super) const fn is_ultra_tight(self) -> bool {
        matches!(self, Self::UltraTight)
    }
}

#[derive(Default)]
pub(super) struct ComposerMotion {
    pub(super) attachments_grow: Rc<Cell<HeightEase>>,
    pub(super) card_width: Rc<Cell<f32>>,
    pub(super) attachment_ids: HashMap<String, u64>,
    pub(super) next_attachment_id: u64,
    pub(super) stop_seq: u64,
    pub(super) was_busy: bool,
    pub(super) send_mode_seq: u64,
    pub(super) was_split_mode: bool,
    pub(super) send_show_seq: u64,
    pub(super) was_send_shown: bool,
}

impl ComposerMotion {
    pub(super) fn sync_attachment_ids(&mut self, attachments: &[Attachment]) {
        self.attachment_ids
            .retain(|path, _| attachments.iter().any(|a| a.path == *path));
        for a in attachments {
            if !self.attachment_ids.contains_key(&a.path) {
                self.next_attachment_id = self.next_attachment_id.wrapping_add(1);
                self.attachment_ids
                    .insert(a.path.clone(), self.next_attachment_id);
            }
        }
    }

    pub(super) fn attachment_id(&self, path: &str) -> u64 {
        self.attachment_ids.get(path).copied().unwrap_or(0)
    }
}

/// The box a message is written in, with the agent, model and options it sends with.
pub struct Composer {
    #[cfg(feature = "voice")]
    pub(super) voice: Option<super::voice::Session>,
    #[cfg(feature = "voice")]
    pub(super) dictation_menu: super::voice::DictationMenu,
    #[cfg(feature = "voice")]
    pub(super) voice_offer: Option<super::voice::engine::Job>,
    #[cfg(feature = "voice")]
    pub(super) voice_read_id: Option<String>,
    /// Replies the user cut short in a live conversation, as the words queued to be said and
    /// how many bytes of them were said, by message id.
    #[cfg(feature = "voice")]
    pub(super) voice_cut: std::collections::HashMap<String, (String, usize)>,
    /// The editor's events, held for as long as the composer lives.
    _subscriptions: Vec<Subscription>,
    pub(super) host: Rc<dyn ChatHost>,
    /// The editor the message is written in.
    pub editor: Entity<TextArea>,
    pub(super) attachments: Vec<Attachment>,
    /// The files and folders written in the text as `@name`, by path, which the tray leaves out.
    /// Taking the name out of the text takes the file off the message.
    pub(super) inline: Vec<String>,
    /// Each agent's models, read off the main thread, and again when a CLI is installed or updated.
    pub(super) models: HashMap<AgentKind, Vec<ModelOption>>,
    clis: u64,
    api_providers: u64,
    pub(super) draft: Draft,
    pub(super) menu: Option<Menu>,
    /// Where the press that last closed a menu by landing outside it was, so the same press on
    /// the menu's own chip does not open it again; a press on another chip opens that one.
    pub(super) dismissed: Option<(Menu, Point<Pixels>)>,
    /// What had the keys when a chip's menu opened, which gets them back when it closes.
    pub(super) menu_came_from: Option<FocusHandle>,
    pub(super) roles: Roles,
    /// The project `roles` were listed for, so a refresh for the same one keeps showing them.
    pub(super) roles_project: Option<String>,
    /// The open chip's menu, and the shape of the rows it was built with, so it is built again
    /// when they change, as when the models or agents are listed.
    pub(super) context_menu: Option<(Entity<quilt::menu::PopupMenu>, String)>,
    /// Whether the next send while a turn runs queues rather than steers, when picked from the
    /// send menu. Each send, and each turn starting or ending, puts it back to the default.
    pub(super) queue_next: Option<bool>,
    pub(super) was_working: bool,
    /// What the next send while a turn runs does, as last drawn: queue, or steer.
    pub(super) queues: bool,
    pub(super) health: model_notice::ModelHealth,
    pub(super) sigil: sigil_menu::SigilMenu,
    /// The favourite models, as `agent:model` keys, read once in the background and saved there.
    pub(super) prompts: Vec<String>,
    pub(super) favorites: Vec<String>,
    /// Where Up has stepped to among the messages sent in this chat.
    pub(super) expanded: bool,
    /// When Escape in the draft last asked to stop the running reply: a second press soon after
    /// stops it, so one stray Escape never does.
    pub(super) stop_armed: Option<std::time::Instant>,
    pub(super) recalled: Option<super::recall::Recall>,
    /// The background tasks chip's state.
    pub(super) tasks: super::background::ChipState,
    pub(super) queue_edit: Option<super::queued::QueueEdit>,
    /// The tasks button's state.
    pub(super) plan: super::plan::PlanState,
    pub(super) motion: ComposerMotion,
    pub(super) dismissed_secret_text: Option<String>,
    /// The briefs of the chats picked into the draft, and a send waiting on them.
    pub(super) handoffs: super::handoff::Handoffs,
}

impl std::fmt::Debug for Composer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Composer")
            .field("attachments", &self.attachments.len())
            .field("draft", &self.draft)
            .field("menu", &self.menu)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<ChatEvent> for Composer {}

impl Composer {
    /// A composer for the window `host` gives it the chat of.
    pub fn new(host: Rc<dyn ChatHost>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            let mut area = TextArea::new(PLACEHOLDER, "Message", cx);
            area.chips = true;
            area.markdown = true;
            area
        });
        let subscriptions = vec![
            cx.subscribe_in(&editor, window, |this, _, _: &Submitted, window, cx| {
                let m = window.modifiers();
                let alternate = m.control || m.platform;
                // Ctrl+Enter always sends; plain Enter picks from an open sigil menu first.
                if !alternate && this.sigil_enter(window, cx) {
                    return;
                }
                this.send(alternate, window, cx);
            }),
            cx.subscribe_in(&editor, window, |this, _, _: &Changed, window, cx| {
                this.prune_inline(cx);
                // Editing the draft gives back a message waiting for its handoffs.
                this.release_held(cx);
                this.draft_changed();
                // A chat name or a path pasted in is taken in as if it had been picked.
                this.adopt_inserted(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&editor, window, |this, _, e: &Arrow, window, cx| {
                this.sigil_arrow(e.0, window, cx);
            }),
            cx.subscribe_in(&editor, window, |this, _, e: &Edge, window, cx| {
                this.recall(e.0, window, cx);
            }),
            cx.subscribe_in(&editor, window, |this, _, _: &Tabbed, window, cx| {
                this.sigil_tab(window, cx);
            }),
            // The caret moving changes the word a menu is for.
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.observe_global::<patchwork_client::local::ModelRefresh>(|this: &mut Self, cx| {
                let mut changed = false;
                for (kind, models) in &cx.global::<patchwork_client::local::ModelRefresh>().0 {
                    if this.models.get(kind) != Some(models) {
                        this.models.insert(*kind, models.clone());
                        changed = true;
                    }
                }
                if changed {
                    cx.notify();
                }
            }),
            cx.observe_global::<AppState>(|this: &mut Self, cx| {
                let (clis, api_providers) = {
                    let state = AppState::get(cx);
                    (state.clis, state.api_providers)
                };
                if clis != this.clis {
                    this.clis = clis;
                    for kind in patchwork_ui::logos::AGENT_KINDS {
                        load_models(kind, cx);
                    }
                } else if api_providers != this.api_providers {
                    load_models(AgentKind::Api, cx);
                }
                this.api_providers = api_providers;
            }),
        ];
        // The saved favourites, read off the UI thread.
        cx.spawn(async move |this, cx| {
            let Ok(core) = this.update(cx, |_, cx| Arc::clone(AppState::get(cx).core())) else {
                return;
            };
            let favorites = cx
                .background_spawn(async move { super::model_picker::read_favorites(&core) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.favorites = favorites;
                cx.notify();
            });
        })
        .detach();
        // Each agent's list arrives on its own, so a slow CLI holds up only its own label.
        for kind in patchwork_ui::logos::AGENT_KINDS {
            load_models(kind, cx);
        }
        Self {
            host,
            editor,
            attachments: Vec::new(),
            inline: Vec::new(),
            models: HashMap::new(),
            clis: AppState::get(cx).clis,
            api_providers: AppState::get(cx).api_providers,
            draft: Draft {
                agent: None,
                model: None,
                model_picked: false,
                effort: None,
                effort_picked: false,
                access: AccessMode::FullAccess,
                compact: None,
                role: None,
            },
            menu: None,
            dismissed: None,
            menu_came_from: None,
            roles: Roles::Loading,
            roles_project: None,
            context_menu: None,
            queue_next: None,
            was_working: false,
            health: model_notice::ModelHealth::default(),
            queues: false,
            sigil: sigil_menu::SigilMenu::default(),
            expanded: false,
            stop_armed: None,
            recalled: None,
            tasks: super::background::ChipState::default(),
            queue_edit: None,
            plan: super::plan::PlanState::default(),
            motion: ComposerMotion::default(),
            dismissed_secret_text: None,
            handoffs: super::handoff::Handoffs::default(),
            prompts: Vec::new(),
            favorites: Vec::new(),
            _subscriptions: subscriptions,
            #[cfg(feature = "voice")]
            voice: None,
            #[cfg(feature = "voice")]
            dictation_menu: super::voice::DictationMenu::default(),
            #[cfg(feature = "voice")]
            voice_offer: None,
            #[cfg(feature = "voice")]
            voice_read_id: None,
            #[cfg(feature = "voice")]
            voice_cut: std::collections::HashMap::new(),
        }
    }

    pub fn models_of(&self, kind: AgentKind) -> Option<&[ModelOption]> {
        self.models.get(&kind).map(Vec::as_slice)
    }

    /// The model `model` of `kind` runs on: itself, or for the agent's default, the model its CLI
    /// names as default.
    pub(super) fn runs_on<'a>(
        &'a self,
        kind: AgentKind,
        model: Option<&'a str>,
    ) -> Option<&'a str> {
        model.or_else(|| {
            self.models_of(kind)?
                .iter()
                .find(|m| m.id.is_none())?
                .default_model
                .as_deref()
        })
    }

    /// `choice` as the model chip names it: the model, then its thinking level when it takes one.
    pub fn choice_label(&self, choice: &ModelChoice) -> String {
        let models = self.models_of(choice.agent);
        let runs_on = self.runs_on(choice.agent, choice.model.as_deref());
        let model = models
            .and_then(|list| list.iter().find(|m| m.id.as_deref() == runs_on))
            .map(|m| m.label.clone())
            .or_else(|| choice.model.clone())
            .unwrap_or_else(|| "Default".into());
        let levels = choice.agent.model_efforts(choice.model.as_deref(), models);
        if levels.is_empty() {
            return model;
        }
        let effort = choice
            .effort
            .as_deref()
            .filter(|e| levels.iter().any(|l| l == e));
        format!("{model} ({})", super::model_picker::effort_name(effort))
    }

    /// Asks again for the models of each of `agents` that offered only its CLI default, and
    /// always for the API agent, whose providers can change while the app runs.
    ///
    /// A CLI installed after the composer was made, as during onboarding, listed nothing but
    /// "Default" when the composer first asked.
    pub(super) fn reload_bare_models(&self, agents: &[AgentKind], cx: &mut Context<Self>) {
        for &kind in agents {
            if kind == AgentKind::Api || self.models_of(kind).is_none_or(|models| models.len() <= 1)
            {
                load_models(kind, cx);
            }
        }
    }

    pub(super) fn picks(&self, cx: &App) -> Picks {
        let state = AppState::get(cx);
        let (agent, model, effort, access, compact, role) = if let Some(t) = self.host.chat(cx) {
            (
                t.agent,
                t.model.clone(),
                t.effort.clone(),
                t.access_mode,
                t.compact_window,
                t.role.clone(),
            )
        } else {
            // Inheritance chain: Global default -> Project override -> Draft override.
            let project_override = self
                .host
                .project(cx)
                .and_then(|p| state.core().project_granular(&p.id));
            let (base_agent, base_model, base_effort) = if let Some(project) = project_override {
                (project.main.agent, project.main.model, project.main.effort)
            } else {
                let agent = state.settings.default_agent();
                let model = state.settings.tokens.default_models.get(&agent).cloned();
                let effort = state
                    .settings
                    .tokens
                    .default_effort(agent, self.runs_on(agent, model.as_deref()))
                    .map(String::from);
                (agent, model, effort)
            };
            let (agent, model) = if self.draft.model_picked {
                (
                    self.draft.agent.unwrap_or(base_agent),
                    self.draft.model.clone(),
                )
            } else {
                (base_agent, base_model)
            };
            let effort = if self.draft.effort_picked {
                self.draft.effort.clone()
            } else if self.draft.model_picked {
                state
                    .settings
                    .tokens
                    .default_effort(agent, self.runs_on(agent, model.as_deref()))
                    .map(String::from)
            } else {
                base_effort
            };
            (
                agent,
                model,
                effort,
                self.draft.access,
                self.draft.compact,
                self.draft.role.clone(),
            )
        };
        let account = match self.host.chat(cx) {
            Some(t) => state.core().chat_account_id(&t.id),
            None => state.settings.claude_account.clone(),
        };
        Picks {
            agent,
            model,
            effort: effort.filter(|level| agent.allows_effort(level)),
            access,
            compact,
            fallback_window: state.settings.tokens.compact_window(agent),
            role,
            account,
        }
    }

    /// A new chat or task in `project` inheriting `Global default -> Project override` cleanly
    /// without leaking one-off draft picks from another chat.
    #[must_use]
    pub fn new_chat(&self, project_id: Option<String>, settings: &Settings) -> NewChat {
        let agent = settings.default_agent();
        let model = settings.tokens.default_models.get(&agent).cloned();
        let effort = settings
            .tokens
            .default_effort(agent, self.runs_on(agent, model.as_deref()))
            .map(String::from);
        NewChat {
            id: None,
            project_id,
            agent,
            model,
            access_mode: self.draft.access,
            effort,
            compact_window: self.draft.compact,
            overrides_project: false,
        }
    }

    /// Reads the custom agents the chat's project can summon, for the open menu.
    pub(super) fn load_roles(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(AppState::get(cx).core());
        let project = self.host.project(cx).map(|p| p.id.clone());
        // The same project's agents stay listed while they refresh, rather than flashing a
        // loading line each time a menu opens.
        if self.roles_project != project {
            self.roles = Roles::Loading;
            self.roles_project.clone_from(&project);
        }
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.project_agents(project.as_deref()),
            move |this, agents, cx| {
                this.roles = Roles::Loaded(agents);
                cx.notify();
            },
        );
    }
}

/// The agents the model picker offers: every connected one, with the chat's own.
pub(super) fn offered(agent: AgentKind, cx: &App) -> Vec<AgentKind> {
    let mut agents = AppState::get(cx).settings.agents.clone();
    if !agents.contains(&agent) {
        agents.push(agent);
    }
    ordered(&agents)
}

/// Lists `kind`'s models off the UI thread and keeps them when they arrive.
fn load_models(kind: AgentKind, cx: &mut Context<Composer>) {
    let task =
        cx.background_spawn(
            async move { patchwork_client::local::core::provider::list_models(kind) },
        );
    cx.spawn(async move |this, cx| {
        let models = task.await;
        this.update(cx, |this, cx| {
            this.models.insert(kind, models);
            cx.notify();
        })
    })
    .detach();
}

impl Composer {
    pub(crate) fn swap_draft(
        &mut self,
        draft: (patchwork_ui::editor::EditorDraft, Vec<Attachment>),
        cx: &mut Context<Self>,
    ) -> (patchwork_ui::editor::EditorDraft, Vec<Attachment>) {
        let editor = self
            .editor
            .update(cx, |field, cx| field.swap_draft(draft.0, cx));
        let attachments = std::mem::replace(&mut self.attachments, draft.1);
        self.inline.clear();
        self.adopt_inline(cx);
        self.recalled = None;
        self.draft_swapped(cx);
        cx.notify();
        (editor, attachments)
    }
}
