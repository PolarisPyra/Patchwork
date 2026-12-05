//! The phone's microphone and file picker, handed to the chat's composer, and its installer,
//! handed to Settings, all reached through Java.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_android::{Install, Speech, call};
use patchwork_mobile_chat::voice::{self, Heard, Phone};
use patchwork_mobile_shared::install::{self, Installer, Progress};

/// The phone as the composer and Settings use it.
struct Android;

impl Phone for Android {
    fn pick_files(&self) {
        call("pick_files", "");
    }

    fn listen(&self) {
        call("speech_start", "");
    }

    fn stop_listening(&self) {
        call("speech_stop", "");
    }

    fn cancel_listening(&self) {
        call("speech_cancel", "");
    }
}

impl Installer for Android {
    fn install(&self, url: &str) {
        call("install_update", url);
    }
}

/// Gives the composer the phone, Settings its installer and the screens the vibration motor.
pub(crate) fn connect(cx: &mut App) {
    voice::set_phone(Android, cx);
    install::set_installer(Android, cx);
    patchwork_mobile_shared::set_haptic(|kind| call("haptic", &kind.code().to_string()), cx);
}

/// Passes on what speech recognition reported.
pub(crate) fn heard(speech: Speech, cx: &mut App) {
    let heard = match speech {
        Speech::Ready => Heard::Ready,
        Speech::Partial(text) => Heard::Partial(text),
        Speech::Final(text) => Heard::Final(text),
        Speech::Level(db) => Heard::Level(db),
        Speech::Error(code) => Heard::Error(code),
    };
    crate::screens::chat::heard(heard, cx);
}

/// Passes on a file the person picked.
pub(crate) fn picked(name: String, data: Option<Vec<u8>>, cx: &mut App) {
    crate::screens::chat::picked(name, data, cx);
}

/// Passes on how an update of the app is going.
pub(crate) fn installing(step: Install, cx: &mut App) {
    let progress = match step {
        Install::Downloading(done) => Progress::Downloading(done),
        Install::Installing => Progress::Installing,
        Install::Cancelled => Progress::Cancelled,
        Install::Failed(why) => Progress::Failed(why),
    };
    install::report(progress, cx);
}
