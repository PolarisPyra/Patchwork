//! Patchwork's window, drawn with GPUI over the core, its folders and its database.

#![expect(
    clippy::unused_self,
    reason = "a view acts through its `Context<Self>`, so some of its methods never read the view itself"
)]

pub use patchwork_startup::start as start_trace;
use patchwork_startup::{Event, FirstFrame, Look, mark};

mod background;
mod background_picker;
mod bars;
mod canvas;
mod chat;
mod dialogs;
mod dock;
mod frame_pacing;
mod machines;
mod nav;
mod onboarding;
mod taskboard;
mod panels;
mod shortcuts;
mod row_menu;
mod search;
mod settings;
mod sidebar;
mod title_bar;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod tray;
mod source_control;
mod updates;
mod usage;
mod window;
mod window_frame;
mod screens;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt;
use futures::FutureExt as _;
use futures::channel::{mpsc, oneshot};
use gpui::{
    App, Bounds, Task, Window, WindowHandle, Font, FontStyle, FontWeight, SharedString, TextRun,
    TitlebarOptions, WindowAppearance, WindowBounds, WindowOptions, WindowTextSystem, div, font,
    prelude::*, px, size,
};
use quilt_base::Root;
use patchwork_services::core::Core;
use patchwork_services::platform::Dirs;

use patchwork_ui::chat::sigils;
use patchwork_ui::actions::{Quit, app_title};
use patchwork_ui as theme;
use crate::window::Workspace;

/// What a font is set in to warm it: letters, figures and the marks prose is full of.
const FONT_SAMPLE: &str =
    "Sphinx of black quartz, judge my vow. 0123456789 (a-z) \u{2022} \u{2026}";

/// Outer geometry shared by the startup shell and live window frame.
const WINDOW_INSET: u32 = 20;
const WINDOW_RADIUS: u32 = 10;

/// The size the window opens at, its shadow included.
const WINDOW_SIZE: (u32, u32) = (1600, 960);

/// The file in the cache folder that holds the window's colors for the next start.
const LOOK_FILE: &str = "window-look";

/// How often a scheduled task is looked for. A tick that finds nothing to start does no work.
const SCHEDULED_TICK: Duration = Duration::from_secs(30);

/// Whether this process was launched with `--standby`, which stays in the tray.
struct Standby(bool);
impl gpui::Global for Standby {}

/// Whether `PATCHWORK_NO_RESIDENT` disables keeping the app in the system tray on close.
fn resident_disabled_by_env() -> bool {
    std::env::var_os("PATCHWORK_NO_RESIDENT").is_some_and(|value| !value.is_empty() && value != "0")
}

/// Whether closing the window should minimize to the system tray instead of quitting.
fn should_close_to_tray(core: &Core, standby: bool) -> bool {
    !resident_disabled_by_env() && (standby || core.settings().close_to_tray)
}

/// Whether closing the window currently minimizes to the system tray instead of quitting.
#[cfg(not(target_os = "windows"))]
pub(crate) fn closes_to_tray(cx: &App) -> bool {
    if resident_disabled_by_env() {
        return false;
    }
    cx.try_global::<Standby>().is_some_and(|mode| mode.0)
        || patchwork_client::AppState::get(cx).settings.close_to_tray
}

/// Applies the General -> "Close to systray" toggle to the live tray icon.
pub(crate) fn sync_close_to_tray(enabled: bool, cx: &mut App) {
    let standby = cx.try_global::<Standby>().is_some_and(|mode| mode.0);
    let active = !resident_disabled_by_env() && (standby || enabled);
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    tray::set_enabled(active, cx);
}

/// Runs the helper the first argument names and returns its exit code, or None to open the app.
/// Without this, every hook or relay an agent starts would open another Patchwork window.
fn run_helper() -> Option<i32> {
    use patchwork_services::core::source_control;
    // Git and ssh start this binary to ask a sign-in question, with the question alone.
    if std::env::var_os(source_control::ASKPASS_ENV).is_some() && std::env::args().len() == 2 {
        return Some(source_control::run_askpass());
    }
    let arg = std::env::args().nth(1)?;
    patchwork_services::core::helper_role(&arg).map(|run| run())
}

