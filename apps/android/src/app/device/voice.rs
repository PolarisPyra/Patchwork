//! The phone's microphone and file picker, handed to the chat's composer, and its installer,
//! handed to Settings.

// Rust guideline compliant 2026-10-09

use gpui::App;
use patchwork_android_platform::{DeviceEvent, Install, Speech};
use patchwork_mobile_shared::install::{self, Installer, Progress};
use patchwork_mobile_chat::voice::{self, Heard, Phone};

/// The phone as the composer uses it, through the activity's Java.
struct Android;

impl Phone for Android {
    fn pick_files(&self) {
        patchwork_android_platform::pick_files();
    }

    fn listen(&self) {
        patchwork_android_platform::speech_start();
    }

    fn stop_listening(&self) {
        patchwork_android_platform::speech_stop();
    }

    fn cancel_listening(&self) {
        patchwork_android_platform::speech_cancel();
    }
}

impl Installer for Android {
    fn install(&self, url: &str) {
        patchwork_android_platform::install_update(url);
    }
}

/// Gives the composer the phone and Settings its installer, and passes on what the microphone,
/// the file picker and the installer report.
pub fn connect(cx: &mut App) {
    voice::set_phone(Android, cx);
    install::set_installer(Android, cx);
    let app = cx.to_async();
    patchwork_android_platform::on_device_event(move |event| {
        app.update(|cx| match event {
            DeviceEvent::Speech(speech) => voice::hear(heard(speech), cx),
            DeviceEvent::File { name, data } => voice::picked(name, data, cx),
            DeviceEvent::Install(step) => install::report(progress(step), cx),
        });
    });
}

fn progress(install: Install) -> Progress {
    match install {
        Install::Downloading(done) => Progress::Downloading(done),
        Install::Installing => Progress::Installing,
        Install::Cancelled => Progress::Cancelled,
        Install::Failed(why) => Progress::Failed(why),
    }
}

fn heard(speech: Speech) -> Heard {
    match speech {
        Speech::Ready => Heard::Ready,
        Speech::Partial(text) => Heard::Partial(text),
        Speech::Final(text) => Heard::Final(text),
        Speech::Level(db) => Heard::Level(db),
        Speech::Error(code) => Heard::Error(code),
    }
}
