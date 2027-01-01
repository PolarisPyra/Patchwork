//! The shape of the app's settings.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::core::accounts::{Account, LegacyClaudeAccount};
use crate::core::backgrounds::ChatBackground;
use crate::core::notifications::NotificationSettings;
use crate::core::permissions::PermissionSettings;
use crate::core::projects::Project;
use crate::core::provider::AgentKind;
use crate::core::themes::{Follow, ProjectLook};
use patchwork_domain::projects::ProjectSort;
use patchwork_domain::themes::{BackdropChoice, Color, Density, TextSize};
use crate::core::chats::AgentPick;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    #[default]
    Dark,
    /// Dark with true-black backgrounds, for OLED screens.
    Oled,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate setting the user turns on or off"
)]
pub struct Integrations {
    pub github: bool,
    pub terminal: bool,
    pub figma: bool,
    pub browser: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate setting the user turns on or off"
)]
pub struct Settings {
    pub onboarded: bool,
    pub theme: Theme,
    /// Connected agents.
    pub agents: Vec<AgentKind>,
    /// The default agent for new chats and tasks. None falls back to the first connected agent.
    #[serde(default)]
    pub default_agent: Option<AgentKind>,
    /// Agents the user switched off, which are never connected again on their own.
    pub disconnected_agents: Vec<AgentKind>,
    /// Agent CLIs the user located by hand, used instead of searching for them.
    pub agent_paths: HashMap<AgentKind, String>,
    /// Accounts added beside each provider's own sign-in. The providers' own accounts are
    /// implied and are not stored here.
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The account new chats start on for each provider, by the provider's id and the account's
    /// id. A provider with no entry starts on its own sign-in.
    #[serde(default)]
    pub default_accounts: HashMap<String, String>,
    /// The account each project's new tasks start on, by project id, provider id and account id.
    #[serde(default)]
    pub project_accounts: HashMap<String, HashMap<String, String>>,
    /// Patchwork's own display names for accounts, by account id. An account without one shows
    /// its provider's label or provider name.
    #[serde(default)]
    pub account_names: HashMap<String, String>,
    /// Accounts saved before the unified registry: Claude Code config folders. Migrated once
    /// into `accounts` by [`Settings::upgrade`] and no longer written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claude_accounts: Vec<LegacyClaudeAccount>,
    /// The default Claude account saved before the unified registry. Migrated once into
    /// `default_accounts` and no longer written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_account: Option<String>,
    /// What each agent CLI is told at launch after Patchwork's own instructions. API providers
    /// keep theirs with the provider.
    pub system_prompts: HashMap<AgentKind, String>,
    /// The variables each agent CLI is started with, set on its Details page. Its values are
    /// kept in the vault while it is open, as the terminal's are.
    pub agent_env: HashMap<AgentKind, Vec<AgentVar>>,
    pub integrations: Integrations,
    pub projects: Vec<Project>,
    /// How the sidebar orders projects.
    pub project_sort: ProjectSort,
    /// Where the window was left. Flattened, so it is saved among the other settings' keys.
    #[serde(flatten)]
    pub window: WindowState,
    pub tokens: TokenSettings,
    /// The model that reads the images of a message on Patchwork's own agent and describes them
    /// to the chat's model. None sends the images to the chat's model.
    pub vision: Option<VisionModel>,
    /// Folder of the skills every agent loads. None uses `skills` in the config folder.
    pub skills_dir: Option<String>,
    /// Skills switched off in Settings, by name.
    pub disabled_skills: Vec<String>,
    pub notifications: NotificationSettings,
    pub updates: UpdateSettings,
    /// Id of the app icon color way in `assets/logos/manifest.json`. None uses the manifest default.
    pub logo: Option<String>,
    /// What shows behind every chat's messages, unless the chat has its own.
    pub chat_background: ChatBackground,
    /// The Orchestrator and chats show one background: picking it for one picks it for both.
    pub sync_backgrounds: bool,
    /// The theme whose colors the app is drawn in, by its id. None draws `theme`.
    pub theme_id: Option<String>,
    /// The color scheme `theme` System draws while the system is light, by its id. None is
    /// Light.
    pub system_light: Option<String>,
    /// The color scheme `theme` System draws while the system is dark, by its id: `oled`, or a
    /// file's. None is Dark.
    pub system_dark: Option<String>,
    /// What the chats that write a theme or a background run on. None is what a new chat runs on.
    pub generator: Option<AgentPick>,
    /// How large the app's text is.
    pub text_size: TextSize,
    /// Nothing moves on its own: animations and the Orchestrator's backdrop hold still.
    pub reduce_motion: bool,
    /// The caret of a focused text field blinks; off, it stays lit.
    pub cursor_blink: bool,
    /// What the Orchestrator page shows behind it.
    pub orchestrator_backdrop: BackdropChoice,
    /// What it shows in a light window while `theme` is System. None is `orchestrator_backdrop`.
    pub system_light_backdrop: Option<BackdropChoice>,
    /// What it shows in a dark window while `theme` is System. None is `orchestrator_backdrop`.
    pub system_dark_backdrop: Option<BackdropChoice>,
    /// What decides whether `theme` System is light or dark.
    pub follow: Follow,
    /// The color of buttons, links and what is selected, in place of the color scheme's.
    pub accent: Option<Color>,
    /// The font family of the app's text, code aside. None is the color scheme's, else the
    /// app's.
    pub ui_font: Option<String>,
    /// How much room rows and their padding take.
    pub density: Density,
    /// The color scheme and accent of projects that have their own, by project id.
    pub project_looks: HashMap<String, ProjectLook>,
    /// The projects whose new tasks edit the project folder itself, not a worktree each, by id.
    pub edit_in_place: Vec<String>,
    pub logging: LoggingSettings,
    pub terminal: TerminalSettings,
    pub permissions: PermissionSettings,
    /// Answering an agent's question takes a second click on the picked answer.
    pub confirm_answers: bool,
    /// Enter steers a running reply instead of queueing the message for after it.
    pub steer_while_working: bool,
    /// Agents' thoughts show open in the transcript instead of waiting for a click.
    pub show_thoughts: bool,
    #[serde(default)]
    pub compact_tools: bool,
    /// Copying from the transcript writes plain text instead of Markdown.
    #[serde(default)]
    pub copy_as_plain_text: bool,
    pub voice: VoiceSettings,
    /// An open task list stays open once its tasks are done or its turn ends, instead of folding
    /// away.
    pub keep_finished_tasks: bool,
    /// Each chat picks the agent, model and effort of its orchestrator and its executor.
    pub granular_chats: bool,
    /// Agents are not given Patchwork's tools to start, message and wait on other chats.
    pub chat_tools_off: bool,
    pub allow_concurrent_agents: bool,
    /// Phones and other computers on the network may connect to the server inside the app. Off,
    /// it listens on this computer alone. Read when the app starts, so a change waits for a restart.
    pub devices_on_network: bool,
    /// Legacy flag from earlier versions (`false` meant a 200-step cap); migrated once into
    /// [`Self::turn_step_limit`] by [`Self::upgrade`] and no longer written.
    #[serde(skip_serializing)]
    pub(crate) unlimited_steps: bool,
    /// Steps of tool calls a turn of Patchwork's own agent may take before stopping for the user
    /// to carry it on; 0 sets no limit.
    pub turn_step_limit: u32,
    /// Tokens a turn of Patchwork's own agent may send and receive before it stops for the user to
    /// carry it on; 0 sets no limit.
    pub turn_token_limit: u64,
    /// Minutes without a remote stream line before stopping. Zero disables the timer.
    pub reply_idle_minutes: u32,
    /// What a launch does with the replies the last session's closing cut off.
    pub resume_at_launch: ResumeAtLaunch,
    /// Opening a task, or starting one, gives it a tab of its own beside the open task's,
    /// instead of showing it in the open task's tab.
    pub tasks_in_new_tab: bool,
    /// Closing the window keeps Patchwork in the system tray instead of quitting.
    pub close_to_tray: bool,
    pub composer_wide: bool,
    pub composer_compact: bool,
    /// Folder of hook bundles. None uses `hooks` in the config folder.
    pub hooks_dir: Option<String>,
    /// Hook bundles switched off in Settings, by folder name.
    pub disabled_hooks: Vec<String>,
    /// Whether a project's own check command runs after every task.
    pub checks: CheckSettings,
    /// Where a fork works, and when a task's worktree is cleaned up.
    pub worktrees: WorktreeSettings,
    /// Whether Claude Code and Codex started outside Patchwork get Patchwork's skills and MCP
    /// servers: the skills are linked into their skills folders, and each enabled server is written
    /// into their user config under its own name.
    pub share_with_clis: bool,
    /// The chat apps Patchwork answers on.
    pub gateway: crate::core::gateway::GatewaySettings,
    pub vault: crate::core::vault::VaultSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            onboarded: false,
            theme: Theme::default(),
            agents: Vec::new(),
            default_agent: None,
            disconnected_agents: Vec::new(),
            agent_paths: HashMap::new(),
            accounts: Vec::new(),
            default_accounts: HashMap::new(),
            project_accounts: HashMap::new(),
            account_names: HashMap::new(),
            claude_accounts: Vec::new(),
            claude_account: None,
            system_prompts: HashMap::new(),
            agent_env: HashMap::new(),
            integrations: Integrations::default(),
            projects: Vec::new(),
            project_sort: ProjectSort::default(),
            window: WindowState::default(),
            tokens: TokenSettings::default(),
            vision: None,
            skills_dir: None,
            disabled_skills: Vec::new(),
            notifications: NotificationSettings::default(),
            updates: UpdateSettings::default(),
            logo: None,
            chat_background: ChatBackground::default(),
            sync_backgrounds: false,
            theme_id: None,
            system_light: None,
            system_dark: None,
            generator: None,
            text_size: TextSize::default(),
            reduce_motion: false,
            cursor_blink: true,
            orchestrator_backdrop: BackdropChoice::default(),
            system_light_backdrop: None,
            system_dark_backdrop: None,
            follow: Follow::default(),
            accent: None,
            ui_font: None,
            density: Density::default(),
            project_looks: HashMap::new(),
            edit_in_place: Vec::new(),
            logging: LoggingSettings::default(),
            terminal: TerminalSettings::default(),
            permissions: PermissionSettings::default(),
            confirm_answers: false,
            steer_while_working: false,
            show_thoughts: false,
            compact_tools: false,
            copy_as_plain_text: false,
            voice: VoiceSettings::default(),
            keep_finished_tasks: true,
            granular_chats: false,
            chat_tools_off: false,
            allow_concurrent_agents: false,
            devices_on_network: false,
            unlimited_steps: true,
            turn_step_limit: 0,
            turn_token_limit: 0,
            reply_idle_minutes: 0,
            resume_at_launch: ResumeAtLaunch::default(),
            tasks_in_new_tab: false,
            close_to_tray: false,
            composer_wide: false,
            composer_compact: false,
            hooks_dir: None,
            disabled_hooks: Vec::new(),
            checks: CheckSettings::default(),
            worktrees: WorktreeSettings::default(),
            share_with_clis: false,
            gateway: crate::core::gateway::GatewaySettings::default(),
            vault: crate::core::vault::VaultSettings::default(),
        }
    }
}

