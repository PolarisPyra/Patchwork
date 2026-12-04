//! The activity entry point.

// Rust guideline compliant 2026-11-27

use std::rc::Rc;

use gpui::component::Root;
use gpui::{App, AppContext as _, AppLifecyclePhase, Application, WindowOptions};
use patchwork_android_platform::android_activity::AndroidApp;
use patchwork_client::Session;

use patchwork_mobile_shared::prefs::MobilePrefs;

use super::nav::Nav;
use super::storage::persist::{keep_hud, keep_pairing, keep_prefs};

/// Runs the app. `android-activity` calls this on its own thread once the activity starts.
#[unsafe(no_mangle)]
pub extern "Rust" fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("Patchwork")
            .with_max_level(log::LevelFilter::Info)
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("info,android_activity::activity_impl=off")
                    .build(),
            ),
    );
    let data = app.internal_data_path();
    let camera = std::sync::Arc::new(super::device::camera::BackCamera::new(app.clone()));
    let about = super::device::about::this_phone(&app);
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
            patchwork_mobile_pairing::scan::set_camera(camera, cx);
            patchwork_mobile_shared::set_haptic(
                |kind| patchwork_android_platform::haptic(kind.code()),
                cx,
            );
            patchwork_mobile_shared::set_touch_slop(patchwork_android_platform::touch_slop, cx);
            refresh_animation_scale(cx);
            cx.on_app_lifecycle(|phase, cx| {
                if phase == AppLifecyclePhase::Active {
                    refresh_animation_scale(cx);
                }
            })
            .detach();
            patchwork_mobile_shared::set_absorb_fling(patchwork_android_platform::absorb_fling, cx);
            patchwork_mobile_shared::set_gesture_exclusion(
                patchwork_android_platform::set_gesture_exclusion,
                cx,
            );
            super::device::voice::connect(cx);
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

/// Reads the system's animator and transition scales again and tells the screens, so a change
/// made in the developer options while the app was away takes effect when it comes back.
pub fn refresh_animation_scale(cx: &mut App) {
    if let Some((animator, transition)) = patchwork_android_platform::animation_scales() {
        patchwork_mobile_shared::set_animation_scale(
            patchwork_mobile_shared::AnimationScale::new(animator, transition),
            cx,
        );
    }
}