/// Starts the tasks whose time or event has come, on timers of their own, for the life of the
/// app, and listens for the webhooks that start tasks.
fn start_scheduled_tasks(core: Arc<Core>) {
    core.listen_for_webhooks();
    let timed = Arc::clone(&core);
    std::thread::Builder::new()
        .name("scheduled-tasks".into())
        .spawn(move || {
            loop {
                for name in timed.run_due_scheduled_tasks() {
                    log::info!(name:%; "scheduled task started: {{name}}");
                }
                std::thread::sleep(SCHEDULED_TICK);
            }
        })
        .map_or_else(
            |e| log::warn!(error:% = e; "scheduled tasks will not run: {{error}}"),
            |_| (),
        );
    // GitHub event polling shells out to `gh`, so keep it on a separate thread from time-based
    // schedules.
    std::thread::Builder::new()
        .name("scheduled-events".into())
        .spawn(move || {
            loop {
                for name in core.run_due_event_tasks() {
                    log::info!(name:%; "scheduled event task started: {{name}}");
                }
                std::thread::sleep(SCHEDULED_TICK);
            }
        })
        .map_or_else(
            |e| log::warn!(error:% = e; "scheduled event tasks will not run: {{error}}"),
            |_| (),
        );
}

static FONTS_WARMED: AtomicBool = AtomicBool::new(false);

/// Warms the remaining fonts on the next frame, once the first chat with rows has been laid
/// out. Its text is shaped by then: warming any earlier holds the text system's lock through
/// that chat's first layout, which runs several times longer while it waits.
pub(crate) fn prewarm_fonts_after(window: &gpui::Window) {
    if !FONTS_WARMED.load(Ordering::Relaxed) {
        window.on_next_frame(|_, cx| prewarm_fonts(cx));
    }
}

/// Finds each font's fallbacks before any text needs them. The first line in a weight or style
/// not seen yet otherwise reads every installed font while a frame waits, which with a few
/// thousand fonts stalls a scroll for a frame or two. One font at a time, so a frame can shape
/// text in between.
///
/// Each is then set in a line nobody sees, which reads its file: the first chat opened would
/// otherwise read several in the frame that draws it.
fn prewarm_fonts(cx: &App) {
    if FONTS_WARMED.swap(true, Ordering::Relaxed) {
        return;
    }
    let families = [
        SharedString::new_static(theme::FONT_UI),
        SharedString::new_static(theme::FONT_MONO),
        theme::font_ui(),
        theme::font_mono(),
    ];
    let fonts = fonts_of(
        families,
        &[
            FontWeight::NORMAL,
            FontWeight::MEDIUM,
            FontWeight::SEMIBOLD,
            FontWeight::BOLD,
        ],
        &[FontStyle::Normal, FontStyle::Italic],
    );
    let text_system = Arc::clone(cx.text_system());
    cx.background_spawn(async move { warm_fonts(&text_system, fonts) })
        .detach();
}

/// Each family in each weight and style, once.
fn fonts_of(
    families: impl IntoIterator<Item = SharedString>,
    weights: &[FontWeight],
    styles: &[FontStyle],
) -> Vec<Font> {
    let mut families = families.into_iter().collect::<Vec<_>>();
    families.sort();
    families.dedup();
    let mut fonts = Vec::new();
    for family in families {
        for &weight in weights {
            for &style in styles {
                fonts.push(Font {
                    weight,
                    style,
                    ..font(family.clone())
                });
            }
        }
    }
    fonts
}

fn warm_fonts(text_system: &Arc<gpui::TextSystem>, fonts: Vec<Font>) {
    let lines = WindowTextSystem::new(Arc::clone(text_system));
    for font in fonts {
        text_system.prewarm_fonts(std::slice::from_ref(&font));
        let run = TextRun {
            len: FONT_SAMPLE.len(),
            font,
            ..TextRun::default()
        };
        lines.layout_line(FONT_SAMPLE, px(13.), std::slice::from_ref(&run), None);
        // An empty line, as an empty field is, is shaped in the text system's default font.
        lines.layout_line("", px(13.), &[TextRun { len: 0, ..run }], None);
    }
}