/// A variable an agent CLI is started with, as its Details page sets it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentVar {
    pub name: String,
    pub value: String,
    /// Whether the CLI is started with it. Off keeps it listed with its value.
    pub on: bool,
}

impl Settings {
    /// The variables `kind`'s CLI is started with: those switched on, with a name and a value.
    ///
    /// An empty value is left out, since the vault empties the values while it is locked.
    #[must_use]
    pub fn agent_vars(&self, kind: AgentKind) -> Vec<(String, String)> {
        self.agent_env
            .get(&kind)
            .into_iter()
            .flatten()
            .filter(|v| v.on && !v.name.trim().is_empty() && !v.value.is_empty())
            .map(|v| (v.name.trim().to_string(), v.value.clone()))
            .collect()
    }
}

/// What the window was left showing, kept with the settings so the next launch opens there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowState {
    /// The project the window shows. None shows no project.
    pub active_project_id: Option<String>,
    /// The SSH host, by its `Host` alias, whose folders Add Project opens on. None is this
    /// computer.
    pub default_machine: Option<String>,
}

impl Settings {
    /// Brings settings saved by an earlier version up to this one's, once each.
    pub(crate) fn upgrade(&mut self) {
        // Earlier versions kept only Claude Code accounts, as config folders. Move them into
        // the unified registry under the ids chats already hold, then forget the old fields.
        let legacy = std::mem::take(&mut self.claude_accounts);
        let legacy_default = self.claude_account.take();
        crate::core::accounts::migrate_legacy(
            legacy,
            legacy_default,
            &mut self.accounts,
            &mut self.default_accounts,
        );
        crate::core::permissions::seed(&mut self.permissions);
        // 0 leaves Claude to compact near the model's full window, far past where it gets
        // costly. It was the old default, then a choice labelled "Default", so it is reset once
        // to 200k.
        let tokens = &mut self.tokens;
        if !tokens.compact_window_reset {
            tokens.compact_window_reset = true;
            if tokens.claude_compact_window == 0 {
                tokens.claude_compact_window = 200_000;
            }
        }
        // Antigravity's terms prohibit repurposing it as an inference backend for an external loop.
        if self
            .vision
            .as_ref()
            .is_some_and(|v| v.agent == AgentKind::Antigravity)
        {
            self.vision = None;
        }
        // Voice mode is opt-in for fresh installs, but existing users who already downloaded
        // voice packs keep voice enabled once; toggling it off afterward stays off.
        if !self.voice.opt_in_migrated {
            self.voice.opt_in_migrated = true;
            if !self.voice.enabled && existing_voice_packs_on_disk() {
                self.voice.enabled = true;
            }
        }
        // Earlier versions stored a boolean `unlimitedSteps` (`false` meant a 200-step limit).
        // Carry that opt-in cap into `turn_step_limit` (nearest preset) once, then forget it.
        if !self.unlimited_steps {
            if self.turn_step_limit == 0 {
                self.turn_step_limit = 256;
            }
            self.unlimited_steps = true;
        }
    }

