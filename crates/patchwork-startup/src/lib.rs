//! First occurrence of each boot event. No formatting or I/O in timestamp capture.
mod first_frame;

pub use first_frame::{Color, FirstFrame, Look, SHADOWS, Shadow, assume_system_dark, system_was_dark};

use std::io::Write as _;
use std::sync::OnceLock;
use std::time::Instant;

static FRAME_TRACE: OnceLock<bool> = OnceLock::new();

/// Opt-in wall clock diagnostics for each workspace render and surface draw.
#[must_use]
pub fn frame_timer() -> Option<Instant> {
    (*FRAME_TRACE.get_or_init(|| std::env::var_os("PATCHWORK_FRAME_TRACE").is_some()))
        .then(Instant::now)
}

/// Report one per-frame diagnostic line while [`frame_timer`] is on.
///
/// Diagnostics go to standard error so they never reach the window, and stay off unless
/// `PATCHWORK_FRAME_TRACE` is set, so a launch benchmark is not inflated by them.
pub fn frame_report(line: &str) {
    if *FRAME_TRACE.get_or_init(|| std::env::var_os("PATCHWORK_FRAME_TRACE").is_some()) {
        let _ = writeln!(std::io::stderr().lock(), "{line}");
    }
}

static START: OnceLock<Instant> = OnceLock::new();

/// Start at the desktop entry point. Helper invocations never print a frame report.
pub fn start(entry: Instant) {
    if std::env::var_os("PATCHWORK_BOOT_TRACE").is_some() {
        let _ = START.set(entry);
    }
}

macro_rules! events {
    ($($event:ident),+) => {
        /// Startup milestones, shared by the application and the renderer.
        #[derive(Debug, Clone, Copy)]
        pub enum Event { $($event),+ }
        const EVENTS: &[Event] = &[$(Event::$event),+];
    };
}

events!(
    PlatformStart,
    Platform,
    Application,
    Assets,
    Run,
    FontStart,
    Fonts,
    FontsWarm,
    Kit,
    OpenWindow,
    Renderer,
    Adapter,
    Device,
    Configured,
    Surface,
    GpuReady,
    GpuJoined,
    Pipelines,
    Shaders,
    PipelinesDone,
    Window,
    CoreStart,
    CoreReady,
    Theme,
    Workspace,
    Render,
    Draw,
    Acquire,
    Acquired,
    Submit,
    Present,
    WorkspaceRender,
    WorkspaceSubmit
);

static TIMES: [OnceLock<Instant>; EVENTS.len()] = [const { OnceLock::new() }; EVENTS.len()];

/// Record a monotonic timestamp once, even across worker threads.
#[inline]
pub fn mark(event: Event) {
    if START.get().is_some() {
        TIMES[event as usize].get_or_init(Instant::now);
    }
}

/// The first successful surface submission, and later the first populated workspace.
pub fn submitted() {
    mark(Event::Submit);
    if TIMES[Event::WorkspaceRender as usize].get().is_some() {
        mark(Event::WorkspaceSubmit);
    }
}

/// Emit a single line per milestone after presentation, outside the measured interval.
pub fn presented() {
    static FIRST: OnceLock<()> = OnceLock::new();
    static READY: OnceLock<()> = OnceLock::new();
    let Some(start) = START.get() else { return };
    mark(Event::Present);
    let ready = TIMES[Event::WorkspaceSubmit as usize].get().is_some();
    let once = if ready { &READY } else { &FIRST };
    if once.set(()).is_err() {
        return;
    }
    let mut out = std::io::stderr().lock();
    let _ = write!(out, "patchwork-boot Main=0");
    for event in EVENTS {
        if let Some(time) = TIMES[*event as usize].get() {
            let _ = write!(
                out,
                " {event:?}={}",
                time.duration_since(*start).as_micros()
            );
        }
    }
    let _ = writeln!(out, " Report={}", start.elapsed().as_micros());
}
