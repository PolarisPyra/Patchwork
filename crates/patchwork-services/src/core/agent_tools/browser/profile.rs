//! Throwaway browser profiles, each one browser's for as long as it runs.
//!
//! A profile is kept on disk, as the temporary folder is often memory. Patchwork removes it when
//! its browser stops; one left behind by a crash goes when the next browser starts.

// Rust guideline compliant 2026-10-09

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use crate::core::Error;

/// The file a running Patchwork holds locked in each of its profiles.
const OWNER: &str = "patchwork-owner";

/// The file in the folder of profiles that is locked while one is made or old ones are removed.
const LOCK: &str = "lock";

/// How much of an id names a profile. The browser's socket is in there, and the path of a socket
/// is limited to about a hundred characters.
const NAME_LENGTH: usize = 8;

/// The ad blocker that Helium carries. It reads its lists into every new profile, which takes
/// more than 400 MB of memory, and it would change the page the user is working on.
const AD_BLOCKER: &str = "blockjmkbacgjkknlgpkjjiijinjdanf";

/// How many times removing a stopped browser's profile is tried.
const REMOVE_TRIES: u32 = 20;

/// How long to wait between tries at removing a stopped browser's profile.
const REMOVE_WAIT: Duration = Duration::from_millis(50);

/// One browser's profile, removed when dropped.
#[derive(Debug)]
pub(super) struct Profile {
    dir: PathBuf,
    /// Held locked, which says the profile is in use.
    owner: Option<File>,
}

impl Profile {
    /// Makes a profile in `profiles`, after removing those that nobody uses anymore.
    ///
    /// # Errors
    ///
    /// Returns an error when the profile cannot be written.
    pub(super) fn create(profiles: &Path) -> Result<Self, Error> {
        Self::make(profiles).map_err(|e| format!("Could not make a browser profile: {e}").into())
    }

    fn make(profiles: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(profiles)?;
        // Keeps another Patchwork from taking the new profile for an old one before it is owned.
        let making = File::create(profiles.join(LOCK))?;
        making.lock()?;
        sweep(profiles);
        let mut name = crate::core::system::new_id();
        name.truncate(NAME_LENGTH);
        let dir = profiles.join(name);
        std::fs::create_dir(&dir)?;
        let owner = File::create(dir.join(OWNER))?;
        owner.lock()?;
        let profile = Self {
            dir,
            owner: Some(owner),
        };
        let settings = profile.dir.join("Default");
        std::fs::create_dir(&settings)?;
        // State 0 is off, and reason 1 is that the user turned it off.
        let off = json!({"extensions": {"settings": {
            AD_BLOCKER: {"state": 0, "disable_reasons": [1]},
        }}});
        std::fs::write(settings.join("Preferences"), off.to_string())?;
        Ok(profile)
    }

    /// The profile's folder.
    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Removes the profile once its browser has ended; dropping it later does nothing more.
    pub(super) fn remove(&mut self) {
        if self.owner.take().is_none() {
            return;
        }
        // The browser's helper processes outlive it by a moment and can write to the profile
        // while it is being removed, so try again until it is gone.
        for _ in 0..REMOVE_TRIES {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                return;
            }
            std::thread::sleep(REMOVE_WAIT);
        }
        log::warn!("The browser profile {} was left behind", self.dir.display());
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Removes the profiles whose Patchwork ended without doing so.
fn sweep(profiles: &Path) {
    for entry in std::fs::read_dir(profiles).into_iter().flatten().flatten() {
        let unused = File::open(entry.path().join(OWNER)).is_ok_and(|file| file.try_lock().is_ok());
        if unused && let Err(error) = std::fs::remove_dir_all(entry.path()) {
            log::debug!("an old browser profile could not be removed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile stays while it is used, and one a crash left goes with the next one made.
    #[test]
    fn removes_what_a_crash_left() {
        let profiles = std::env::temp_dir().join(format!("pw-profiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profiles);
        let left = profiles.join("left");
        std::fs::create_dir_all(&left).expect("a left profile");
        File::create(left.join(OWNER)).expect("its owner's file");

        let mut first = Profile::create(&profiles).expect("a profile");
        assert!(!left.exists(), "the profile a crash left is gone");
        let second = Profile::create(&profiles).expect("another profile");
        assert!(first.dir().exists(), "a profile in use stays");
        assert_ne!(first.dir(), second.dir());

        let dir = first.dir().to_path_buf();
        first.remove();
        assert!(!dir.exists());
        drop(second);
        let _ = std::fs::remove_dir_all(&profiles);
    }
}