    /// Sets whether the project's new tasks edit its own folder rather than a worktree each.
    /// Turning worktrees on for one project while they are off everywhere turns them back on
    /// and keeps every other project editing its folder.
    pub fn set_edit_in_place(&mut self, project_id: &str, in_place: bool) {
        if !in_place && self.worktrees.disabled {
            self.worktrees.disabled = false;
            self.worktrees.projects.clear();
        }
        self.worktrees.projects.retain(|id| id != project_id);
        self.edit_in_place.retain(|id| id != project_id);
        if in_place {
            self.edit_in_place.push(project_id.to_owned());
        } else {
            self.worktrees.projects.push(project_id.to_owned());
        }
    }

    #[must_use]
    pub fn uses_worktree(&self, project_id: &str) -> bool {
        !self.worktrees.disabled
            && self.worktrees.projects.iter().any(|id| id == project_id)
            && !self.edit_in_place.iter().any(|id| id == project_id)
    }

    /// Connects or disconnects `kind` as the user chose, so it is not connected again on its own.
    pub fn set_agent_connected(&mut self, kind: AgentKind, on: bool) {
        self.agents.retain(|k| *k != kind);
        self.disconnected_agents.retain(|k| *k != kind);
        if on {
            self.agents.push(kind);
        } else {
            if self.default_agent == Some(kind) {
                self.default_agent = None;
            }
            self.disconnected_agents.push(kind);
        }
    }

