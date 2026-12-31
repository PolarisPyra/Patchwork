//! Where Java starts the app: `Loom.nativeStart`, which runs GPUI on Loom's guest thread.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::{AppContext as _, Application};
use loom_android::GuestPlatform;
use patchwork_client::Session;
use crate::shared::prefs::MobilePrefs;

use crate::shell::{Shell, appearance};
use crate::storage::persist::{keep_cache, keep_pairing, keep_prefs};

/// How often the app checks for a new build while it runs; the desktop's default pace.
const UPDATE_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Called by Java's `Loom.nativeStart` each time an activity starts.
#[cfg(target_os = "android")]
#[expect(
    unsafe_code,
    reason = "Java finds this entry point by its unmangled JNI name"
)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_patchwork_ade_android_Loom_nativeStart(
    mut env: loom_android::jni::JNIEnv<'_>,
    loom: loom_android::jni::objects::JClass<'_>,
    activity: loom_android::jni::objects::JObject<'_>,
    files: loom_android::jni::objects::JString<'_>,
    dark: loom_android::jni::sys::jboolean,
) {
    static PANIC_LOGGED: std::sync::Once = std::sync::Once::new();
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("Patchwork")
            .with_max_level(log::LevelFilter::Info),
    );
    PANIC_LOGGED.call_once(|| {
        std::panic::set_hook(Box::new(|panic| log::error!("{panic}")));
    });
    loom_android::start(&mut env, &loom, &activity, &files, dark, asset, run);
}

#[cfg(target_os = "android")]
fn asset(path: &str) -> Option<Vec<u8>> {
    use gpui::AssetSource as _;
    patchwork_ui::Assets
        .load(path)
        .ok()
        .flatten()
        .map(std::borrow::Cow::into_owned)
}

/// Runs the app on the guest thread, keeping what it saves in `files`. It returns when the app
/// quits.
pub fn run(files: PathBuf) {
    let about = crate::device::about::this_phone();
    Application::with_platform(Rc::new(GuestPlatform::new(files.clone()))).run(move |cx| {
        patchwork_ui::init_ui(cx);
        patchwork_ui::init_menus(cx);
        Session::init(cx);
        Session::set_about(about, cx);
        crate::device::crashes::keep(&files);
        crate::device::phone::connect(cx);
        keep_prefs(files.clone(), cx);
        if MobilePrefs::get(cx).check_on_launch {
            crate::shared::channel::check(cx);
        }
        keep_cache(&files, cx);
        keep_pairing(files, cx);
        patchwork_ui::apply(MobilePrefs::get(cx).applied(), appearance(), cx);
        let shell = cx.new(Shell::new);
        // Like the desktop, check for a new build on a timer while the app runs, not only at
        // launch, so a phone left open learns about updates on its own.
        shell.update(cx, |_, cx| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(UPDATE_CHECK_EVERY).await;
                    let _ = this.update(cx, |shell, cx| {
                        crate::shared::channel::check(cx);
                        shell.refresh();
                    });
                }
            })
            .detach();
        });
        let mut async_cx = cx.to_async();
        loom_android::on_wake(move || {
            shell.update(&mut async_cx, Shell::pump);
        });
        loom_android::wake();
    });
}
