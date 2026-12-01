//! The phone's microphone and file picker, handed to the chat's composer.

// Rust guideline compliant 2026-10-09

use gpui::App;
use patchwork_android_platform::{DeviceEvent, Speech};
use patchwork_mobile::voice::{self, Heard, Phone};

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

/// Gives the composer the phone, and passes on what the microphone and the file picker report.
pub fn connect(cx: &mut App) {
    voice::set_phone(Android, cx);
    let app = cx.to_async();
    patchwork_android_platform::on_device_event(move |event| {
        app.update(|cx| match event {
            DeviceEvent::Speech(speech) => voice::hear(heard(speech), cx),
            DeviceEvent::File { name, data } => voice::picked(name, data, cx),
        });
    });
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