    /// Connects each of `ready` the user never switched off, after the connected ones.
    ///
    /// Returns whether any was connected.
    pub fn connect_ready(&mut self, ready: &[AgentKind]) -> bool {
        let before = self.agents.len();
        for kind in ready {
            if !self.agents.contains(kind) && !self.disconnected_agents.contains(kind) {
                self.agents.push(*kind);
            }
        }
        self.agents.len() != before
    }

    /// Sets the global default agent for new chats and tasks without reordering `agents`.
    pub fn set_default_agent(&mut self, kind: AgentKind) {
        self.default_agent = Some(kind);
        if !self.agents.contains(&kind) {
            self.agents.push(kind);
        }
    }

    /// The agent new chats and tasks start on: the explicit default while connected, else the
    /// first connected agent, else Claude.
    #[must_use]
    pub fn default_agent(&self) -> AgentKind {
        self.default_agent
            .filter(|k| self.agents.contains(k))
            .or_else(|| self.agents.first().copied())
            .unwrap_or(AgentKind::Claude)
    }

    /// Global default provider, model, and effort for new chats and tasks.
    #[must_use]
    pub fn global_default_pick(&self, fallback_model: Option<&str>) -> AgentPick {
        let agent = self.default_agent();
        let model = self.tokens.default_models.get(&agent).cloned();
        let runs_on = model.as_deref().or(fallback_model);
        let effort = self.tokens.default_effort(agent, runs_on).map(String::from);
        AgentPick {
            agent,
            model,
            effort,
        }
    }

