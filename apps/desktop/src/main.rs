#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::{c_int, c_long};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// The allocator's own settings, from the mimalloc (v3) library the `mimalloc` crate links in.
#[expect(unsafe_code, reason = "mimalloc's settings have only a C interface")]
unsafe extern "C" {
    /// Sets one of mimalloc's options; see `mi_option_e` in its `mimalloc.h`.
    fn mi_option_set(option: c_int, value: c_long);
}

/// `mi_option_purge_delay` in mimalloc v3's `mi_option_e`: how many milliseconds memory freed
/// by the app stays with the allocator before it goes back to the system.
const MI_OPTION_PURGE_DELAY: c_int = 15;

fn main() {
    purge_freed_memory_at_once();
    patchwork_app::start_trace(std::time::Instant::now());
    let code = patchwork_app::run();
    if code != 0 {
        std::process::exit(code);
    }
}

/// Has mimalloc hand freed memory back to the system as soon as it is freed.
///
/// mimalloc purges freed memory only when later allocator calls come by after the delay (10 ms
/// by default). An idle window makes few, so memory freed by its last busy frames stayed
/// resident, about ten megabytes of it. Purging at once returns it while the app idles.
#[expect(unsafe_code, reason = "mimalloc's settings have only a C interface")]
fn purge_freed_memory_at_once() {
    // SAFETY: `mi_option_set` only stores the value; mimalloc reads options on later calls and
    // takes any value for the purge delay.
    unsafe { mi_option_set(MI_OPTION_PURGE_DELAY, 0) };
}
