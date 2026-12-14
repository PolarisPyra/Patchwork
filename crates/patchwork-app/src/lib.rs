//! Patchwork's window, drawn with GPUI over the core, its folders and its database.

#![expect(
    clippy::unused_self,
    reason = "a view acts through its `Context<Self>`, so some of its methods never read the view itself"
)]

mod background;
mod background_picker;
mod bars;
mod canvas;
mod chat;
mod dialogs;
mod dock;
mod machines;
mod nav;
mod onboarding;
mod orchestrator;
mod panels;
mod shortcuts;
mod row_menu;
mod search;
mod settings;
mod sidebar;
mod title_bar;
mod source_control;
mod updates;
mod usage;
mod window;
mod screens;

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, Bounds, Window, WindowHandle, Font, FontStyle, FontWeight, TextRenderingMode,
    TitlebarOptions, WindowBounds, WindowOptions, font, prelude::*, px, size,
};
use gpui::component::Root;
use patchwork_services::core::Core;
use patchwork_services::platform::Dirs;

use patchwork_ui::chat::sigils;
use patchwork_ui::actions::{APP_TITLE, Quit};
use patchwork_ui as theme;
use crate::window::Workspace;

/// How often a scheduled task is looked for. A tick that finds nothing to start does no work.
const SCHEDULED_TICK: Duration = Duration::from_secs(30);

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

/// Starts the tasks whose time or event has come, on a timer of its own, for the life of the
/// app, and listens for the webhooks that start tasks.
fn start_scheduled_tasks(core: Arc<Core>) {
    core.listen_for_webhooks();
    std::thread::Builder::new()
        .name("scheduled-tasks".into())
        .spawn(move || {
            loop {
                for name in core.run_due_scheduled_tasks() {
                    log::info!(name:%; "scheduled task started: {{name}}");
                }
                std::thread::sleep(SCHEDULED_TICK);
            }
        })
        .map_or_else(
            |e| log::warn!(error:% = e; "scheduled tasks will not run: {{error}}"),
            |_| (),
        );
}

/// Finds each font's fallbacks before any text needs them. The first line in a weight or style
/// not seen yet otherwise reads every installed font while a frame waits, which with a few
/// thousand fonts stalls a scroll for a frame or two. One font at a time, so a frame can shape
/// text in between.
fn prewarm_fonts(cx: &App) {
    let mut fonts = Vec::new();
    for family in [theme::FONT_UI, theme::FONT_MONO] {
        for weight in [
            FontWeight::NORMAL,
            FontWeight::MEDIUM,
            FontWeight::SEMIBOLD,
            FontWeight::BOLD,
        ] {
            for style in [FontStyle::Normal, FontStyle::Italic] {
                fonts.push(Font {
                    weight,
                    style,
                    ..font(family)
                });
            }
        }
    }
    let text_system = Arc::clone(cx.text_system());
    cx.background_spawn(async move {
        for font in fonts {
            text_system.prewarm_fonts(&[font]);
        }
    })
    .detach();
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
        while let Some(message) = received.next().await {
            let applied = with_workspace(window, cx, |workspace, window, cx| {
                apply(workspace, message, window, cx);
            });
            if applied.is_none() {
                break;
            }
        }
    })
    .detach();
}

/// Runs `f` on the workspace `window` shows inside gpui-kit's [`Root`].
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

