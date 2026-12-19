//! The pairing the phone keeps between launches: the Patchwork's address and the device's token,
//! in a file in the app's own data folder that no other app can read.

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
    let partial = dir.join(format!("{FILE}.partial"));
    std::fs::write(&partial, format!("{address}\n{token}\n"))?;
    std::fs::rename(partial, dir.join(FILE))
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
