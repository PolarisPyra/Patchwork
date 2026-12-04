//! Signing a new folder in to Claude: Claude Code's own sign-in, run in a terminal with the folder as
//! `CLAUDE_CONFIG_DIR`. Patchwork sees nothing of it; the folder shows under Settings once it is
//! signed in, to be added.

use std::path::{Path, PathBuf};

use super::folders::{PREFIX, signed_in_as};
use crate::core::provider::AgentKind;
use crate::core::system::files::paths::home_dir;
use crate::core::{Core, Error};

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
    /// The variables the terminal runs it with: all of them, as a terminal starts with none but
    /// these, without the ones that would sign it in to another account, and with the folder.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        let login = crate::core::system::login_env();
        let around = crate::core::system::host_env()
            .into_iter()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
            .chain(login.iter().cloned());
        with_folder(around, &self.config_dir)
    }

    /// Opens the sign-in in a console window of its own, where the system has them: on Windows,
    /// where a program in Patchwork's terminal can't read the code the person pastes back. Returns
    /// false elsewhere, to run it in a terminal tab instead.
    ///
    /// # Errors
    ///
    /// Returns an error when Claude Code can't be started.
    pub fn open_in_console(&self) -> Result<bool, Error> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NEW_CONSOLE: u32 = 0x10;
            let mut cmd = std::process::Command::new(&self.program);
            cmd.args(&self.args)
                .env_clear()
                .envs(self.env())
                .creation_flags(CREATE_NEW_CONSOLE);
            if let Some(home) = self.config_dir.parent() {
                cmd.current_dir(home);
            }
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Claude Code's sign-in didn't start: {e}"))?;
            std::thread::spawn(move || child.wait());
            Ok(true)
        }
        #[cfg(not(windows))]
        Ok(false)
    }
}

/// `around` without the variables that would sign Claude in elsewhere, and with `dir` as its
/// config folder.
fn with_folder(
    around: impl Iterator<Item = (String, String)>,
    dir: &Path,
) -> Vec<(String, String)> {
    let ours = |key: &str| {
        key.eq_ignore_ascii_case("CLAUDE_CONFIG_DIR")
            || super::KEY_VARS.iter().any(|k| key.eq_ignore_ascii_case(k))
    };
    around
        .filter(|(key, _)| !ours(key))
        .chain(std::iter::once((
            "CLAUDE_CONFIG_DIR".to_owned(),
            dir.to_string_lossy().into_owned(),
        )))
        .collect()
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
        let program = crate::core::provider::agent_binary(AgentKind::Claude)?;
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
    use crate::core::system::new_id;

    #[test]
    fn the_sign_in_keeps_the_environment_but_its_account() {
        let around = [
            ("PATH", "/bin"),
            ("ANTHROPIC_API_KEY", "a key"),
            ("claude_config_dir", "another folder"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        let env = with_folder(around.into_iter(), Path::new("new"));
        assert_eq!(
            env,
            [("PATH", "/bin"), ("CLAUDE_CONFIG_DIR", "new")]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
    }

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
