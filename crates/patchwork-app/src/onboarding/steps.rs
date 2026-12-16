//! First-run setup's state: its steps, and what each step found or chose.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use gpui::{EventEmitter, FocusHandle, ScrollHandle, Subscription, Window, prelude::*};
use patchwork_client::local::core::Core;
use patchwork_domain::import::{ImportScan, ImportSource};
use patchwork_domain::provider::{AgentKind, AgentStatus};
use patchwork_client::local::core::settings::Settings;
use patchwork_services::platform::files::browse;
use gpui::component::input::{InputEvent, InputState};

/// The agent CLIs setup offers, in the order it lists them (`CLI_KINDS`).
pub(super) const AGENT_KINDS: [AgentKind; 4] = [
    AgentKind::Claude,
    AgentKind::Codex,
    AgentKind::Antigravity,
    AgentKind::OpenCode,
];

pub(super) struct Step {
    pub(super) label: &'static str,
    pub(super) title: &'static str,
    pub(super) subtitle: &'static str,
}

pub(super) const STEPS: &[Step] = &[
    Step {
        label: "Agent",
        title: "Connect your coding agents",
        subtitle: "Connect the agents on this computer, or download the ones you want. You can pick which one runs each task.",
    },
    Step {
        label: "Imports",
        title: "Import your conversations",
        subtitle: "Bring in conversations you've had with these agents outside Patchwork. Follow-ups continue the same session.",
    },
    Step {
        label: "Projects",
        title: "Set up your projects",
        subtitle: "Choose where Patchwork should work. You can add and manage projects later.",
    },
    #[cfg(feature = "voice")]
    Step {
        label: "Voice",
        title: "Download voice packs",
        subtitle: "Talk with your agents and hear their replies. Recognition and voices run on this computer after a one-time download.",
    },
    Step {
        label: "Ready",
        title: "You're all set",
        subtitle: "Check your choices, then start your first task.",
    },
];

pub(super) const IMPORTS_STEP: usize = 1;

pub(super) const PROJECTS_STEP: usize = 2;

#[cfg(feature = "voice")]
pub(super) const VOICE_STEP: usize = 3;

pub(super) const LAST_STEP: usize = STEPS.len() - 1;

/// What setup tells the window: the settings changed, or the theme button was pressed.
#[derive(Debug)]
pub enum OnboardingEvent {
    Changed,
    ToggleTheme,
}

/// One agent's detection.
#[derive(Clone, Default)]
pub(super) struct Probe {
    pub(super) checking: bool,
    pub(super) status: Option<AgentStatus>,
}

impl Probe {
    /// An agent is usable only when it is installed and signed in.
    pub(super) fn ready(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| s.installed && s.signed_in)
    }
}

/// The provider being imported now, and where it falls in the run.
#[derive(Clone, Copy)]
pub(super) struct ImportProgress {
    pub(super) kind: ImportSource,
    pub(super) index: usize,
    pub(super) total: usize,
}

/// What the Imports step brought in: chats added, and projects made for their folders.
#[derive(Clone, Copy)]
pub(super) struct ImportResult {
    pub(super) chats: u32,
    pub(super) projects: usize,
}

pub struct Onboarding {
    pub(super) core: Arc<Core>,
    pub(super) settings: Settings,
    pub(super) step: usize,
    /// The furthest step reached; later ones can't be picked in the stepper.
    pub(super) reached: usize,
    pub(super) saving: bool,
    pub(super) probes: HashMap<AgentKind, Probe>,
    /// Agents whose CLI is downloading, and why the last download of each failed.
    pub(super) installing: HashSet<AgentKind>,
    pub(super) install_errors: HashMap<AgentKind, String>,
    /// Connected agents, in `AGENT_KINDS` order, once every probe has answered.
    pub(super) agents: Option<Vec<AgentKind>>,
    /// The agent new tasks start with; saved first in `settings.agents`, which is what marks it.
    pub(super) default_kind: Option<AgentKind>,
    /// Each source's scan once it answers; `None` marks a failed one.
    pub(super) scans: Vec<(ImportSource, Option<ImportScan>)>,
    /// Counts the scans started, so an older run's answers are dropped.
    pub(super) scan_run: usize,
    /// Providers to import from; defaults to every one with something new.
    pub(super) import_kinds: Option<Vec<ImportSource>>,
    pub(super) import_error: Option<String>,
    /// Why the last setup choice wasn't saved, shown under the step until a save succeeds.
    pub(super) save_error: Option<String>,
    pub(super) importing: Option<ImportProgress>,
    /// Chats imported so far, and the project count before the first import, so a retry after
    /// a failure still counts everything.
    pub(super) tally: Option<(u32, usize)>,
    pub(super) imported: Option<ImportResult>,
    pub(super) creating: bool,
    pub(super) name: gpui::Entity<InputState>,
    /// The window the setup is in, so the name field can be emptied once a project is made.
    pub(super) window: gpui::AnyWindowHandle,
    pub(super) busy: bool,
    pub(super) project_error: Option<String>,
    pub(super) focus: FocusHandle,
    pub(super) heading: FocusHandle,
    /// The default agent's tiles, so the arrow keys can move between them.
    pub(super) default_tiles: HashMap<AgentKind, FocusHandle>,
    /// The SSH hosts in `~/.ssh/config`, once read.
    pub(super) hosts: Option<Vec<String>>,
    /// The "Where tasks run" options: this computer, then each host, or the row saying there is
    /// none.
    pub(super) runs_on: Vec<FocusHandle>,
    pub(super) scroll: ScrollHandle,
    #[cfg(feature = "voice")]
    pub(super) voice_task: Option<gpui::Task<()>>,
    #[cfg(feature = "voice")]
    pub(super) voice_status: String,
    #[cfg(feature = "voice")]
    pub(super) voice_error: Option<String>,
    #[cfg(feature = "voice")]
    pub(super) voice_run: super::voice_step::VoiceRun,
    #[cfg(feature = "voice")]
    pub(super) voice_level: f32,
    #[cfg(feature = "voice")]
    pub(super) voice_heard: Option<String>,
    /// Changes and Enter in the project name field.
    _name_typed: Subscription,
}

