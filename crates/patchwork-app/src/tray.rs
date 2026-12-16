//! The system tray icon, which keeps a resident Patchwork reachable once its window is minimized.
//!
//! A left click raises the window. The right-click menu opens it, checks for updates, or quits.
//! Linux shows it through the `StatusNotifierItem` protocol (the `ksni` backend), macOS in the menu bar, and
//! Windows in the notification area.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use futures::StreamExt;
use futures::channel::mpsc;
use gpui::component::Root;
use gpui::{App, AppContext, Global, WindowHandle};
use patchwork_services::core::Core;
use patchwork_ui::actions::{APP_TITLE, Quit};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// The tray icon's size in pixels, large enough for a 2x menu bar and a scaled panel.
const ICON_SIZE: u32 = 64;

const SHOW_ID: &str = "show";
const UPDATES_ID: &str = "updates";
const QUIT_ID: &str = "quit";

/// What a click on the tray asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayAction {
    Show,
    CheckForUpdates,
    Quit,
}

impl TrayAction {
    /// The action behind the menu item with `id`.
    fn from_menu_id(id: &str) -> Option<Self> {
        match id {
            SHOW_ID => Some(Self::Show),
            UPDATES_ID => Some(Self::CheckForUpdates),
            QUIT_ID => Some(Self::Quit),
            _ => None,
        }
    }
}

/// Holds the tray icon for the life of the app; dropping it removes the icon.
struct Tray(#[expect(dead_code, reason = "kept only so the icon stays up")] TrayIcon);

impl Global for Tray {}

/// Puts Patchwork's icon in the system tray, acting on `window` and `core`.
///
/// The logo is decoded off the main thread; the icon itself is made on the main thread, which
/// macOS and Windows require. A desktop without a tray (GNOME without its extension) just
/// shows nothing.
pub(crate) fn start(core: Arc<Core>, window: WindowHandle<Root>, cx: &mut App) {
    let icon = cx.background_spawn(async { load_icon() });
    cx.spawn(async move |cx| {
        let icon = match icon.await {
            Ok(icon) => icon,
            Err(e) => {
                log::warn!(error:% = e; "the tray icon cannot be made: {{error}}");
                return;
            }
        };
        let (actions_tx, mut actions) = mpsc::unbounded();
        let built = cx.update(|cx| {
            let tray = build(icon, actions_tx)?;
            cx.set_global(Tray(tray));
            Ok::<_, tray_icon::Error>(())
        });
        if let Err(e) = built {
            log::warn!(error:% = e; "the tray icon cannot be shown: {{error}}");
            return;
        }
        while let Some(action) = actions.next().await {
            cx.update(|cx| act(action, &core, window, cx));
        }
    })
    .detach();
}

/// The tray icon with its menu, forwarding clicks to `actions`.
fn build(icon: Icon, actions: mpsc::UnboundedSender<TrayAction>) -> tray_icon::Result<TrayIcon> {
    let menu = Menu::new();
    menu.append_items(&[
        &MenuItem::with_id(SHOW_ID, format!("Open {APP_TITLE}"), true, None),
        &MenuItem::with_id(UPDATES_ID, "Check for updates", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(QUIT_ID, format!("Quit {APP_TITLE}"), true, None),
    ])
    .map_err(|e| tray_icon::Error::OsError(std::io::Error::other(e)))?;

    let from_menu = actions.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if let Some(action) = TrayAction::from_menu_id(event.id.as_ref()) {
            let _ = from_menu.unbounded_send(action);
        }
    }));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if is_left_click(&event) {
            let _ = actions.unbounded_send(TrayAction::Show);
        }
    }));

    TrayIconBuilder::new()
        .with_id(APP_TITLE)
        .with_icon(icon)
        .with_tooltip(APP_TITLE)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
}

/// Whether `event` is a finished left click, the one that raises the window.
fn is_left_click(event: &TrayIconEvent) -> bool {
    matches!(
        event,
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
    )
}

/// Does what the tray asked, on the main thread.
fn act(action: TrayAction, core: &Arc<Core>, window: WindowHandle<Root>, cx: &mut App) {
    match action {
        TrayAction::Show => raise(window, cx),
        TrayAction::CheckForUpdates => {
            raise(window, cx);
            // Settings opens on Updates, so the check's progress and result show there.
            let _ = crate::with_workspace(window, cx, |workspace, window, cx| {
                workspace.open_settings(Some("updates"), window, cx);
            });
            core.check_for_updates();
        }
        TrayAction::Quit => cx.dispatch_action(&Quit),
    }
}

/// Brings the window back from minimized or behind other windows.
fn raise(window: WindowHandle<Root>, cx: &mut App) {
    let _ = window.update(cx, |_, window, cx| {
        cx.activate(true);
        window.activate_window();
    });
}

/// The app logo, scaled down for the tray.
fn load_icon() -> Result<Icon, String> {
    let logo = image::load_from_memory_with_format(
        include_bytes!("../../../assets/logo.png"),
        image::ImageFormat::Png,
    )
    .map_err(|e| e.to_string())?;
    let small = image::imageops::resize(
        &logo.into_rgba8(),
        ICON_SIZE,
        ICON_SIZE,
        image::imageops::FilterType::Lanczos3,
    );
    Icon::from_rgba(small.into_raw(), ICON_SIZE, ICON_SIZE).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_to_their_actions() {
        assert_eq!(TrayAction::from_menu_id(SHOW_ID), Some(TrayAction::Show));
        assert_eq!(
            TrayAction::from_menu_id(UPDATES_ID),
            Some(TrayAction::CheckForUpdates)
        );
        assert_eq!(TrayAction::from_menu_id(QUIT_ID), Some(TrayAction::Quit));
        assert_eq!(TrayAction::from_menu_id("other"), None);
    }

    #[test]
    fn the_logo_scales_to_the_tray_size() {
        if let Err(e) = load_icon() {
            panic!("the logo should scale to the tray size: {e}");
        }
    }
}
