//! A shell this window shows: starting it, feeding its frames, sizing it and closing it.

use quilt::menu::PopupMenuItem;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{Receiver, Sender, UnboundedSender, channel, unbounded};
use gpui::{Bounds, FontWeight, Pixels, SharedString, Task, WeakEntity, Window, font, prelude::*, px};
use patchwork_client::local::core::settings::TerminalSettings;
use patchwork_client::local::core::terminal::{AttachedTerminal, FrameSink, TerminalFrame};

use crate::dock::Dock;
use patchwork_ui::font_mono;

/// How long a new size must hold still before the shells take it, as the web terminal waits for
/// its width to settle.
const RESIZE_SETTLE: Duration = Duration::from_millis(100);

/// Minimum interval between sustained frame batches on the UI thread (~60 Hz). The first batch
/// after an idle period still runs with zero delay.
const FRAME_PACE: Duration = Duration::from_millis(16);

/// Maximum raw PTY output buffered per shell while waiting for the UI thread.
const MAX_QUEUED_OUTPUT: usize = 1 << 20;

/// The columns and rows a command run before the terminal was ever shown starts with.
const HIDDEN_GRID: (u16, u16) = (120, 40);

#[derive(Clone, Copy)]
enum ShellExit {
    Clean,
    Failed(u32),
}

struct FrameQueue {
    output: VecDeque<u8>,
    exit: Option<ShellExit>,
    wake: Sender<()>,
}

struct FrameBatch {
    output: VecDeque<u8>,
    exit: Option<ShellExit>,
}

struct FrameInbox {
    queue: Arc<Mutex<FrameQueue>>,
    wake: Receiver<()>,
}

/// A shell this window shows.
pub struct Shell {
    pub id: u32,
    attachment: u32,
    /// The shell's file name, such as "zsh".
    pub(crate) default_name: String,
    pub name: String,
    /// The SSH host it runs on, or None for this computer.
    pub host: Option<String>,
    /// The folder it started in.
    cwd: String,
    /// The project or worktree folder it was opened for, when one was active.
    workspace: Option<String>,
    /// The app opened it for that folder rather than the user asking for a terminal, so opening
    /// another project's folder closes it and takes its place until the user types into it.
    pub(crate) auto: bool,
    /// Set once the shell has ended with an error, while its last output stays readable.
    pub exit_code: Option<u32>,
    /// It runs one command rather than a shell, and has yet to say how the command ended.
    task: bool,
    pub(crate) parser: vt100::Parser,
    /// What is typed, written to the shell in order.
    pub(crate) input: UnboundedSender<String>,
    /// What is selected: where it started and where it is, on the lines kept.
    pub(crate) selection: Option<super::select::Span>,
    /// The selection is a block of columns, as Alt+drag makes.
    pub(crate) block: bool,
    /// Wheel movement short of a whole line.
    pub(crate) scroll_rest: f32,
    _frames: Task<()>,
    _writer: Task<()>,
}

/// The size of a character cell, in the terminal's font.
#[derive(Clone)]
pub struct Metrics {
    pub(crate) family: SharedString,
    pub(crate) size: Pixels,
    pub(crate) weight: FontWeight,
    pub(crate) bold: FontWeight,
    pub(crate) cell_w: f32,
    pub(crate) line_h: f32,
}

impl Metrics {
    pub fn new(settings: &TerminalSettings, window: &Window) -> Self {
        let family: SharedString = settings
            .font_family
            .clone()
            .filter(|f| !f.trim().is_empty())
            .unwrap_or_else(|| font_mono().to_string())
            .into();
        let size = px(settings.font_size);
        let text = window.text_system();
        let id = text.resolve_font(&font(family.clone()));
        let cell_w = text
            .advance(id, size, 'm')
            .map_or(settings.font_size * 0.6, |a| f32::from(a.width));
        Self {
            family,
            size,
            weight: weight(&settings.font_weight, FontWeight::NORMAL),
            bold: weight(&settings.font_weight_bold, FontWeight::BOLD),
            cell_w,
            line_h: (settings.font_size * 1.2 * settings.line_height).round(),
        }
    }

    /// The columns and rows that fit in `bounds`.
    fn grid(&self, bounds: Bounds<Pixels>) -> (u16, u16) {
        let cols = (f32::from(bounds.size.width) / self.cell_w).floor().max(2.);
        let rows = (f32::from(bounds.size.height) / self.line_h)
            .floor()
            .max(1.);
        (cols.min(500.) as u16, rows.min(300.) as u16)
    }
}

