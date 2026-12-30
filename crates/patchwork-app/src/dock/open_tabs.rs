//! The dock's state: its tabs, its terminals, and showing or hiding it.

use std::sync::Arc;
use gpui::{App, EventEmitter, FocusHandle, Pixels, Point, Task, Window, prelude::*};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::settings::{LogLevel, LoggingSettings, Settings, TerminalSettings};
use patchwork_client::local::core::terminal::TerminalShell;
use crate::dock::logs::OutputState;
use crate::dock::terminal::Shell;

/// Where the shell last picked for new terminals is kept.
pub(crate) const SHELL_KEY: &str = "patchwork-terminal-shell";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockTab {
    Terminal,
    Output,
}

#[derive(Debug)]
pub enum DockEvent {
    /// The panel asks to close: its close button, or its last shell ended.
    Close,
    /// The panel's visibility or active tab changed.
    StateChanged,
    /// A log's level changed here.
    SettingsChanged,
    AddSelection,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate piece of view state"
)]
pub struct Dock {
    pub(crate) core: Arc<Core>,
    pub tab: DockTab,
    /// Whether the window shows the panel now.
    pub visible: bool,
    pub zoomed: bool,
    pub(crate) can_reply: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) term_focus: FocusHandle,
    pub(crate) settings: TerminalSettings,
    pub(crate) logging: LoggingSettings,
    /// The machine whose terminals show: an SSH host's alias, or None for this computer.
    pub(crate) host: Option<String>,
    /// The folder new terminals start in: the open project's, when it is on that machine.
    pub(crate) cwd: Option<String>,
    pub(crate) shells: Vec<Shell>,
    pub(crate) active: Option<u32>,
    pub(crate) starting: bool,
    /// A "New terminal" asked for while a shell starts, opened once that one is up.
    #[expect(
        clippy::option_option,
        reason = "None when none was asked for, else the shell asked for, which may be the default"
    )]
    pub(crate) start_next: Option<Option<String>>,
    /// A shell asked for before the screen had a size.
    pub(crate) pending_start: Option<(bool, Option<String>)>,
    pub(crate) restored: bool,
    /// The columns and rows the shells have now, and where the first drawn row sits in the
    /// window.
    pub(crate) grid: Option<(u16, u16)>,
    pub(crate) origin: Point<Pixels>,
    /// The columns and rows the panel has room for, which `grid` takes once they hold still.
    pub(crate) target: Option<(u16, u16)>,
    pub(crate) resize_timer: Option<Task<()>>,
    /// Where the active shell's view is in its kept lines, as the terminal's scrollbar reads it.
    pub(crate) term_scroll: crate::dock::terminal::TermScroll,
    pub(crate) find: crate::dock::terminal::FindState,
    pub(crate) style_cache: crate::dock::terminal::StyleCache,
    /// A drag selecting on the screen is under way, and how it goes.
    pub(crate) selecting: bool,
    pub(crate) drag: crate::dock::terminal::Drag,
    /// The button held down over a program that hears the mouse, and the cell last reported.
    pub(crate) mouse_held: Option<u8>,
    pub(crate) mouse_cell: Option<(u16, u16)>,
    /// When the cursor's blink last started over, as typing shows it at once.
    pub(crate) blink_from: std::time::Instant,
    pub(crate) blink_timer: Option<Task<()>>,
    pub(crate) activation: Option<gpui::Subscription>,
    /// Focus moves into the terminal at the next draw, once the shell asked for is up.
    pub(crate) focus_terminal: bool,
    pub(crate) error: Option<String>,
    pub(crate) shell_choices: Vec<TerminalShell>,
    pub(crate) picked: Option<String>,
    pub(crate) output: OutputState,
}

impl std::fmt::Debug for Dock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dock")
            .field("tab", &self.tab)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<DockEvent> for Dock {}

impl Dock {
    pub fn new(core: Arc<Core>, settings: &Settings, cx: &mut Context<Self>) -> Self {
        let picked = core.state(SHELL_KEY);
        // A selection made elsewhere after the terminal's takes its place.
        cx.observe_global::<patchwork_ui::text::selection::Owner>(|this: &mut Self, cx| {
            if patchwork_ui::text::selection::owner(cx)
                == patchwork_ui::text::selection::Owner::Terminal
            {
                return;
            }
            for shell in &mut this.shells {
                if shell.selection.take().is_some() {
                    cx.notify();
                }
            }
        })
        .detach();
        Self {
            core,
            tab: DockTab::Terminal,
            visible: false,
            zoomed: false,
            can_reply: false,
            focus: cx.focus_handle(),
            term_focus: cx.focus_handle(),
            settings: settings.terminal.clone(),
            logging: settings.logging.clone(),
            host: None,
            cwd: None,
            shells: Vec::new(),
            active: None,
            starting: false,
            start_next: None,
            pending_start: None,
            restored: false,
            grid: None,
            origin: Point::default(),
            target: None,
            resize_timer: None,
            term_scroll: crate::dock::terminal::TermScroll::default(),
            find: crate::dock::terminal::FindState::default(),
            style_cache: crate::dock::terminal::StyleCache::default(),
            selecting: false,
            drag: crate::dock::terminal::Drag::default(),
            mouse_held: None,
            mouse_cell: None,
            blink_from: std::time::Instant::now(),
            blink_timer: None,
            activation: None,
            focus_terminal: false,
            error: None,
            shell_choices: Vec::new(),
            picked,
            output: OutputState::default(),
        }
    }

