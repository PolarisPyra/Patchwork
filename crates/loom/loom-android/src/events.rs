//! What Java sends the guest: what the person did to a view, the activity's comings and goings,
//! and what the microphone, the file picker, the installer and the camera gave back.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use loom_core::{Event, MotionLayout};

/// Something that happened on the Java side.
#[derive(Debug, Clone, PartialEq)]
pub enum HostEvent {
    /// The person acted on the view of element `id`.
    Ui {
        /// The element's id, as the surface gave it.
        id: u64,
        /// What they did.
        event: Event,
    },
    /// The back gesture, while the app asked for it.
    Back,
    /// The activity came to the front.
    Resume,
    /// The activity left the front.
    Pause,
    /// The system switched between light and dark.
    Appearance {
        /// Whether it is dark now.
        dark: bool,
    },
    /// A new activity took the screen; everything has to be sent again.
    Attach,
    /// Android asked the app to release cached memory.
    LowMemory,
    /// Android reported that default network availability or transport changed.
    NetworkChanged {
        /// Whether a default network is currently available.
        available: bool,
    },
    /// Android started or stopped the activity (`onStart`/`onStop`), distinguishing true
    /// backgrounding from transient `onPause` overlays such as permission dialogs.
    Background {
        /// True when stopped in the background; false when started in the foreground.
        backgrounded: bool,
    },
    /// Android's transition animation scale is zero, so motion should be reduced.
    ReducedMotion {
        /// Whether Android has disabled transition animations.
        reduced: bool,
    },
    /// Visibility at rest, including floating keyboards with no bottom inset.
    Keyboard {
        /// Whether the IME is visible.
        visible: bool,
    },
    /// The host finished laying out a view the guest declared for motion.
    MotionLayout {
        /// The name the guest gave the view.
        name: String,
        /// The view's frame, position and parent size in dp.
        layout: MotionLayout,
    },
    /// The size of a view the guest declared for motion changed, in dp.
    MotionSize {
        /// The name the guest gave the view.
        name: String,
        /// The view's width in dp.
        width: f32,
        /// The view's height in dp.
        height: f32,
    },
    /// The host's capability declaration, sent when the activity starts.
    Capabilities(String),
    /// Speech recognition moved on.
    Speech(Speech),
    /// The person picked a file. `data` is None when it could not be read whole.
    File {
        /// The pick launch token tying this file to the chat that opened the picker.
        token: u64,
        /// The file's name, such as `photo.jpg`.
        name: String,
        /// What it holds.
        data: Option<Vec<u8>>,
    },
    /// An update of the app moved on.
    Install(Install),
    /// A picture from the camera, or None when the camera cannot be used.
    Camera(Option<Picture>),
    /// The person swiped the app's menu open or shut.
    Drawer {
        /// Whether it is open now.
        open: bool,
    },
    /// The person began or gave up a swipe back to the screen before.
    Swipe {
        /// Whether the swipe is under way.
        going: bool,
    },
    Popup {
        seq: u64,
        choice: i32,
        text: String,
    },
}

/// One picture from the camera: its brightness, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// One byte a pixel.
    pub luma: Vec<u8>,
    /// Pixels a row.
    pub width: u32,
    /// Rows.
    pub height: u32,
}

/// How an update of the app is going.
#[derive(Debug, Clone, PartialEq)]
pub enum Install {
    /// Downloading, this share done, from 0 to 1; below 0 when the size is unknown.
    Downloading(f32),
    /// Downloaded: Android is installing it, or asking the person to allow it.
    Installing,
    /// The person turned the install down.
    Cancelled,
    /// It failed, for this reason, in words for the screen.
    Failed(String),
}

/// What speech recognition reported.
#[derive(Debug, Clone, PartialEq)]
pub enum Speech {
    /// The recognizer is listening.
    Ready { session: u64 },
    /// The words heard so far.
    Partial { session: u64, text: String },
    /// The phrase as heard once the person stopped; it ends the session.
    Final { session: u64, text: String },
    /// How loud the voice is, about -2 to 10.
    Level(f32),
    /// The session ended without a phrase, with Android's error code. -1 means the phone has no
    /// recognizer, and -2 that the microphone permission was refused.
    Error { session: u64, code: i32 },
    /// The phone finished reading words aloud; false when it has no offline voice to read them.
    Spoken(bool),
    /// The phone began reading this word aloud.
    Word(String),
    /// The person turned Hold to record on or off from the microphone picker.
    Hold(bool),
    /// The person turned Speak replies on or off from the microphone picker.
    Speak(bool),
    /// The microphone began sending only silence, or stopped.
    Silent { session: u64, silent: bool },
    /// Voice input or playback was interrupted by audio focus loss, route change, or backgrounding.
    Interrupted,
}

static INBOX: Mutex<VecDeque<HostEvent>> = Mutex::new(VecDeque::new());
static DARK: AtomicBool = AtomicBool::new(false);

/// Queues `event` for the guest thread and wakes it.
pub fn post(event: HostEvent) {
    use gpui::AppLifecyclePhase as Phase;
    match event {
        HostEvent::Resume => crate::guest::lifecycle(Phase::Active),
        HostEvent::Pause => crate::guest::lifecycle(Phase::Inactive),
        HostEvent::Background { backgrounded } => crate::guest::lifecycle(if backgrounded {
            Phase::Background
        } else {
            Phase::Foreground
        }),
        HostEvent::LowMemory => crate::guest::memory_warning(),
        HostEvent::Appearance { dark } => DARK.store(dark, Ordering::Relaxed),
        _ => {}
    }
    let mut inbox = INBOX.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(event, HostEvent::Camera { .. }) {
        // Keep only the latest camera frame when the guest is busy decoding a QR code.
        inbox.retain(|queued| !matches!(queued, HostEvent::Camera { .. }));
    }
    inbox.push_back(event);
    drop(inbox);
    crate::guest::wake();
}

/// Takes the events that arrived since the last call, oldest first.
#[must_use]
pub fn take_events() -> Vec<HostEvent> {
    INBOX
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
        .collect()
}

/// Whether the system is in dark mode, as Java last said.
#[must_use]
pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

#[cfg(target_os = "android")]
pub(crate) fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}