pub fn run() -> i32 {
    // Before anything holds a key: the app, and the helpers that are handed one.
    let dumps = patchwork_services::lifecycle::crash::harden_process();
    // Agents start this binary as a helper, without the window: a hook, a relay or a bridge.
    if let Some(code) = run_helper() {
        return code;
    }
    // Before the app's memory grows; the helpers above are left as they were.
    let pages = patchwork_services::platform::machine::memory::small_pages();
    // The platform's folders: the XDG ones on Linux, `Library` on macOS, and `AppData` on
    // Windows, the ones earlier versions of Patchwork used.
    let (Some(config), Some(data), Some(cache)) = (
        dirs::config_dir(),
        dirs::data_local_dir(),
        dirs::cache_dir(),
    ) else {
        log::error!("Patchwork could not find the folders to keep its data in");
        return 0;
    };
    let dirs = Dirs::new(&config, &data, &cache);
    // Opened a second time, the app shows the window it already has instead of another.
    if patchwork_services::platform::processes::instance::raise_running(&dirs.data) {
        return 0;
    }
    patchwork_services::lifecycle::logging::start_main_log(&dirs.logs);
    if let Err(e) = dumps {
        log::warn!(error:% = e; "a crash could write Patchwork's memory to a core file: {{error}}");
    }
    if let Err(e) = pages {
        log::warn!(error:% = e; "Patchwork's memory may be counted in huge pages: {{error}}");
    }
    let (events, received) = mpsc::unbounded();
    let core = match Core::open(
        &dirs,
        // A debug build keeps its chat folders apart from the released app's, as it does its data.
        &data.join(if cfg!(debug_assertions) {
            "dev.patchwork.ade-dev"
        } else {
            "dev.patchwork.ade"
        }),
        Box::new(move |event| {
            let _ = events.unbounded_send(event);
        }),
    ) {
        Ok(core) => core,
        Err(e) => {
            log::error!(error:% = e; "could not open Patchwork's data: {{error}}");
            return 0;
        }
    };
    // The logos crate names an API model's provider from the providers saved in Patchwork's data.
    patchwork_ui::logos::set_api_provider_loader(
        patchwork_services::core::provider::api::providers,
    );
    // The chat apps: the core reaches them through the hooks this sets, and the Patchwork that
    // owns the data connects them.
    patchwork_services::gateway::install(&core);
    start_scheduled_tasks(Arc::clone(&core));
    core.start_update_checks();
    core.start_limit_resumes();
    core.start_worktree_cleanup();
    // Only the Patchwork that owns the data serves phones and browsers; start_server checks.
    core.start_server();
    gpui::application()
        .with_assets(theme::Assets)
        .run(move |cx: &mut App| {
            if let Err(e) = cx.text_system().add_fonts(theme::fonts()) {
                log::warn!(error:% = e; "could not load the fonts: {{error}}");
            }
            // gpui-kit's components and their theme, which `theme::apply` fills in.
            gpui::init(cx);
            patchwork_ui::init_toasts(cx);
            prewarm_fonts(cx);
            cx.background_spawn(async { patchwork_ui::text::highlight::warm() })
                .detach();
            // Grayscale text, which reads lighter than subpixel on the dark theme.
            cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
            crate::settings::bind_keys(&core, cx);
            cx.set_global(sigils::from_saved(core.state(sigils::STATE_KEY).as_deref()));
            if core.state(canvas::LAYOUT_KEY).as_deref() == Some("split") {
                cx.set_global(canvas::Layout(gpui::component::diff::DiffMode::Split));
            }
            crate::settings::show_app_icon(&core.settings(), cx);
            cx.set_prompt_builder(theme::prompt_dialog);
            cx.on_action(|_: &Quit, cx| cx.quit());
            let quitting = Arc::clone(&core);
            cx.on_app_quit(move |_| {
                quitting.stop_agents();
                quitting.terminals.kill_all();
                patchwork_services::platform::ssh::close_all();
                async {}
            })
            .detach();

            let bounds =
                WindowBounds::Windowed(Bounds::centered(None, size(px(1600.), px(960.)), cx));
            let applied = core.applied_theme();
            patchwork_client::init_local(Arc::clone(&core), cx);
            let building = Arc::clone(&core);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    titlebar: Some(TitlebarOptions {
                        title: Some(APP_TITLE.into()),
                        ..gpui::component::TitleBar::title_bar_options()
                    }),
                    window_decorations: Some(gpui::WindowDecorations::Client),
                    app_owns_titlebar_drag: true,
                    // The launcher entry's name, which a Wayland desktop finds the window's icon by.
                    app_id: Some("dev.patchwork.ade".into()),
                    ..Default::default()
                },
                move |window, cx| {
                    theme::apply(applied, window.appearance(), cx);
                    // gpui-kit's root hosts its dialogs, notifications, sheets and tooltips.
                    let workspace = cx.new(|cx| Workspace::new(building, window, cx));
                    cx.new(|cx| Root::new(workspace, window, cx))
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
                cx.update(|cx| {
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
                    cx.on_window_closed(|cx, _| {
                        if cx.windows().is_empty() {
                            cx.quit();
                        }
                    })
                    .detach();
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
                    cx.activate(true);
                });
            })
            .detach();
        });
    0
}
