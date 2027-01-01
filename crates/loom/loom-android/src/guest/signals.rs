//! Android lifecycle notifications. Java can report onStart before GPUI launches.
//! Queue values, never callbacks, across threads. Deliver before borrowing the App in pump.

use std::sync::{Mutex, PoisonError};

use gpui::AppLifecyclePhase;

pub(super) enum Signal {
    Phase(AppLifecyclePhase),
    Memory,
    #[cfg(target_os = "android")]
    Display(super::display::Display),
    #[cfg(target_os = "android")]
    Thermal(gpui::ThermalState),
}

static PENDING: Mutex<Vec<Signal>> = Mutex::new(Vec::new());

pub(super) fn enqueue(signal: Signal) {
    PENDING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(signal);
    super::wake();
}

pub(super) fn drain() -> Vec<Signal> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(PoisonError::into_inner))
}

#[derive(Default)]
pub(super) struct Callbacks {
    pub(super) phase: Option<Box<dyn FnMut(AppLifecyclePhase)>>,
    pub(super) memory: Option<Box<dyn FnMut()>>,
    pub(super) display: Option<Box<dyn FnMut()>>,
    pub(super) thermal: Option<Box<dyn FnMut()>>,
}
