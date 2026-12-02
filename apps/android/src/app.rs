//! The activity entry point.

// Rust guideline compliant 2026-11-27

use std::path::PathBuf;
use std::rc::Rc;

use gpui::component::Root;
use gpui::{App, AppContext as _, Application, WindowOptions};
use patchwork_android_platform::android_activity::AndroidApp;
use patchwork_client::{Pairing, Session};

use patchwork_mobile::hud::Hud;
use patchwork_mobile::prefs::MobilePrefs;

use crate::nav::Nav;
use crate::saved;

/// The file in the app's data folder that keeps the frame-rate HUD's setting.
const HUD_FILE: &str = "hud";
/// The file in the app's data folder that keeps mobile appearance and haptic preferences.
const PREFS_FILE: &str = "prefs";

/// Runs the app. `android-activity` calls this on its own thread once the activity starts.
#[unsafe(no_mangle)]
pub extern "Rust" fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("Patchwork")
            .with_max_level(log::LevelFilter::Info),
    );
    let data = app.internal_data_path();
    let camera = std::sync::Arc::new(crate::camera::BackCamera::new(app.clone()));
    let about = crate::about::this_phone(&app);
    patchwork_android_platform::init(app);
    Application::with_platform(Rc::new(patchwork_android_platform::AndroidPlatform::new()))
        .with_assets(patchwork_design_theme::Assets)
        .run(|cx: &mut App| {
            if let Err(error) = cx.text_system().add_fonts(patchwork_design_theme::fonts()) {
                log::error!("failed to load the fonts: {error:#}");
            }
            gpui::init(cx);
            Session::init(cx);
            // Before the saved pairing connects, which tells the Patchwork what this phone is.
            Session::set_about(about, cx);
            patchwork_mobile::scan::set_camera(camera, cx);
            patchwork_mobile::set_haptic(patchwork_android_platform::haptic, cx);
            patchwork_mobile::set_absorb_fling(patchwork_android_platform::absorb_fling, cx);
            patchwork_mobile::set_gesture_exclusion(
                patchwork_android_platform::set_gesture_exclusion,
                cx,
            );
            crate::voice::connect(cx);
            if let Some(dir) = data {
                keep_prefs(dir.clone(), cx);
                keep_hud(dir.clone(), cx);
                keep_pairing(dir, cx);
            }
            let opened = cx.open_window(WindowOptions::default(), |window, cx| {
                patchwork_design_theme::apply(
                    MobilePrefs::get(cx).applied(),
                    window.appearance(),
                    cx,
                );
                let nav = cx.new(|cx| Nav::new(window, cx));
                cx.new(|cx| Root::new(nav, window, cx))
            });
            if let Err(error) = opened {
                log::error!("failed to open the window: {error:#}");
            }
        });
}

/// Loads mobile appearance and haptic preferences kept in `dir`, and writes them back whenever
/// Settings changes them.
fn keep_prefs(dir: PathBuf, cx: &mut App) {
    let path = dir.join(PREFS_FILE);
    let kept = std::fs::read_to_string(&path)
        .map_or_else(|_| MobilePrefs::default(), |t| MobilePrefs::from_text(&t));
    MobilePrefs::set(kept, cx);
    let mut last = kept;
    cx.observe_global::<MobilePrefs>(move |cx| {
        let prefs = MobilePrefs::get(cx);
        if prefs == last {
            return;
        }
        last = prefs;
        if let Err(error) =
            std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, prefs.to_text()))
        {
            log::error!("failed to keep mobile preferences: {error:#}");
        }
    })
    .detach();
}

/// Loads the frame-rate HUD's setting kept in `dir`, and keeps it there each time it changes.
fn keep_hud(dir: PathBuf, cx: &mut App) {
    let path = dir.join(HUD_FILE);
    let kept =
        std::fs::read_to_string(&path).map_or_else(|_| Hud::default(), |t| Hud::from_text(&t));
    Hud::set(kept, cx);
    let mut last = kept;
    cx.observe_global::<Hud>(move |cx| {
        let hud = Hud::get(cx);
        if hud == last {
            return;
        }
        last = hud;
        if let Err(error) =
            std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, hud.to_text()))
        {
            log::error!("failed to keep the frame-rate HUD's setting: {error:#}");
        }
    })
    .detach();
}

/// Connects with the pairing kept in `dir`, when there is one, and keeps each new pairing there,
/// so the phone pairs once and not on every launch. Unpairing in Settings forgets it.
fn keep_pairing(dir: PathBuf, cx: &mut App) {
    // The pairing loaded counts as kept, so a token the Patchwork refuses on this first connect
    // is forgotten too.
    let mut kept = saved::load(&dir);
    if let Some((address, token)) = kept.clone() {
        Session::resume(address, token, cx);
    }
    cx.observe_global::<Session>(move |cx| {
        let connection = &Session::get(cx).connection;
        if connection.pairing == Pairing::Unpaired && kept.take().is_some() {
            if let Err(error) = saved::forget(&dir) {
                log::error!("failed to forget the pairing: {error:#}");
            }
            return;
        }
        let Some((address, token)) = connection.saved() else {
            return;
        };
        if kept
            .as_ref()
            .is_some_and(|(a, t)| a == address && t == token)
        {
            return;
        }
        match saved::store(&dir, address, token) {
            Ok(()) => kept = Some((address.to_string(), token.to_string())),
            Err(error) => log::error!("failed to keep the pairing: {error:#}"),
        }
    })
    .detach();
}