/// Applies each message `received` brings to the window's workspace, in order, until the
/// channel or the window closes.
fn forward<T: 'static>(
    window: WindowHandle<Root>,
    mut received: mpsc::UnboundedReceiver<T>,
    cx: &App,
    apply: impl Fn(&mut Workspace, T, &mut Window, &mut Context<Workspace>) + 'static,
) {
    cx.spawn(async move |cx| {
        while let Some(mut message) = received.next().await {
            // A continuously ready channel never yields to the native event loop.
            // Bound each burst so input and WM_PAINT can run between batches.
            let mut start = std::time::Instant::now();
            loop {
                let applied = with_workspace(window, cx, |workspace, window, cx| {
                    apply(workspace, message, window, cx);
                });
                if applied.is_none() {
                    return;
                }
                let Ok(next) = received.try_recv() else {
                    break;
                };
                message = next;
                if start.elapsed() >= Duration::from_millis(4) {
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await;
                    start = std::time::Instant::now();
                }
            }
        }
    })
    .detach();
}

/// Runs `f` on the workspace `window` shows inside quilt-base's [`Root`].
/// `None` once the window has closed.
fn with_workspace<C: gpui::AppContext, R>(
    window: WindowHandle<Root>,
    cx: &mut C,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
) -> Option<R> {
    window
        .update(cx, |root, window, cx| {
            let workspace = root.view().clone().downcast::<Workspace>().ok()?;
            Some(workspace.update(cx, |workspace, cx| f(workspace, window, cx)))
        })
        .ok()
        .flatten()
}

/// The window's empty surfaces, for when the workspace is not ready by the renderer's first
/// frame. GPUI renders this shell using the saved theme.
struct Shell(FirstFrame);

impl Render for Shell {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let frame = self.0;
        let [inset, radius] = [frame.inset, frame.radius].map(logical);
        let gpui::Decorations::Client { tiling } = window.window_decorations() else {
            return surfaces(&frame).into_any_element();
        };
        window.set_client_inset(inset);
        let free = !tiling.is_tiled();
        let view = div()
            .size_full()
            .when(!tiling.top, |d| d.pt(inset))
            .when(!tiling.right, |d| d.pr(inset))
            .when(!tiling.bottom, |d| d.pb(inset))
            .when(!tiling.left, |d| d.pl(inset))
            .child(
                surfaces(&frame)
                    .border_color(paint(frame.look.border))
                    .when(!tiling.top, gpui::Styled::border_t_1)
                    .when(!tiling.right, gpui::Styled::border_r_1)
                    .when(!tiling.bottom, gpui::Styled::border_b_1)
                    .when(!tiling.left, gpui::Styled::border_l_1)
                    .when(free, |d| {
                        d.rounded(radius).shadow(
                            patchwork_startup::SHADOWS
                                .map(|shadow| gpui::BoxShadow {
                                    color: gpui::black().opacity(shadow.alpha),
                                    blur_radius: px(shadow.blur),
                                    spread_radius: px(shadow.spread),
                                    offset: gpui::point(px(0.), px(shadow.offset)),
                                    inset: false,
                                })
                                .to_vec(),
                        )
                    }),
            );
        mark(Event::Render);
        view.into_any_element()
    }
}

/// The bars, sidebar and content area of an empty window.
fn surfaces(frame: &FirstFrame) -> gpui::Div {
    let look = frame.look;
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(paint(look.app))
        .child(div().h(logical(frame.toolbar)).flex_none())
        .child(
            div()
                .flex_1()
                .flex()
                .child(div().w(logical(frame.activity_bar)).flex_none())
                .child(
                    div()
                        .w(logical(frame.sidebar))
                        .flex_none()
                        .bg(paint(look.panel)),
                )
                .child(div().flex_1().bg(paint(look.editor))),
        )
        .child(div().h(logical(frame.status_bar)).flex_none())
}

#[expect(
    clippy::cast_precision_loss,
    reason = "the sizes of the window and its parts are at most a few thousand pixels"
)]
fn logical(size: u32) -> gpui::Pixels {
    px(size as f32)
}

