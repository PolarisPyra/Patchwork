//! Tells Android how long each frame took, so the CPU stays fast enough for the display's rate.
//!
//! Without a hint the governor sees short bursts of work and lowers the clocks between them,
//! and the next frame then misses its vsync. `APerformanceHint` arrived in API 33, after the app's
//! lowest API, so its functions are looked up at run time.

use std::cell::OnceCell;
use std::ffi::{c_char, c_int, c_void};
use std::time::Duration;

/// The work a frame may take at 120 Hz.
const TARGET_NANOS: i64 = 8_333_333;

type GetManager = unsafe extern "C" fn() -> *mut c_void;
type CreateSession = unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void;
type ReportWork = unsafe extern "C" fn(*mut c_void, i64) -> c_int;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn gettid() -> i32;
}

#[cfg(target_pointer_width = "64")]
const RTLD_NOW: c_int = 2;
#[cfg(not(target_pointer_width = "64"))]
const RTLD_NOW: c_int = 0;

struct Session {
    session: *mut c_void,
    report: ReportWork,
}

thread_local! {
    static SESSION: OnceCell<Option<Session>> = const { OnceCell::new() };
}

/// Reports that the calling thread spent `work` on a frame.
pub(crate) fn report(work: Duration) {
    SESSION.with(|session| {
        if let Some(session) = session.get_or_init(open) {
            let nanos = i64::try_from(work.as_nanos()).unwrap_or(i64::MAX);
            // SAFETY: `session` came from `APerformanceHint_createSession` for this thread and is
            // never closed.
            unsafe { (session.report)(session.session, nanos) };
        }
    });
}

fn open() -> Option<Session> {
    // SAFETY: the name is a NUL-terminated string and libandroid is already loaded in the process.
    let library = unsafe { dlopen(c"libandroid.so".as_ptr(), RTLD_NOW) };
    if library.is_null() {
        return None;
    }
    let get_manager = symbol(library, c"APerformanceHint_getManager")?;
    let create_session = symbol(library, c"APerformanceHint_createSession")?;
    let report = symbol(library, c"APerformanceHint_reportActualWorkDuration")?;
    // SAFETY: each symbol is the NDK function of that name, with the signature its type names.
    let (get_manager, create_session, report) = unsafe {
        (
            std::mem::transmute::<*mut c_void, GetManager>(get_manager),
            std::mem::transmute::<*mut c_void, CreateSession>(create_session),
            std::mem::transmute::<*mut c_void, ReportWork>(report),
        )
    };
    // SAFETY: the functions take no pointers but the manager and a one-element thread array.
    let session = unsafe {
        let manager = get_manager();
        if manager.is_null() {
            return None;
        }
        let thread = gettid();
        create_session(manager, &raw const thread, 1, TARGET_NANOS)
    };
    if session.is_null() {
        log::info!("no performance hint session; frames run on the default CPU governor");
        return None;
    }
    Some(Session { session, report })
}

fn symbol(library: *mut c_void, name: &std::ffi::CStr) -> Option<*mut c_void> {
    // SAFETY: `library` is a live handle from `dlopen` and `name` is NUL-terminated.
    let symbol = unsafe { dlsym(library, name.as_ptr()) };
    (!symbol.is_null()).then_some(symbol)
}