    /// Takes the settings, the machine and the open project's folder as they are now. A machine
    /// or folder change while the terminal shows brings up its own terminals, starting one when it
    /// has none.
    pub fn sync(
        &mut self,
        settings: &Settings,
        host: Option<String>,
        cwd: Option<String>,
        cx: &mut Context<Self>,
    ) {
        #[expect(
            clippy::float_cmp,
            reason = "compares the saved settings, not computed values"
        )]
        let resized = self.settings.font_size != settings.terminal.font_size
            || self.settings.line_height != settings.terminal.line_height
            || self.settings.font_family != settings.terminal.font_family;
        self.settings = settings.terminal.clone();
        self.logging = settings.logging.clone();
        let cwd_changed = match (self.cwd.as_deref(), cwd.as_deref()) {
            (Some(a), Some(b)) => !crate::dock::terminal::same_folder(a, b),
            (None, None) => false,
            _ => true,
        };
        self.cwd = cwd;
        if resized {
            self.grid = None;
            self.target = None;
        }
        if self.host != host {
            self.host = host;
            self.active = None;
            if self.visible && self.tab == DockTab::Terminal {
                self.restore_then_start(false, cx);
                self.focus_terminal = true;
            }
        } else if cwd_changed
            && self.visible
            && self.tab == DockTab::Terminal
            && let Some(folder) = self.cwd.clone()
        {
            self.switch_to_shell_in(&folder, cx);
        }
        cx.notify();
    }

    /// Shows the terminal tab without starting a default shell, when the caller is about to start
    /// its own shell or command.
    pub fn open_terminal_tab(&mut self, cx: &mut Context<Self>) {
        let changed = !self.visible || self.tab != DockTab::Terminal;
        self.tab = DockTab::Terminal;
        self.visible = true;
        if changed {
            cx.emit(DockEvent::StateChanged);
        }
        self.follow_output(false, cx);
        self.find_shells(cx);
        self.restore(cx);
        cx.notify();
    }

    /// Shows the panel on `tab`, starting what that view needs: a shell when the terminal has
    /// none, or the logs.
    pub fn show(&mut self, tab: DockTab, cx: &mut Context<Self>) {
        let changed = !self.visible || self.tab != tab;
        self.tab = tab;
        self.visible = true;
        if changed {
            cx.emit(DockEvent::StateChanged);
        }
        self.follow_output(tab == DockTab::Output, cx);
        if tab == DockTab::Terminal {
            self.find_shells(cx);
            self.restore_then_start(false, cx);
        }
        cx.notify();
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        let changed = self.visible;
        self.visible = false;
        self.zoomed = false;
        // Focus asked for while the shell starts is dropped with the panel, so it does not take
        // the keys from the composer later.
        self.focus_terminal = false;
        self.follow_output(false, cx);
        if changed {
            cx.emit(DockEvent::StateChanged);
        }
        cx.notify();
    }

    /// Starts another terminal, in the shell picked last.
    pub fn new_terminal(&mut self, cx: &mut Context<Self>) {
        self.open_terminal_tab(cx);
        self.start(true, None, cx);
    }

    /// Starts another terminal in the folder `cwd`, in the shell picked last.
    pub fn new_terminal_in(&mut self, cwd: String, cx: &mut Context<Self>) {
        self.cwd = Some(cwd);
        self.new_terminal(cx);
    }

    /// Moves focus into the terminal, now or once its shell is up.
    pub fn focus_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown().next().is_none() {
            self.focus_terminal = true;
        } else {
            window.focus(&self.term_focus, cx);
        }
    }

    #[must_use]
    pub fn terminal_focused(&self, window: &Window) -> bool {
        self.term_focus.is_focused(window)
    }

    /// Whether focus is anywhere in the panel.
    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub(crate) fn find_shells(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { patchwork_client::local::core::terminal::shells() });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            this.update(cx, |this, cx| {
                this.shell_choices = found;
                cx.notify();
            })
        })
        .detach();
    }

    pub(crate) fn pick_shell(&mut self, path: String, cx: &mut Context<Self>) {
        if let Err(e) = self.core.set_state(SHELL_KEY, &path) {
            log::warn!(error:% = e; "could not keep the terminal's shell: {{error}}");
        }
        self.picked = Some(path.clone());
        self.start(true, Some(path), cx);
    }

    pub(crate) fn set_level(
        &mut self,
        setting: fn(&mut LoggingSettings) -> &mut LogLevel,
        level: LogLevel,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.core.settings();
        *setting(&mut next.logging) = level;
        match self.core.update_settings(|s| *s = next) {
            Ok(()) => {
                *setting(&mut self.logging) = level;
                cx.emit(DockEvent::SettingsChanged);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }
}
