//! Claude Code's config folders: which account each is signed in to, and the ones in the home
//! folder.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::ClaudeAccount;
use crate::core::system::Locked;
use crate::core::system::files::paths::home_dir;

/// What the folders' names start with: `.claude-work` is found, `.claude` is Claude Code's own.
pub(super) const PREFIX: &str = ".claude-";

/// How long a look through the home folder is reused, since Settings asks each time it is drawn.
const FRESH_FOR: Duration = Duration::from_secs(5);

/// The last look through the home folder, and when it was.
static FOUND: Mutex<Option<(Instant, Vec<FoundFolder>)>> = Mutex::new(None);

/// A signed-in config folder that was not added yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFolder {
    pub name: String,
    pub config_dir: PathBuf,
    account_id: String,
}

/// The account the config folder `dir` is signed in to, as Claude Code names it. Reads no token.
pub(super) fn signed_in_as(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(".claude.json")).ok()?;
    let config: Value = serde_json::from_str(&text).ok()?;
    config["oauthAccount"]["accountUuid"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// What the account in `dir` is called at first: `.claude-work` is "work".
pub(super) fn name_of(dir: &Path) -> String {
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match name.strip_prefix(PREFIX) {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => name,
    }
}

/// The signed-in config folders in the home folder, without `added` ones and their accounts.
pub(super) fn found(added: &[ClaudeAccount]) -> Vec<FoundFolder> {
    let mut last = FOUND.locked();
    let folders = match last.as_ref() {
        Some((at, folders)) if at.elapsed() < FRESH_FOR => folders.clone(),
        _ => {
            let folders = home_dir().map(|home| found_in(&home)).unwrap_or_default();
            *last = Some((Instant::now(), folders.clone()));
            folders
        }
    };
    drop(last);
    folders
        .into_iter()
        .filter(|folder| {
            !added
                .iter()
                .any(|a| a.config_dir == folder.config_dir || a.account_id == folder.account_id)
        })
        .collect()
}

fn found_in(home: &Path) -> Vec<FoundFolder> {
    let mut folders: Vec<FoundFolder> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(PREFIX))
        .filter_map(|entry| {
            let config_dir = entry.path();
            let account_id = signed_in_as(&config_dir)?;
            Some(FoundFolder {
                name: name_of(&config_dir),
                config_dir,
                account_id,
            })
        })
        .collect();
    folders.sort_by(|a, b| a.config_dir.cmp(&b.config_dir));
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_signed_in_folders_are_found() {
        let home = std::env::temp_dir().join(format!("pw-home-{}", crate::core::system::new_id()));
        let folder = |name: &str, config: &str| {
            let dir = home.join(name);
            std::fs::create_dir_all(&dir).expect("a scratch folder");
            std::fs::write(dir.join(".claude.json"), config).expect("written");
        };
        folder(".claude-b", r#"{"oauthAccount":{"accountUuid":"uuid-b"}}"#);
        folder(".claude-a", r#"{"oauthAccount":{"accountUuid":"uuid-a"}}"#);
        folder(".claude-out", "{}");
        folder(".claude", r#"{"oauthAccount":{"accountUuid":"uuid-own"}}"#);
        let names: Vec<String> = found_in(&home).into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["a", "b"]);
        let _ = std::fs::remove_dir_all(&home);
    }
}