impl EventEmitter<OnboardingEvent> for Onboarding {}

impl Onboarding {
    pub fn new(core: Arc<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("my-project"));
        let name_typed = cx.subscribe(&name, |this, _, e: &InputEvent, cx| match e {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.create_in(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let settings = core.settings();
        let heading = cx.focus_handle();
        window.focus(&heading, cx);
        let mut this = Self {
            core,
            default_kind: settings.agents.first().copied(),
            settings,
            step: 0,
            reached: 0,
            saving: false,
            probes: HashMap::new(),
            installing: HashSet::new(),
            install_errors: HashMap::new(),
            agents: None,
            scans: Vec::new(),
            scan_run: 0,
            import_kinds: None,
            import_error: None,
            save_error: None,
            importing: None,
            tally: None,
            imported: None,
            creating: false,
            name,
            window: window.window_handle(),
            busy: false,
            project_error: None,
            focus: cx.focus_handle(),
            heading,
            default_tiles: AGENT_KINDS
                .into_iter()
                .map(|k| (k, cx.focus_handle()))
                .collect(),
            hosts: None,
            runs_on: vec![cx.focus_handle(), cx.focus_handle()],
            scroll: ScrollHandle::new(),
            #[cfg(feature = "voice")]
            voice_task: None,
            #[cfg(feature = "voice")]
            voice_status: String::new(),
            #[cfg(feature = "voice")]
            voice_error: None,
            #[cfg(feature = "voice")]
            voice_run: super::voice_step::VoiceRun::Download,
            #[cfg(feature = "voice")]
            voice_level: 0.,
            #[cfg(feature = "voice")]
            voice_heard: None,
            _name_typed: name_typed,
        };
        this.check(cx);
        patchwork_ui::tasks::off_thread(cx, browse::machines, move |this, machines, cx| {
            let hosts = machines
                .into_iter()
                .filter(|m| !m.local)
                .map(|m| m.name)
                .collect::<Vec<_>>();
            this.runs_on = (0..=hosts.len().max(1))
                .map(|_| cx.focus_handle())
                .collect();
            this.hosts = Some(hosts);
            cx.notify();
        });
        this
    }

    /// Saves a change to the settings, and tells the window.
    pub(super) fn save(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        self.save_error = match self.core.update_settings(change) {
            Ok(()) => None,
            Err(e) => {
                log::warn!(error:% = e; "could not save the setup's settings: {{error}}");
                Some(format!("Couldn't save that choice: {e}"))
            }
        };
        self.settings = self.core.settings();
        cx.emit(OnboardingEvent::Changed);
        cx.notify();
    }

    pub(super) fn can_continue(&self) -> bool {
        #[cfg(feature = "voice")]
        if self.step == VOICE_STEP && self.downloading_voice() {
            return false;
        }
        !self.saving
            && (self.step != 0 || self.agents.as_ref().is_some_and(|a| !a.is_empty()))
            && (self.step != IMPORTS_STEP || !self.scanning())
    }

    pub(super) fn go_to(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.step = index;
        self.reached = self.reached.max(index);
        if index == IMPORTS_STEP {
            self.scan(cx);
        }
        // The heading takes focus, so screen readers and agents hear that the page changed and
        // start reading from the top of it.
        window.focus(&self.heading, cx);
        self.scroll.set_offset(gpui::Point::default());
        cx.notify();
    }

    pub(super) fn complete(&mut self, cx: &mut Context<Self>) {
        self.save(|s| s.onboarded = true, cx);
    }

    pub(super) fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_continue() {
            return;
        }
        if self.step == LAST_STEP {
            return self.complete(cx);
        }
        if self.step == 0 && self.agents.is_some() {
            let agents = self.ordered_agents();
            let declined: Vec<AgentKind> = AGENT_KINDS
                .into_iter()
                .filter(|k| self.probes.get(k).is_some_and(Probe::ready) && !agents.contains(k))
                .collect();
            self.save(
                |s| {
                    s.disconnected_agents.retain(|k| !agents.contains(k));
                    for kind in declined {
                        s.set_agent_connected(kind, false);
                    }
                    s.agents = agents;
                },
                cx,
            );
        }
        if self.step == IMPORTS_STEP {
            return self.import_selected(window, cx);
        }
        self.go_to(self.step + 1, window, cx);
    }

    /// Enter continues from anywhere that is not a field or a control, so it never takes the
    /// project name's Enter or a focused button's.
    pub(super) fn on_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on_page = self.heading.is_focused(window)
            || self.focus.is_focused(window)
            || !self.focus.contains_focused(window, cx);
        if on_page && self.can_continue() {
            self.next(window, cx);
        }
    }
}

impl std::fmt::Debug for Onboarding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Onboarding").finish_non_exhaustive()
    }
}
