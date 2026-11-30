//! Signing a new folder in to Claude: Claude Code's own sign-in, run in a terminal with the folder as
//! `CLAUDE_CONFIG_DIR`. Patchwork sees nothing of it; the folder shows under Settings once it is
//! signed in, to be added.

use std::path::{Path, PathBuf};

use super::folders::{PREFIX, signed_in_as};
use crate::provider::AgentKind;
use crate::system::files::paths::home_dir;
use crate::{Core, Error};

/// What to run in a terminal to sign a new folder in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// Claude Code's program, with its arguments.
    pub program: String,
    pub args: Vec<String>,
    /// The folder it signs in, given to it as `CLAUDE_CONFIG_DIR`.
    pub config_dir: PathBuf,
}

impl SignIn {
    /// The variables the terminal runs it with.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        vec![(
            "CLAUDE_CONFIG_DIR".to_owned(),
            self.config_dir.to_string_lossy().into_owned(),
        )]
    }
}

/// The first `.claude-account<n>` in `home` that isn't signed in yet, from 2, as Claude Code's own
/// folder is the first.
fn next_folder(home: &Path) -> PathBuf {
    (2..1000)
        .map(|n| home.join(format!("{PREFIX}account{n}")))
        .find(|dir| signed_in_as(dir).is_none())
        .unwrap_or_else(|| home.join(format!("{PREFIX}account")))
}

impl Core {
    /// Makes a folder for another Claude account, and returns what signs it in.
    ///
    /// # Errors
    ///
    /// Returns an error when Claude Code isn't installed, or the folder can't be made.
    pub fn start_claude_sign_in(&self) -> Result<SignIn, Error> {
        let program = crate::provider::agent_binary(AgentKind::Claude)?;
        let home = home_dir().ok_or("Patchwork can't find the home folder")?;
        let config_dir = next_folder(&home);
        std::fs::create_dir_all(&config_dir)
            .map_err(|e| format!("Cannot make {}: {e}", config_dir.display()))?;
        Ok(SignIn {
            program: program.to_string_lossy().into_owned(),
            args: vec!["auth".into(), "login".into()],
            config_dir,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::new_id;

    #[test]
    fn a_new_folder_is_one_not_signed_in() {
        let home = std::env::temp_dir().join(format!("pw-sign-in-{}", new_id()));
        assert_eq!(next_folder(&home), home.join(".claude-account2"));
        let taken = home.join(".claude-account2");
        std::fs::create_dir_all(&taken).expect("a folder");
        // A folder left from a sign-in that wasn't finished is used again.
        assert_eq!(next_folder(&home), taken);
        std::fs::write(
            taken.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"uuid"}}"#,
        )
        .expect("written");
        assert_eq!(next_folder(&home), home.join(".claude-account3"));
        let _ = std::fs::remove_dir_all(&home);
    }
}