    /// What the chats that write a theme or a background run on, while its agent is still connected.
    #[must_use]
    pub fn generator_pick(&self) -> Option<&AgentPick> {
        self.generator
            .as_ref()
            .filter(|pick| self.agents.contains(&pick.agent))
    }
}

/// A model that reads images: an API provider's `provider/model`, or a model of a CLI the user
/// is signed in to, which Patchwork runs on its own for each message with images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisionModel {
    pub agent: AgentKind,
    pub model: String,
}

/// A project's checks: the command its `package.json`, manifest or Makefile names, run after a
/// task that changed files, so a reply says whether the project's tests still pass.
///
/// Off for every project until it is turned on: running a test suite after every task is the
/// person's call, not the app's. A reply shows what the checks made of it only when they ran.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CheckSettings {
    /// What a project does unless it says otherwise.
    pub after_every_task: bool,
    /// Projects that answer for themselves, by project id.
    pub projects: HashMap<String, bool>,
}

impl CheckSettings {
    /// Whether `project_id` runs its checks after every task.
    #[must_use]
    pub fn on(&self, project_id: &str) -> bool {
        self.projects
            .get(project_id)
            .copied()
            .unwrap_or(self.after_every_task)
    }
}

/// Task worktrees: whether a fork shares its source task's worktree, and what cleaning one up
/// keeps.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeSettings {
    /// Whether tasks edit their project's own folder rather than getting a worktree each, in
    /// every project.
    pub disabled: bool,
    pub projects: Vec<String>,
    /// Whether a fork gets a worktree of its own, rather than working in its source task's.
    pub fork_into_new: bool,
    /// Whether deleting a task removes its worktree, and what keeps one from being cleaned up.
    pub cleanup: WorktreeCleanup,
}

impl Default for WorktreeSettings {
    fn default() -> Self {
        Self {
            disabled: true,
            projects: Vec::new(),
            fork_into_new: false,
            cleanup: WorktreeCleanup::default(),
        }
    }
}

/// What happens to task worktrees as they are cleaned up.
///
/// Deleting the task removes the worktree with its branch; cleaning one up from the settings
/// removes only its folder, which the task's next turn makes again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorktreeCleanup {
    /// Whether deleting a task removes its worktree.
    pub with_deleted_tasks: bool,
    /// Which local changes keep a worktree from being cleaned up, unless its task is deleted.
    pub keep: KeepWorktrees,
}

impl Default for WorktreeCleanup {
    fn default() -> Self {
        Self {
            with_deleted_tasks: true,
            keep: KeepWorktrees::default(),
        }
    }
}

/// Which local changes keep a worktree from cleanup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeepWorktrees {
    /// Changed or new files git doesn't ignore.
    #[default]
    Uncommitted,
    /// Changed files git tracks.
    Tracked,
    /// Any file not committed, ignored ones too.
    AnyFiles,
}

pub use patchwork_domain::terminal::{CursorStyle, DetectLocale, RightClickBehavior, TerminalSettings};

pub use crate::lifecycle::logging::{LOG_LEVELS, LogLevel, LoggingSettings};
pub use crate::lifecycle::updates::UpdateSettings;

/// What a launch does with the replies the last session cut off by quitting, restarting for an
/// update, or crashing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResumeAtLaunch {
    /// Resumes them.
    #[default]
    Always,
    /// Says how many there are, and resumes them when told to.
    Ask,
    /// Leaves each for its own Resume button.
    Never,
}