fn paint(color: patchwork_startup::Color) -> gpui::Rgba {
    gpui::rgba(u32::from_be_bytes(color))
}

/// The colors in `theme` that the next start's first frame needs.
fn look_of(theme: &theme::Theme, appearance: WindowAppearance) -> Look {
    let bytes = |color: gpui::Hsla| u32::from(gpui::Rgba::from(color)).to_be_bytes();
    Look {
        system_dark: matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        app: bytes(theme.bg_app),
        panel: bytes(theme.bg_panel),
        editor: bytes(theme.bg_editor),
        border: bytes(theme.border),
    }
}

/// The empty window in the colors it last had, or the light theme's on the first start, until
/// the desktop says otherwise.
fn first_frame(saved: Option<Look>) -> FirstFrame {
    let look = saved.unwrap_or_else(|| look_of(&theme::Theme::light(), WindowAppearance::Light));
    FirstFrame {
        look,
        inset: WINDOW_INSET,
        radius: WINDOW_RADIUS,
        toolbar: whole(theme::TOOLBAR_H),
        status_bar: whole(theme::STATUSBAR_H),
        activity_bar: whole(theme::ACTIVITY_BAR_W),
        sidebar: whole(window::SIDEBAR_WIDTH),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the sizes of the window's parts are small, positive and whole"
)]
const fn whole(size: f32) -> u32 {
    size as u32
}

/// Saves the window's colors for the next start's first frame, now and whenever they change.
fn remember_look(path: std::path::PathBuf, saved: Option<Look>, window: &Window, cx: &mut App) {
    let handle = window.window_handle();
    let last = std::cell::Cell::new(saved);
    let save = move |appearance: WindowAppearance, cx: &mut App| {
        let look = look_of(theme::theme(cx), appearance);
        if last.replace(Some(look)) == Some(look) {
            return;
        }
        let path = path.clone();
        cx.background_spawn(async move {
            if let Err(e) = look.save(&path) {
                log::warn!(error:% = e; "could not save the window's colors: {{error}}");
            }
        })
        .detach();
    };
    save(window.appearance(), cx);
    let save = std::rc::Rc::new(save);
    cx.observe_global::<theme::Theme>(move |cx| {
        let save = std::rc::Rc::clone(&save);
        // The theme can change while the window is being drawn or handled.
        cx.defer(move |cx| {
            if let Ok(appearance) = handle.update(cx, |_, window, _| window.appearance()) {
                save(appearance, cx);
            }
        });
    })
    .detach();
}

/// Starts the core's background services once the window is open, off the boot critical path.
fn start_background_services(core: Arc<Core>) {
    let _ = std::thread::Builder::new()
        .name("start-services".into())
        .spawn(move || {
            // The chat apps: the core reaches them through the hooks this sets, and the
            // Patchwork that owns the data connects them.
            patchwork_services::gateway::install(&core);
            start_scheduled_tasks(Arc::clone(&core));
            core.start_update_checks();
            core.start_limit_resumes();
            core.start_worktree_cleanup();
            // Only the Patchwork that owns the data serves phones and browsers; start_server
            // checks.
            core.start_server();
        });
}

/// What the window was built with.
enum Content {
    /// The data and fonts were ready before the renderer was.
    Workspace(Arc<Core>),
    /// They were not, so the empty window shows until this ends.
    Shell(Task<Result<Arc<Core>, patchwork_services::core::Error>>),
}

/// Lets browsers show their pages in `window`.
#[expect(unsafe_code, reason = "shares the window system's connection")]
fn share_window(window: &gpui::Window) {
    // SAFETY: gpui keeps its connection for as long as the app runs, and quitting ends every
    // browser before it lets go of it.
    unsafe { patchwork_webview::connect(window) };
}

