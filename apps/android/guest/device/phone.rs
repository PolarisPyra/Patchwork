use gpui::App;
use loom_android::{Install, Speech, call};

use crate::shared::install::{self, Installer, Progress};

struct Android;

impl Installer for Android {
    fn install(&self, url: &str, sha256: &str) {
        let payload = format!("{sha256}\n{url}");
        call("install_update", &payload);
    }
}

pub(crate) fn connect(cx: &mut App) {
    install::set_installer(Android, cx);
    crate::shared::set_haptic(|kind| call("haptic", &kind.code().to_string()), cx);
}

pub(crate) fn heard(speech: Speech, cx: &mut App) {
    crate::screens::chat::heard(speech, cx);
}

pub(crate) fn picked(token: u64, name: String, data: Option<Vec<u8>>, cx: &mut App) {
    crate::screens::chat::picked(token, name, data, cx);
}

pub(crate) fn installing(step: Install, cx: &mut App) {
    let progress = match step {
        Install::Downloading(done) => Progress::Downloading(done),
        Install::Installing => Progress::Installing,
        Install::Cancelled => Progress::Cancelled,
        Install::Failed(why) => Progress::Failed(why),
    };
    install::report(progress, cx);
}
