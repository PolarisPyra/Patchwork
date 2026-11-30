//! The pairing the phone keeps between launches: the Patchwork's address and the device's token,
//! in a file in the app's own data folder that no other app can read.

// Rust guideline compliant 2026-10-09

use std::io;
use std::path::Path;

/// The file's name in the app's data folder.
const FILE: &str = "pairing";

/// The address and token kept in `dir`, when a pairing was kept there.
#[must_use]
pub fn load(dir: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
    let mut lines = text.lines();
    let address = lines.next()?.trim();
    let token = lines.next()?.trim();
    (!address.is_empty() && !token.is_empty()).then(|| (address.to_string(), token.to_string()))
}

/// Keeps `address` and `token` in `dir`, in place of what was kept before.
///
/// # Errors
///
/// Returns why the folder or the file could not be written.
pub fn store(dir: &Path, address: &str, token: &str) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(FILE), format!("{address}\n{token}\n"))
}

/// Forgets the pairing kept in `dir`, as when the phone unpairs. Nothing kept is no error.
///
/// # Errors
///
/// Returns why the file could not be removed.
pub fn forget(dir: &Path) -> io::Result<()> {
    match std::fs::remove_file(dir.join(FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

#[cfg(test)]
mod tests {
    use super::{forget, load, store};

    #[test]
    fn a_stored_pairing_loads_back() {
        let dir = std::env::temp_dir().join(format!("patchwork-saved-{}", std::process::id()));
        assert_eq!(load(&dir), None);
        store(&dir, "http://10.0.2.2:7703", "secret").expect("the pairing is written");
        assert_eq!(
            load(&dir),
            Some(("http://10.0.2.2:7703".into(), "secret".into()))
        );
        forget(&dir).expect("the pairing is forgotten");
        assert_eq!(load(&dir), None);
        forget(&dir).expect("forgetting nothing is fine");
        std::fs::remove_dir_all(&dir).expect("the folder is removed");
    }
}