/// A font weight as the settings write it: "normal", "bold", or a number.
fn weight(name: &str, fallback: FontWeight) -> FontWeight {
    match name {
        "normal" => FontWeight::NORMAL,
        "bold" => FontWeight::BOLD,
        n => n.parse::<f32>().map_or(fallback, FontWeight),
    }
}

/// The frames of a shell starting, coalesced in a bounded queue until its id is known, then fed
/// to it. Returns `false` only once the receiver is dropped so bursts never detach a live view.
fn frames() -> (FrameSink, FrameInbox) {
    let (wake_tx, wake_rx) = channel::<()>(1);
    let queue = Arc::new(Mutex::new(FrameQueue {
        output: VecDeque::new(),
        exit: None,
        wake: wake_tx,
    }));
    let sink_queue = Arc::clone(&queue);
    let sink: FrameSink = Box::new(move |frame| {
        let mut q = sink_queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match frame {
            TerminalFrame::Output { data } => {
                let bytes = data.as_bytes();
                if bytes.len() >= MAX_QUEUED_OUTPUT {
                    q.output.clear();
                    q.output.extend(&bytes[bytes.len() - MAX_QUEUED_OUTPUT..]);
                } else {
                    let total = q.output.len() + bytes.len();
                    if total > MAX_QUEUED_OUTPUT {
                        q.output.drain(..total - MAX_QUEUED_OUTPUT);
                    }
                    q.output.extend(bytes);
                }
            }
            TerminalFrame::Exit { code } => {
                q.exit = Some(match code.filter(|&c| c != 0) {
                    Some(code) => ShellExit::Failed(code),
                    None => ShellExit::Clean,
                });
            }
        }
        match q.wake.try_send(()) {
            Ok(()) => true,
            Err(err) => !err.is_disconnected(),
        }
    });
    (
        sink,
        FrameInbox {
            queue,
            wake: wake_rx,
        },
    )
}

/// Whether `a` and `b` name the same local or remote folder.
pub(crate) fn same_folder(a: &str, b: &str) -> bool {
    if patchwork_services::platform::ssh::is_remote(a)
        || patchwork_services::platform::ssh::is_remote(b)
    {
        a.trim_end_matches('/') == b.trim_end_matches('/')
    } else {
        std::path::Path::new(a) == std::path::Path::new(b)
    }
}

impl Shell {
    /// Takes the size `rows` by `cols`. A shorter screen keeps the cursor's row and those above
    /// it: the top rows go into the lines kept, where xterm puts them, rather than the bottom rows
    /// and the prompt on them being dropped. A full-screen program draws itself again instead.
    fn resize(&mut self, rows: u16, cols: u16) {
        let screen = self.parser.screen();
        let (old_rows, old_cols) = screen.size();
        let (cursor, _) = screen.cursor_position();
        if rows < old_rows && !screen.alternate_screen() && cursor >= rows {
            let n = cursor + 1 - rows;
            // Scroll Up pushes the top rows into the lines kept; Cursor Up follows the text.
            self.process(format!("\x1b[{n}S\x1b[{n}A").as_bytes());
        }
        self.parser.screen_mut().set_size(rows, cols);
        if cols != old_cols {
            self.selection = None;
        }
    }

    /// Whether this shell was opened for `folder`.
    pub(crate) fn matches_folder(&self, folder: &str) -> bool {
        same_folder(self.workspace.as_deref().unwrap_or(&self.cwd), folder)
    }
}