/// Settings that trade a little convenience for fewer tokens spent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate setting the user turns on or off"
)]
pub struct TokenSettings {
    /// Shows the token counts under each finished reply.
    pub show_usage: bool,
    /// A context above this is flagged.
    pub warn_above: u64,
    /// The context size at which Claude compacts mid-task. 0 leaves Claude's own, near the
    /// model's full window.
    pub claude_compact_window: u64,
    /// Set once a `claude_compact_window` of 0 was reset to 200k. Settings labelled 0 "Default",
    /// so it was picked as the safe choice; once reset, choosing When full (0) again sticks.
    // Missing in settings saved before it, unlike the struct's default.
    #[serde(default)]
    pub compact_window_reset: bool,
    /// The context size at which Patchwork's own agent compacts an API task before its next
    /// request. 0 leaves it until the provider refuses the conversation as too long.
    pub api_compact_window: u64,
    /// The context size at which Codex compacts mid-task. 0 leaves Codex's own.
    pub codex_compact_window: u64,
    /// The context size at which OpenCode compacts mid-task. 0 leaves OpenCode's own, near the
    /// model's full window.
    pub opencode_compact_window: u64,
    /// The context size over which an Antigravity task compacts before its next message, since
    /// Antigravity has no setting for it. 0 leaves Antigravity's own.
    pub antigravity_compact_window: u64,
    /// Model for new tasks, per agent. A missing agent uses the CLI's own default.
    pub default_models: HashMap<AgentKind, String>,
    /// Effort for new chats on a model, per agent and model id.
    pub default_efforts: HashMap<AgentKind, HashMap<String, String>>,
    /// Names a new chat or task with a title its provider writes from the first message,
    /// rather than that message's first line.
    pub generate_titles: bool,
    /// An API model, `provider/model`, that writes every title, so a local model can name chats
    /// that run in the cloud. None leaves each chat's title to its own provider.
    pub title_model: Option<String>,
    /// Titles are written only by a local model: `title_model`, or the chat's own model when it
    /// runs locally. Without one, a chat keeps its first line as its title.
    pub titles_local_only: bool,
    /// An API model, `provider/model`, that writes every handoff brief: the summary a `#chat`
    /// mention sends instead of the chat's transcript. None leaves each brief to the provider of
    /// the chat it summarizes.
    pub handoff_model: Option<String>,
    /// Handoff briefs are written only by a local model: `handoff_model`, or the summarized
    /// chat's own model when it runs locally. Without one, writing a brief fails and says why.
    pub handoffs_local_only: bool,
}

impl Default for TokenSettings {
    fn default() -> Self {
        Self {
            show_usage: true,
            warn_above: 150_000,
            claude_compact_window: 200_000,
            compact_window_reset: true,
            api_compact_window: 128_000,
            codex_compact_window: 0,
            opencode_compact_window: 0,
            antigravity_compact_window: 0,
            default_models: HashMap::new(),
            default_efforts: HashMap::new(),
            generate_titles: true,
            title_model: None,
            titles_local_only: false,
            handoff_model: None,
            handoffs_local_only: false,
        }
    }
}

impl TokenSettings {
    /// The effort saved as `model`'s default on `agent`.
    #[must_use]
    pub fn default_effort(&self, agent: AgentKind, model: Option<&str>) -> Option<&str> {
        self.default_efforts
            .get(&agent)?
            .get(model?)
            .map(String::as_str)
    }

    /// Saves `effort` as `model`'s default on `agent`, or forgets it when None.
    pub fn set_default_effort(&mut self, agent: AgentKind, model: &str, effort: Option<String>) {
        match effort {
            Some(effort) => {
                self.default_efforts
                    .entry(agent)
                    .or_default()
                    .insert(model.to_string(), effort);
            }
            None => {
                if let Some(models) = self.default_efforts.get_mut(&agent) {
                    models.remove(model);
                    if models.is_empty() {
                        self.default_efforts.remove(&agent);
                    }
                }
            }
        }
    }
    /// The context size at which `agent` compacts by default; 0 leaves it to the agent.
    #[must_use]
    pub fn compact_window(&self, agent: AgentKind) -> u64 {
        match agent {
            AgentKind::Claude => self.claude_compact_window,
            AgentKind::Codex => self.codex_compact_window,
            AgentKind::Antigravity => self.antigravity_compact_window,
            AgentKind::OpenCode => self.opencode_compact_window,
            AgentKind::Api => self.api_compact_window,
            _ => 0,
        }
    }

