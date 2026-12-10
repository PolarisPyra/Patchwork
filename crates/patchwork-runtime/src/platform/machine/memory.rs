//! Keeping what Patchwork holds in memory out of core dumps and out of the swap file.

/// Keeps this process's memory out of core dumps.
///
/// Sets `RLIMIT_CORE` to zero instead of clearing `PR_SET_DUMPABLE`: on Linux, clearing
/// `PR_SET_DUMPABLE` hides `/proc/<pid>/root` from `xdg-desktop-portal`, which rejects file
/// dialogs and other portal requests with `AccessDenied`. On Unix only; elsewhere this does
/// nothing.
///
/// # Errors
///
/// Returns the system's error when the core-dump limit cannot be read or lowered.
pub fn deny_dumps() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use nix::sys::resource::{Resource, getrlimit, setrlimit};
        let (_, max) = getrlimit(Resource::RLIMIT_CORE)?;
        setrlimit(Resource::RLIMIT_CORE, 0, max).map_err(std::io::Error::from)
    }
    #[cfg(not(unix))]
    Ok(())
}

/// Keeps this process on small memory pages, so the memory it reports is the memory it uses.
///
/// Where the system hands out huge pages unasked, as many Linux systems do, the allocator's
/// mostly empty blocks are each backed by a whole two-megabyte page, about a quarter of the app's
/// memory. The programs Patchwork starts keep the setting. On Linux only; elsewhere this does
/// nothing.
///
/// # Errors
///
/// Returns the system's error when the setting cannot be changed.
pub fn small_pages() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        nix::sys::prctl::set_thp_disable(true).map_err(std::io::Error::from)
    }
    #[cfg(not(target_os = "linux"))]
    Ok(())
}

/// Keeps the memory `value` is in from being written to the swap file.
///
/// The pages stay in memory for as long as Patchwork runs, so `value` should be something that
/// does not move, such as the inside of a `Box`. On Unix only; elsewhere this does nothing.
///
/// # Errors
///
/// Returns the system's error when the pages cannot be kept, as when the account's limit on
/// such memory is reached.
pub fn pin<T>(value: &T) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        region::lock(std::ptr::from_ref(value), size_of::<T>())
            .map(std::mem::forget)
            .map_err(std::io::Error::other)
    }
    #[cfg(not(unix))]
    {
        let _ = value;
        Ok(())
    }
}