/// Quilt's root with the workspace in it, once the data and fonts have loaded.
fn open_workspace(
    core: &Arc<Core>,
    standby: bool,
    look_path: std::path::PathBuf,
    look: Option<Look>,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> Root {
    patchwork_ui::init_ui(cx);
    patchwork_ui::init_menus(cx);
    patchwork_ui::init_overlays(cx);
    patchwork_ui::init_toasts(cx);
    Root::register_plugin::<window_frame::WindowFrame>(cx, |_, _| {
        window_frame::WindowFrame::default()
    });
    mark(Event::Kit);
    let workspace = mount_workspace(Arc::clone(core), standby, window, cx);
    frame_pacing::trace(window);
    remember_look(look_path, look, window, cx);
    Root::new(workspace, window, cx)
}

/// Mount the workspace only once both background tasks have completed.
fn mount_workspace(
    core: Arc<Core>,
    standby: bool,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Entity<Workspace> {
    cx.set_global(Standby(standby));
    crate::settings::bind_keys(&core, cx);
    cx.set_global(sigils::from_saved(core.state(sigils::STATE_KEY).as_deref()));
    if core.state(canvas::LAYOUT_KEY).as_deref() == Some("split") {
        cx.set_global(canvas::Layout(crate::canvas::DiffMode::Split));
    }
    let settings = core.settings();
    crate::settings::show_app_icon(&settings, cx);
    patchwork_ui::text::markdown::set_copy_as_plain_text(settings.copy_as_plain_text, cx);
    cx.set_prompt_builder(theme::prompt_dialog);
    let quitting_app = Arc::new(AtomicBool::new(false));
    let quit_action = Arc::clone(&quitting_app);
    cx.on_action(move |_: &Quit, cx| {
        quit_action.store(true, Ordering::Relaxed);
        cx.quit();
    });
    // When "Close to systray" is enabled (or in `--standby` mode), closing the window minimizes
    // it so the app stays reachable from the tray. Otherwise closing the window quits cleanly.
    let close_core = Arc::clone(&core);
    let quit_close = Arc::clone(&quitting_app);
    window.on_window_should_close(cx, move |window, _| {
        if quit_close.load(Ordering::Relaxed) || !should_close_to_tray(&close_core, standby) {
            true
        } else {
            window.minimize_window();
            false
        }
    });
    let quitting = Arc::clone(&core);
    let quit_hook = Arc::clone(&quitting_app);
    cx.on_app_quit(move |cx| {
        quit_hook.store(true, Ordering::Relaxed);
        let quitting = Arc::clone(&quitting);
        let executor = cx.background_executor().clone();
        async move {
            let (done_tx, done_rx) = oneshot::channel::<()>();
            let _ = std::thread::Builder::new()
                .name("app-quit-cleanup".into())
                .spawn(move || {
                    std::thread::scope(|s| {
                        s.spawn(|| {
                            patchwork_services::platform::processes::instance::cleanup_wake_socket(
                            );
                        });
                        s.spawn(|| quitting.stop_agents());
                        s.spawn(|| quitting.terminals.kill_all());
                        s.spawn(patchwork_services::core::mcp::shutdown);
                        s.spawn(patchwork_services::platform::ssh::close_all);
                    });
                    let _ = done_tx.send(());
                });
            let _ =
                futures::future::select(done_rx, executor.timer(Duration::from_millis(3500))).await;
        }
    })
    .detach();
    patchwork_client::init_local(Arc::clone(&core), cx);
    theme::apply(core.applied_theme(), window.appearance(), cx);
    mark(Event::Theme);
    let workspace = cx.new(|cx| Workspace::new(core, window, cx));
    let drafts_ws = workspace.downgrade();
    cx.on_app_quit(move |cx| {
        let (draft_flush, state_flush) = drafts_ws
            .update(cx, |ws, cx| {
                (ws.take_quit_draft_flush(cx), ws.take_quit_state_flush())
            })
            .ok()
            .map_or((None, None), |(draft, state)| {
                (
                    (!draft.is_empty()).then_some(draft),
                    (!state.is_empty()).then_some(state),
                )
            });
        let executor = cx.background_executor().clone();
        async move {
            if draft_flush.is_none() && state_flush.is_none() {
                return;
            }
            let (done_tx, done_rx) = oneshot::channel::<()>();
            let _ = std::thread::Builder::new()
                .name("app-quit-flush".into())
                .spawn(move || {
                    if let Some(flush) = draft_flush {
                        flush.run();
                    }
                    if let Some(flush) = state_flush {
                        flush.run();
                    }
                    let _ = done_tx.send(());
                });
            let _ =
                futures::future::select(done_rx, executor.timer(Duration::from_millis(1500))).await;
        }
    })
    .detach();
    mark(Event::Workspace);
    workspace
}

#[expect(
    clippy::print_stderr,
    reason = "the logger needs the folders that are missing"
)]
fn report_missing_dirs() {
    eprintln!("Patchwork could not find the folders to keep its data in");
}