    /// The field that holds `agent`'s compact window, when it has one.
    pub fn compact_window_mut(&mut self, agent: AgentKind) -> Option<&mut u64> {
        Some(match agent {
            AgentKind::Claude => &mut self.claude_compact_window,
            AgentKind::Codex => &mut self.codex_compact_window,
            AgentKind::Antigravity => &mut self.antigravity_compact_window,
            AgentKind::OpenCode => &mut self.opencode_compact_window,
            AgentKind::Api => &mut self.api_compact_window,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is its own switch in Settings > Voice"
)]
pub struct VoiceSettings {
    /// Opt-in gate for voice mode; off by default with no models pre-installed.
    pub enabled: bool,
    /// Set once the one-time check for pre-existing local voice packs has run.
    #[serde(default)]
    pub opt_in_migrated: bool,
    pub engine: VoiceEngine,
    pub gender: VoiceGender,
    pub cadence: VoiceCadence,
    pub reply: ReplyVoice,
    pub speed: u16,
    pub volume: u16,
    pub pause_ms: u16,
    pub noise_suppression: bool,
    pub hands_free: bool,
    /// Whether the call's microphone listens only while it is held down.
    pub hold_to_record: bool,
    pub read_typed_replies: bool,
    /// Whether live voice calls ask the agent for concise spoken-style replies.
    pub conversational_replies: bool,
    pub microphone: Option<String>,
    pub speakers: Option<String>,
    /// The language dictation listens for: a Whisper code such as `fr`, `auto` to detect it,
    /// or `en` for the live English model.
    pub dictation_language: String,
    /// Opt-in word-boundary replacements applied to finalized voice transcripts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dictation_aliases: Vec<DictationAlias>,
}

/// One spoken-to-written replacement rule applied to finalized dictation transcripts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationAlias {
    /// Spoken phrase matched case-insensitively on word boundaries.
    pub spoken: String,
    /// Replacement text inserted in place of `spoken`.
    pub written: String,
    /// When set, applies only to chats in this project; `None` applies to all projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            opt_in_migrated: false,
            engine: VoiceEngine::default(),
            gender: VoiceGender::default(),
            cadence: VoiceCadence::default(),
            reply: ReplyVoice::default(),
            speed: 100,
            volume: 100,
            pause_ms: 650,
            noise_suppression: true,
            hands_free: true,
            hold_to_record: false,
            read_typed_replies: false,
            conversational_replies: true,
            microphone: None,
            speakers: None,
            dictation_language: "en".into(),
            dictation_aliases: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoiceEngine {
    /// Kyutai Pocket TTS: fast, natural English cadence and expressive inflection.
    #[default]
    Pocket,
    /// Kokoro v1.0: American, British, and multilingual voices.
    Kokoro,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoiceGender {
    #[default]
    All,
    Female,
    Male,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoiceCadence {
    #[default]
    Natural,
    Calm,
    Crisp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplyVoice {
    // Pocket TTS preset voices
    Alba,
    #[default]
    Bria,
    Fantine,
    Cosette,
    Eponine,
    Marius,
    Javert,
    Jean,
    Charles,
    // Kokoro v1.0 voices (retains legacy v0.19 names for saved settings compatibility)
    Bella,
    Heart,
    Michael,
    Blend,
    Nicole,
    Nova,
    River,
    Sarah,
    Sky,
    Adam,
    Liam,
    Onyx,
    Alice,
    Emma,
    Isabella,
    Daniel,
    Fable,
    George,
    Lewis,
}

/// Checks whether an earlier Patchwork install already downloaded any local voice model packs.
fn existing_voice_packs_on_disk() -> bool {
    const PACK_DIRS: &[&str] = &[
        "sherpa-onnx-pocket-tts-2026-01-26",
        "sherpa-onnx-pocket-tts-int8-2026-01-26",
        "kokoro-multi-lang-v1_0",
        "kokoro-int8-multi-lang-v1_0",
        "sherpa-onnx-streaming-zipformer-en-kroko-2025-08-06",
        "sherpa-onnx-whisper-base",
        "kokoro-en-v0_19",
        "sherpa-onnx-streaming-zipformer-en-2023-06-26",
        "vits-piper-en_US-lessac-medium",
    ];
    let Some(dir) = dirs::cache_dir().map(|base| base.join("patchwork/voice")) else {
        return false;
    };
    PACK_DIRS.iter().any(|name| dir.join(name).is_dir())
}