impl Dock {
    /// Starts a shell: `chosen`, else the one last picked while it is still installed, else the
    /// user's. `asked` is a "New terminal" that comes after the one starting now.
    pub(crate) fn start(&mut self, asked: bool, chosen: Option<String>, cx: &mut Context<Self>) {
        if self.starting {
            if asked {
                self.start_next = Some(chosen);
            }
            return;
        }
        let Some((cols, rows)) = self.grid else {
            // The screen has no size yet; it starts once the panel is laid out.
            if asked || self.pending_start.is_none() {
                self.pending_start = Some((asked, chosen));
            }
            return;
        };
        self.starting = true;
        self.error = None;
        let core = Arc::clone(&self.core);
        let cwd = self.cwd.clone();
        let workspace = cwd.clone();
        let host = self.host.clone();
        let saved = self.picked.clone();
        let (sink, rx) = frames();
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                let path = chosen.or_else(|| {
                    let found = patchwork_client::local::core::terminal::shells();
                    saved.filter(|s| found.iter().any(|f| &f.path == s))
                });
                let launch = patchwork_client::local::core::terminal::launch(
                    &core.settings().terminal,
                    cwd.as_deref().map(std::path::Path::new),
                    host.as_deref(),
                    path.as_deref(),
                )?;
                core.terminals.spawn(launch, cols, rows, sink)
            },
            move |this, started, cx| {
                this.starting = false;
                let ok = match started {
                    Ok(attached) => {
                        let id = attached.info.id;
                        let same_host = attached.info.host == this.host;
                        let matches_current = match (&workspace, &this.cwd) {
                            (Some(w), Some(c)) => same_folder(w, c),
                            (None, None) => true,
                            _ => false,
                        };
                        this.add_shell(attached, workspace, !asked, rx, cx);
                        if same_host && (this.active.is_none() || matches_current) {
                            this.active = Some(id);
                        }
                        true
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                        false
                    }
                };
                if let Some(next) = this.start_next.take() {
                    this.start(true, next, cx);
                } else if ok
                    && this.visible
                    && this.tab == crate::dock::DockTab::Terminal
                    && let Some(folder) = this.cwd.clone()
                {
                    this.switch_to_shell_in(&folder, cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Runs the command `launch` starts in a terminal tab of its own, without showing the
    /// terminal, its tab called `name` rather than after the program's file. It closes when the
    /// command succeeds and stays when it fails, as a shell does.
    pub fn run_named(
        &mut self,
        launch: patchwork_client::local::core::terminal::Launch,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.restore(cx);
        // Before the terminal has been shown it has no size; it takes its own once it is.
        let (cols, rows) = self.grid.unwrap_or(HIDDEN_GRID);
        self.error = None;
        let core = Arc::clone(&self.core);
        let (sink, rx) = frames();
        let task =
            cx.background_spawn(async move { core.terminals.spawn(launch, cols, rows, sink) });
        cx.spawn(async move |this, cx| {
            let started = task.await;
            this.update(cx, |this, cx| {
                match started {
                    Ok(attached) => {
                        let id = attached.info.id;
                        this.add_shell(attached, None, false, rx, cx);
                        if let Some(shell) = this.shells.iter_mut().find(|s| s.id == id) {
                            shell.task = true;
                            if let Some(name) = name {
                                shell.default_name.clone_from(&name);
                                shell.name = name;
                            }
                        }
                        this.active = Some(id);
                    }
                    Err(e) => log::warn!("terminal run did not start: {e}"),
                }
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    /// Attaches to the shells the app already has, once: a shell that ended cleanly is closed
    /// instead. Then switches to a shell in the active project's folder, or starts one when there
    /// is none or one was asked for.
    pub(crate) fn restore_then_start(&mut self, asked: bool, cx: &mut Context<Self>) {
        self.restore(cx);
        if asked {
            self.start(true, None, cx);
        } else if let Some(folder) = self.cwd.clone() {
            self.switch_to_shell_in(&folder, cx);
        } else if self.shown().next().is_none() {
            self.start(false, None, cx);
        }
    }

    /// Switches to a shell that started in `folder`, starting one there when none did. A shell the
    /// app opened for another project's folder is closed first, so moving between projects leaves
    /// the one terminal it replaced rather than a tab per project.
    pub fn switch_to_shell_in(&mut self, folder: &str, cx: &mut Context<Self>) {
        if self
            .active_shell()
            .is_some_and(|s| s.matches_folder(folder))
        {
            return;
        }
        let found = self
            .shown()
            .rev()
            .find(|s| !s.task && s.matches_folder(folder))
            .map(|s| s.id);
        if let Some(id) = found {
            self.active = Some(id);
            cx.notify();
            return;
        }
        let left: Vec<u32> = self
            .shown()
            .filter(|s| s.auto && s.exit_code.is_none() && !s.matches_folder(folder))
            .map(|s| s.id)
            .collect();
        for id in left {
            self.forget(id, cx);
        }
        self.start(false, None, cx);
    }

    pub(crate) fn restore(&mut self, cx: &mut Context<Self>) {
        if !self.restored {
            self.restored = true;
            for info in self.core.terminals.list() {
                if !info.running && info.exit_code.is_none_or(|code| code == 0) {
                    self.close_in_background(info.id, cx);
                    continue;
                }
                let (sink, rx) = frames();
                let Ok(attached) = self.core.terminals.attach(info.id, sink) else {
                    continue;
                };
                self.add_shell(attached, None, false, rx, cx);
            }
        }
    }

    fn add_shell(
        &mut self,
        attached: AttachedTerminal,
        workspace: Option<String>,
        auto: bool,
        mut inbox: FrameInbox,
        cx: &mut Context<Self>,
    ) {
        let id = attached.info.id;
        let (cols, rows) = self.grid.unwrap_or(HIDDEN_GRID);
        let mut parser = vt100::Parser::new(rows, cols, self.settings.scrollback as usize);
        parser.process(attached.screen.as_bytes());
        let mut exit_code = None;
        if !attached.info.running
            && let Some(code) = attached.info.exit_code.filter(|&c| c != 0)
        {
            exit_code = Some(code);
            parser.process(exit_text(&attached.info.name, code).as_bytes());
        }
        let frames = cx.spawn(async move |this, cx| {
            while inbox.wake.next().await.is_some() {
                let batch = {
                    let mut q = inbox
                        .queue
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    FrameBatch {
                        output: std::mem::take(&mut q.output),
                        exit: q.exit.take(),
                    }
                };
                if batch.output.is_empty() && batch.exit.is_none() {
                    continue;
                }
                if this
                    .update(cx, |this, cx| this.on_frames(id, &batch, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(FRAME_PACE).await;
            }
        });
        let (input, mut typed) = unbounded::<String>();
        let core = Arc::clone(&self.core);
        let attachment = attached.attachment;
        let writer = cx.background_spawn(async move {
            while let Some(data) = typed.next().await {
                if let Err(e) = core.terminals.write(id, attachment, &data) {
                    log::warn!(
                        id:%, error:% = e;
                        "terminal {{id}}: could not type into it: {{error}}"
                    );
                }
            }
        });
        if attached.screen.is_empty() {
            self.tell_size(id, attachment, cols, rows, cx);
        }
        self.shells.push(Shell {
            id,
            attachment,
            default_name: attached.info.name.clone(),
            name: attached.info.name,
            host: attached.info.host,
            cwd: attached.info.cwd,
            workspace,
            auto,
            exit_code,
            task: false,
            parser,
            input,
            selection: None,
            block: false,
            scroll_rest: 0.,
            _frames: frames,
            _writer: writer,
        });
    }

    fn on_frames(&mut self, id: u32, batch: &FrameBatch, cx: &mut Context<Self>) {
        let terminal_visible = self.visible && self.tab == crate::dock::DockTab::Terminal;
        let is_active = self.active_shell().is_some_and(|s| s.id == id);
        let mut failed_exit = false;
        let mut should_kill = false;
        let Some(shell) = self.shells.iter_mut().find(|s| s.id == id) else {
            return;
        };
        if !batch.output.is_empty() {
            let (first, second) = batch.output.as_slices();
            shell.process_slices(first, second);
        }
        if let Some(exit) = batch.exit {
            // A shell that failed stays, so its last output can be read; one that ended cleanly
            // closes.
            if let ShellExit::Failed(code) = exit
                && shell.exit_code.is_none()
            {
                shell.exit_code = Some(code);
                let text = exit_text(&shell.default_name, code);
                shell.process(text.as_bytes());
                failed_exit = true;
            } else {
                should_kill = true;
            }
        }
        if should_kill {
            self.kill(id, cx);
            return;
        }
        if self.find.open && (is_active || self.find.shell == Some(id)) {
            if terminal_visible && is_active {
                self.schedule_find_refresh(cx);
            } else {
                self.find.stale = true;
            }
        }
        if terminal_visible && (is_active || failed_exit) {
            cx.notify();
        }
    }

    /// Takes the shell's tab away now, and ends its processes behind it. The last one going
    /// closes the panel.
    pub(crate) fn kill(&mut self, id: u32, cx: &mut Context<Self>) {
        let shown = self.forget(id, cx);
        if shown && self.shown().next().is_none() && self.tab == crate::dock::DockTab::Terminal {
            cx.emit(crate::dock::DockEvent::Close);
        }
        cx.notify();
    }

    /// Takes the shell's tab away and ends its processes behind it, without closing the panel
    /// when it was the last one: another shell takes its place. Says whether its tab was one of
    /// those the terminal shows.
    fn forget(&mut self, id: u32, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.shells.iter().position(|s| s.id == id) else {
            return false;
        };
        let shown = self.shells.remove(at).host == self.host;
        if self.active == Some(id) {
            self.active = None;
        }
        self.close_in_background(id, cx);
        shown
    }

    fn close_in_background(&self, id: u32, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        cx.background_spawn(async move {
            if let Err(e) = core.terminals.close(id) {
                log::warn!(id:%, error:% = e; "terminal {{id}}: could not close it: {{error}}");
            }
        })
        .detach();
    }

    /// The shells on the machine the terminal shows.
    pub(crate) fn shown(&self) -> impl DoubleEndedIterator<Item = &Shell> {
        self.shells.iter().filter(|s| s.host == self.host)
    }

    pub(crate) fn active_shell(&self) -> Option<&Shell> {
        self.shown()
            .find(|s| Some(s.id) == self.active)
            .or_else(|| self.shown().last())
    }

    pub(crate) fn active_shell_mut(&mut self) -> Option<&mut Shell> {
        let id = self.active_shell().map(|s| s.id)?;
        self.shells.iter_mut().find(|s| s.id == id)
    }

    /// Follows the screen's laid-out size. The first size is taken at once, so a shell waiting
    /// for one can start; after that the shells take a new size only once it has held still for
    /// [`RESIZE_SETTLE`]. A parser cannot rewrap its lines, so every narrower step of a drag would
    /// cut them for good, and every size the shell hears makes it draw its prompt again: following
    /// each frame of a drag would leave the screen cut and littered with prompts.
    pub(crate) fn fit(
        &mut self,
        bounds: Bounds<Pixels>,
        metrics: &Metrics,
        cx: &mut Context<Self>,
    ) {
        let shift = f32::from(self.view_shift()) * metrics.line_h;
        self.origin = bounds.origin - gpui::point(px(0.), px(shift));
        let measured = metrics.grid(bounds);
        if self.target == Some(measured) {
            return;
        }
        self.target = Some(measured);
        if self.grid.is_none() || self.grid == Some(measured) {
            self.resize_timer = None;
            self.apply_grid(measured, cx);
            return;
        }
        self.resize_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESIZE_SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                this.resize_timer = None;
                if let Some(grid) = this.target {
                    this.apply_grid(grid, cx);
                }
            });
        }));
        // Redrawn so the cursor's row stays in sight while the size settles.
        cx.notify();
    }

    /// Gives every shell the size `grid`, and tells them once it differs from theirs.
    fn apply_grid(&mut self, grid: (u16, u16), cx: &mut Context<Self>) {
        if self.grid != Some(grid) {
            self.grid = Some(grid);
            let (cols, rows) = grid;
            for shell in &mut self.shells {
                shell.resize(rows, cols);
            }
            for (id, attachment) in self
                .shells
                .iter()
                .map(|s| (s.id, s.attachment))
                .collect::<Vec<_>>()
            {
                self.tell_size(id, attachment, cols, rows, cx);
            }
            if self.find.open {
                self.refresh_find(cx);
            }
        }
        if let Some((asked, chosen)) = self.pending_start.take() {
            self.start(asked, chosen, cx);
        }
        cx.notify();
    }

    /// How many of the active shell's top rows are drawn above the panel while a smaller size
    /// settles, so the row the cursor is on stays in sight rather than below the panel's edge.
    pub(crate) fn view_shift(&self) -> u16 {
        let Some((_, rows)) = self.target else {
            return 0;
        };
        let Some(shell) = self.active_shell() else {
            return 0;
        };
        let screen = shell.parser.screen();
        if screen.scrollback() > 0 {
            return 0;
        }
        let (cursor, _) = screen.cursor_position();
        (cursor + 1).saturating_sub(rows)
    }

    fn tell_size(&self, id: u32, attachment: u32, cols: u16, rows: u16, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        cx.background_spawn(async move {
            if let Err(e) = core.terminals.resize(id, attachment, cols, rows) {
                log::warn!(error:% = e; "could not resize a terminal: {{error}}");
            }
        })
        .detach();
    }
}

fn exit_text(name: &str, code: u32) -> String {
    format!(
        "\r\n\x1b[90mThe terminal process \"{name}\" terminated with exit code: {code}.\x1b[0m\r\n"
    )
}

impl Dock {
    /// The shells a new terminal can start, with the one picked checked.
    pub(crate) fn shell_items(&self, this: &WeakEntity<Self>) -> Vec<PopupMenuItem> {
        let picked = self
            .shell_choices
            .iter()
            .find(|s| Some(&s.path) == self.picked.as_ref())
            .or(self.shell_choices.first())
            .map(|s| s.path.clone());
        self.shell_choices
            .iter()
            .map(|s| {
                let (path, this) = (s.path.clone(), this.clone());
                PopupMenuItem::new(s.name.clone())
                    .on_click(move |_, _, cx| {
                        let path = path.clone();
                        let _ = this.update(cx, |p, cx| p.pick_shell(path, cx));
                    })
                    .checked(picked.as_ref() == Some(&s.path))
            })
            .collect()
    }
}
