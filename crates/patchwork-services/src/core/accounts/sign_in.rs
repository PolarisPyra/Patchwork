//! Provider-native sign-in flows: Claude Code's own terminal login in a new config folder, and
//! Codex's app-server device-code login in a new `CODEX_HOME`.

use std::path::{Path, PathBuf};

use crate::core::Error;
use crate::providers::codex::account::CodexLogin;

/// What to run in a terminal to sign a new Claude config folder in. Claude Code's sign-in is the
/// unmodified CLI's own flow; Patchwork sees nothing of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// Claude Code's program, with its arguments.
    pub program: String,
    pub args: Vec<String>,
    /// The folder it signs in, given to it as `CLAUDE_CONFIG_DIR`. None signs in Claude Code's
    /// own folder.
    pub profile: Option<PathBuf>,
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
        with_folder(around, self.profile.as_deref())
    }

    /// Opens the sign-in in a console window of its own, where the system has them: on Windows,
    /// where a program in Patchwork's terminal can't read the code the person pastes back. Returns
    /// false elsewhere, to run it in a terminal tab instead.
    ///
    /// # Errors
    ///
    /// Returns an error when Claude Code can't be started.
    #[cfg_attr(
        windows,
        expect(
            clippy::disallowed_methods,
            reason = "the sign-in is meant to show its own console window, which the person types in"
        )
    )]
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
            if let Some(dir) = self.profile.as_deref().and_then(std::path::Path::parent) {
                cmd.current_dir(dir);
            }
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("Claude Code's sign-in didn't start: {e}"))?;
            std::thread::spawn(move || child.wait());
            Ok(true)
        }
        #[cfg(not(windows))]
        {
            let _ = &self.program;
            Ok(false)
        }
    }
}

/// `around` without the variables that would sign Claude in elsewhere, and with `dir` as its
/// config folder.
fn with_folder(
    around: impl Iterator<Item = (String, String)>,
    dir: Option<&Path>,
) -> Vec<(String, String)> {
    let ours = |key: &str| {
        key.eq_ignore_ascii_case("CLAUDE_CONFIG_DIR")
            || super::providers::KEY_VARS
                .iter()
                .any(|k| key.eq_ignore_ascii_case(k))
    };
    let cleared: Vec<(String, String)> = around.filter(|(key, _)| !ours(key)).collect();
    match dir {
        Some(dir) => cleared
            .into_iter()
            .chain(std::iter::once((
                "CLAUDE_CONFIG_DIR".to_owned(),
                dir.to_string_lossy().into_owned(),
            )))
            .collect(),
        None => cleared,
    }
}

/// A pending Codex device-code sign-in in a new `CODEX_HOME`, with the URL and one-time code the
/// person enters on Codex's own verification page.
#[derive(Debug, Clone)]
pub struct CodexSignIn {
    /// The new profile folder, or None for Codex's own profile.
    pub profile: Option<PathBuf>,
    pub login: CodexLogin,
}

/// Builds the terminal sign-in for Claude Code in `profile`.
///
/// # Errors
///
/// Returns an error when Claude Code is not installed.
pub(crate) fn claude_sign_in(profile: Option<PathBuf>) -> Result<SignIn, Error> {
    let program = crate::providers::claude::cli::binary()
        .ok_or("Claude Code is not installed")?
        .to_string_lossy()
        .into_owned();
    Ok(SignIn {
        program,
        args: vec!["auth".into(), "login".into()],
        profile,
    })
}

/// Starts Codex's device-code sign-in in `profile` (a new `CODEX_HOME`).
///
/// # Errors
///
/// Returns an error when Codex is not installed or refuses the device-code flow.
pub(crate) fn codex_sign_in(profile: Option<PathBuf>) -> Result<CodexSignIn, Error> {
    let login = CodexLogin::start(profile.as_deref())?;
    Ok(CodexSignIn { profile, login })
}