pub fn run() -> i32 {
    // Before anything holds a key: the app, and the helpers that are handed one.
    let dumps = patchwork_services::platform::machine::memory::deny_dumps();
    // Agents start this binary as a helper, without the window: a hook, a relay or a bridge.
    if let Some(code) = run_helper() {
        return code;
    }
    // The platform's folders: the XDG ones on Linux, `Library` on macOS, and `AppData` on
    // Windows, the ones earlier versions of Patchwork used.
    let (Some(config), Some(data), Some(cache)) = (
        dirs::config_dir(),
        dirs::data_local_dir(),
        dirs::cache_dir(),
    ) else {
        report_missing_dirs();
        return 1;
    };
    let dirs = Dirs::new(&config, &data, &cache);
    // Register the resolved folders immediately so nothing can lock `dirs()` to empty paths
    // before `Core::open` runs on its background thread.
    patchwork_services::platform::files::dirs::init(dirs.clone());
    #[cfg(windows)]
    patchwork_ui::set_system_openers(patchwork_ui::SystemOpeners {
        open_path: patchwork_services::platform::open_path,
        reveal_path: patchwork_services::platform::reveal_path,
        open_url: patchwork_services::platform::open_url,
    });
    // `--standby` starts the app minimized, as at login, ready for the first launch to raise.
    let standby = std::env::args().skip(1).any(|arg| arg == "--standby");
    // Opened a second time, the app hands off to the one already running: one message on its
    // wake socket, which shows its window, and this process exits before any window or GPU work.
    // In standby mode, exit quietly if an instance already owns the data folder.
    if standby {
        if patchwork_services::platform::processes::instance::is_running(&dirs.data) {
            return 0;
        }
    } else if patchwork_services::platform::processes::instance::raise_running(&dirs.data) {
        return 0;
    }
    // Before the app's memory grows; the helpers above are left as they were.
    let pages = patchwork_services::platform::machine::memory::small_pages();
    // Before any thread starts, as it sets the environment the renderer reads.
    patchwork_services::platform::machine::graphics::skip_software_drivers();
    // The logos crate names an API model's provider from the providers saved in Patchwork's data.
    patchwork_ui::logos::set_api_provider_loader(
        patchwork_services::core::provider::api::providers,
    );
    // A debug build keeps its chat folders apart from the released app's, as it does its data.
    let app_data = data.join(if cfg!(debug_assertions) {
        "dev.patchwork.ade-dev"
    } else {
        "dev.patchwork.ade"
    });
    let look_path = dirs.cache.join(LOOK_FILE);
    let look = Look::load(&look_path);
    let first_frame = first_frame(look);
    // Before the platform starts, so a failure there is logged too.
    patchwork_services::lifecycle::logging::start_main_log(&dirs.logs);
    if let Err(e) = dumps {
        log::warn!(error:% = e; "a crash could write Patchwork's memory to a core file: {{error}}");
    }
    if let Err(e) = pages {
        log::warn!(error:% = e; "Patchwork's memory may be counted in huge pages: {{error}}");
    }
    mark(Event::PlatformStart);
    let platform = gpui_platform::current_platform(false);
    mark(Event::Platform);
    let app = gpui::Application::with_platform(platform);
    mark(Event::Application);
    let app = app.with_assets(theme::Assets);
    mark(Event::Assets);
    app.run(move |cx: &mut App| {
        mark(Event::Run);
        patchwork_clipboard::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // The data and the fonts load beside the graphics driver, which takes longer, so the
        // renderer's first frame is usually the workspace.
        let (events, received) = mpsc::unbounded();
        let sink = Box::new(move |event| {
            let _ = events.unbounded_send(event);
        });
        let text = Arc::clone(cx.text_system());
        let (added, fonts) = oneshot::channel();
        cx.background_spawn(async move {
            mark(Event::FontStart);
            let _ = added.send(text.add_fonts(theme::fonts()));
            mark(Event::Fonts);
            // While the window opens, which takes longer: the first frame's text would
            // otherwise read every installed font while the frame waits.
            let ui = SharedString::new_static(theme::FONT_UI);
            let mono = SharedString::new_static(theme::FONT_MONO);
            let mut first = fonts_of(
                [ui],
                &[
                    FontWeight::NORMAL,
                    FontWeight::MEDIUM,
                    FontWeight::SEMIBOLD,
                    FontWeight::BOLD,
                ],
                &[FontStyle::Normal],
            );
            first.extend(fonts_of(
                [mono],
                &[FontWeight::NORMAL, FontWeight::BOLD],
                &[FontStyle::Normal],
            ));
            warm_fonts(&text, first);
            mark(Event::FontsWarm);
        })
        .detach();
        let mut loaded = cx.background_spawn(async move {
            mark(Event::CoreStart);
            let core = Core::open(&dirs, &app_data, sink);
            mark(Event::CoreReady);
            if let Ok(Err(e)) = fonts.await {
                log::warn!(error:% = e; "could not load the fonts: {{error}}");
            }
            core
        });
        let (built, content) = oneshot::channel();
        let bounds = WindowBounds::Windowed(Bounds::centered(
            None,
            size(logical(WINDOW_SIZE.0), logical(WINDOW_SIZE.1)),
            cx,
        ));
        mark(Event::OpenWindow);
        let look_file = look_path.clone();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(size(logical(480), logical(360))),
                titlebar: Some(TitlebarOptions {
                    title: Some(app_title().into()),
                    appears_transparent: true,
                    traffic_light_position: Some(gpui::point(px(9.), px(9.))),
                }),
                window_decorations: Some(gpui::WindowDecorations::Client),
                app_owns_titlebar_drag: true,
                // Keep visible animations smooth when another window has focus.
                inactive_frame_interval: None,
                // The launcher entry's name, which a Wayland desktop finds the window's icon by.
                app_id: Some("dev.patchwork.ade".into()),
                ..Default::default()
            },
            move |window, cx| {
                mark(Event::Window);
                // Browsers the agent starts from here on can be shown in the window.
                share_window(window);
                // Poll once. If startup is still pending, keep the same task alive
                // and mount the workspace as soon as the window and data are ready.
                let content = match (&mut loaded).now_or_never() {
                    Some(Ok(core)) => Content::Workspace(core),
                    Some(Err(e)) => Content::Shell(Task::ready(Err(e))),
                    None => Content::Shell(loaded),
                };
                let root = cx.new(|cx| match &content {
                    Content::Workspace(core) => {
                        open_workspace(core, standby, look_file, look, window, cx)
                    }
                    Content::Shell(_) => {
                        let shell = cx.new(|_| Shell(first_frame));
                        Root::new(shell, window, cx)
                    }
                });
                let _ = built.send(content);
                root
            },
        );
        cx.spawn(async move |cx| {
            let window = match opening.await {
                Ok(window) => window,
                Err(e) => {
                    log::error!(error:% = e; "could not open the window: {{error}}");
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            mark(Event::Draw);
            // The first frame the renderer draws is the window's first frame; mark it here so
            // the boot trace has a submission point without renderer hooks.
            let _ = window.update(cx, |_, window, _| {
                window.on_next_frame(move |_, _| {
                    patchwork_startup::submitted();
                    patchwork_startup::presented();
                });
            });
            let Ok(content) = content.await else { return };
            let core = match content {
                Content::Workspace(core) => core,
                Content::Shell(loading) => {
                    let core = match loading.await {
                        Ok(core) => core,
                        Err(e) => {
                            log::error!(error:% = e; "could not open Patchwork's data: {{error}}");
                            cx.update(|cx| cx.quit());
                            return;
                        }
                    };
                    let replaced = window.update(cx, |root, window, cx| {
                        *root = open_workspace(&core, standby, look_path, look, window, cx);
                        cx.notify();
                    });
                    if replaced.is_err() {
                        return;
                    }
                    let _ = window.update(cx, |_, window, _| {
                        window.on_next_frame(move |_, _| {
                            patchwork_startup::submitted();
                            patchwork_startup::presented();
                        });
                    });
                    core
                }
            };
            cx.update(|cx| {
                patchwork_services::lifecycle::updates::confirm_startup();
                start_background_services(Arc::clone(&core));
                #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
                tray::init(
                    Arc::clone(&core),
                    window,
                    should_close_to_tray(&core, standby),
                    cx,
                );
                // In standby mode, minimize once warmed and prewarm the remaining fonts while idle.
                // Otherwise the first chat drawn warms them, after its own text is shaped.
                let _ = window.update(cx, |_, window, _| {
                    window.on_next_frame(move |window, cx| {
                        if standby {
                            window.minimize_window();
                            prewarm_fonts(cx);
                        }
                    });
                });
                patchwork_ui::chat::on_preview(cx, move |preview, cx| {
                    cx.defer(move |cx| {
                        let _ = with_workspace(window, cx, |workspace, _, cx| {
                            workspace.dialogs_mut(cx, |dialogs| dialogs.preview = preview);
                        });
                    });
                });
                // A click on a file a reply links opens it in the file panel. The click lands while the
                // window is being handled, so the panel opens just after.
                patchwork_ui::text::links::on_file_link(cx, move |path, _, cx| {
                    cx.defer(move |cx| {
                        let _ = with_workspace(window, cx, |workspace, window, cx| {
                            workspace.open_linked_file(&path, window, cx);
                        });
                    });
                });
                patchwork_ui::text::links::on_chat_link(cx, move |id, _, cx| {
                    cx.defer(move |cx| {
                        let _ = with_workspace(window, cx, |workspace, _, cx| {
                            workspace.open_chat(&id, cx);
                        });
                    });
                });
                // Turns the last session's closing cut off carry on, now there is a window to show them.
                // Resumed, or with Settings set to ask, counted for the card that asks.
                let resuming = Arc::clone(&core);
                let waiting = cx.background_spawn(async move { resuming.resume_at_launch() });
                cx.spawn(async move |cx| {
                    let waiting = waiting.await;
                    if waiting > 0 {
                        let _ = with_workspace(window, cx, |workspace, window, cx| {
                            workspace.ask_to_resume(waiting, window, cx);
                        });
                    }
                })
                .detach();
                // Patchwork notifies while its window is out of focus, and a click on a notification
                // opens its chat.
                let _ = window.update(cx, |_, window, cx| {
                    let focused = Arc::clone(&core);
                    focused.set_window_focused(window.is_window_active());
                    focused.note_activity();
                    cx.observe_window_activation(window, move |_, window, _| {
                        focused.set_window_focused(window.is_window_active());
                        focused.note_activity();
                    })
                    .detach();
                });
                // A vault that locks when Patchwork is left alone counts from the last key.
                let typed = Arc::clone(&core);
                cx.intercept_keystrokes(move |_, _, _| typed.note_activity())
                    .detach();
                cx.on_system_notification_response(move |response, cx| {
                    let chat_id = response
                        .tag
                        .split_once('|')
                        .map_or(response.tag.as_ref(), |(id, _)| id)
                        .to_string();
                    let _ = with_workspace(window, cx, |workspace, window, cx| {
                        cx.activate(true);
                        window.activate_window();
                        if chat_id == updates::CLI_UPDATE_TAG {
                            workspace.open_settings(Some("providers"), window, cx);
                        } else {
                            workspace.open_chat(&chat_id, cx);
                        }
                    });
                });
                // What the core sends arrives on the core's threads and is applied here, in order.
                forward(window, received, cx, Workspace::on_core);
                if !standby {
                    cx.activate(true);
                }
            });
        })
        .detach();
    });
    0
}
