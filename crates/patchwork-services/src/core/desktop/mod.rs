//! Claude Desktop's windows as members of shared chats, through an MCP server that the person puts
//! in a window's own config.
//!
//! The window starts Patchwork's binary as that server ([`bridge`]), which passes each call to the
//! running app ([`tools`]). A window reaches only the chats it was invited to and their projects'
//! task boards, acts only when the person has it act there, and can't be woken by Patchwork. What
//! it posts is an agent's words, as any member's are.

mod bridge;
mod tools;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::core::system::Locked;
use crate::core::system::files::paths::home_dir;
use crate::core::{Core, Error};

pub use bridge::{BRIDGE_ARG, run_bridge};

/// What the server is called in a window's config.
const SERVER: &str = "patchwork";

const CONFIG: &str = "claude_desktop_config.json";

/// Where the person keeps the profiles of further windows, in the home folder.
const PROFILES: &str = "ClaudeProfiles";

/// What starts the id a window goes by where an account's is expected.
const WINDOW: &str = "desktop:";

/// How long a look for the windows is reused, since Settings asks each time it is drawn.
const FRESH_FOR: Duration = Duration::from_secs(3);

/// The last look for the windows, and when it was.
static FOUND: Mutex<Option<(Instant, Vec<DesktopWindow>)>> = Mutex::new(None);

/// A Claude Desktop window, by the profile it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopWindow {
    /// What `@` addresses it by in a shared chat.
    pub name: String,
    pub profile: PathBuf,
    /// Its config starts Patchwork's server.
    pub connected: bool,
}

impl DesktopWindow {
    /// The id it goes by where an account's is expected.
    #[must_use]
    pub fn id(&self) -> String {
        window_id(&self.name)
    }
}

/// The id of the window called `name`.
fn window_id(name: &str) -> String {
    format!("{WINDOW}{name}")
}

/// The name of the window whose id `account` is, None for an account's.
pub(crate) fn window_name(account: &str) -> Option<&str> {
    account.strip_prefix(WINDOW)
}

/// The windows there are: the usual one, and one for each profile in the home folder.
#[must_use]
pub fn windows() -> Vec<DesktopWindow> {
    let mut last = FOUND.locked();
    match last.as_ref() {
        Some((at, found)) if at.elapsed() < FRESH_FOR => found.clone(),
        _ => {
            let found = found_in(dirs::config_dir().as_deref(), home_dir().as_deref());
            *last = Some((Instant::now(), found.clone()));
            found
        }
    }
}

/// Whether the window called `name` is connected.
pub(crate) fn connected(name: &str) -> bool {
    windows().iter().any(|w| w.connected && w.name == name)
}

fn found_in(config: Option<&Path>, home: Option<&Path>) -> Vec<DesktopWindow> {
    let usual = config.map(|dir| ("desktop".to_owned(), dir.join("Claude")));
    let mut others: Vec<(String, PathBuf)> = home
        .and_then(|home| std::fs::read_dir(home.join(PROFILES)).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            let folder = entry.file_name().to_string_lossy().into_owned();
            let name = crate::core::rooms::address(&format!("{folder}-desktop"));
            (name, entry.path())
        })
        .collect();
    others.sort();
    usual
        .into_iter()
        .chain(others)
        .filter(|(_, profile)| profile.join(CONFIG).is_file())
        .map(|(name, profile)| DesktopWindow {
            connected: read(&profile).is_ok_and(|config| starts_bridge(&config)),
            name,
            profile,
        })
        .collect()
}

fn read(profile: &Path) -> Result<Map<String, Value>, Error> {
    let path = profile.join(CONFIG);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("{} isn't the JSON expected: {e}", path.display()).into())
}

/// Whether `config` starts Patchwork's server.
fn starts_bridge(config: &Map<String, Value>) -> bool {
    config
        .get("mcpServers")
        .is_some_and(|servers| servers[SERVER]["args"][0] == BRIDGE_ARG)
}

/// Puts Patchwork's server in `config`, for the window `name`, or takes it out. Everything else
/// stays as it is.
fn change(
    config: &mut Map<String, Value>,
    name: &str,
    program: Option<&Path>,
) -> Result<(), Error> {
    let servers = config.entry("mcpServers").or_insert_with(|| json!({}));
    let servers = servers
        .as_object_mut()
        .ok_or("The window's mcpServers isn't a list of servers")?;
    if let Some(program) = program {
        let program = program.to_string_lossy();
        servers.insert(
            SERVER.into(),
            json!({"command": program, "args": [BRIDGE_ARG, name]}),
        );
    } else {
        servers.remove(SERVER);
    }
    if servers.is_empty() {
        config.remove("mcpServers");
    }
    Ok(())
}

fn save(profile: &Path, config: &Map<String, Value>) -> Result<(), Error> {
    let path = profile.join(CONFIG);
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    // Written beside it and moved over, so a window never reads half of it.
    let new = profile.join(format!("{CONFIG}.patchwork"));
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, &path))
        .map_err(|e| format!("Cannot write {}: {e}", path.display()).into())
}

impl Core {
    /// Puts Patchwork's server in the config of the window called `name`, or takes it out. The
    /// window reads its config as it starts.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no such window, or its config can't be read or written.
    pub fn connect_desktop(&self, name: &str, connect: bool) -> Result<(), Error> {
        let window = windows()
            .into_iter()
            .find(|w| w.name == name)
            .ok_or("That Claude Desktop window's profile is gone")?;
        let program = connect
            .then(|| {
                crate::core::provider::hooks::own_program().ok_or("Patchwork can't find itself")
            })
            .transpose()?;
        let mut config = read(&window.profile)?;
        change(&mut config, name, program.as_deref())?;
        save(&window.profile, &config)?;
        *FOUND.locked() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::system::new_id;

    #[test]
    fn a_windows_config_keeps_what_else_is_in_it() {
        let text = r#"{"preferences":{"a":1},"mcpServers":{"other":{"command":"x"}}}"#;
        let before: Map<String, Value> = serde_json::from_str(text).expect("JSON");
        let mut config = before.clone();
        change(&mut config, "desktop", Some(Path::new("patchwork.exe"))).expect("connected");
        assert!(starts_bridge(&config));
        assert_eq!(config["preferences"], before["preferences"]);
        assert_eq!(config["mcpServers"]["other"], before["mcpServers"]["other"]);
        assert_eq!(config["mcpServers"][SERVER]["args"][1], "desktop");
        change(&mut config, "desktop", None).expect("disconnected");
        assert_eq!(config, before);
    }

    #[test]
    fn a_config_that_is_not_understood_is_left_alone() {
        let mut config = Map::new();
        change(&mut config, "desktop", None).expect("nothing to take out");
        assert!(config.is_empty());
        config.insert("mcpServers".into(), json!("odd"));
        change(&mut config, "desktop", Some(Path::new("p"))).expect_err("not servers");
        assert_eq!(config["mcpServers"], "odd");
    }

    #[test]
    fn each_profile_with_a_config_is_a_window() {
        let dir = std::env::temp_dir().join(format!("pw-desktop-{}", new_id()));
        let profile = |path: &str| {
            let profile = dir.join(path);
            std::fs::create_dir_all(&profile).expect("a folder");
            std::fs::write(profile.join(CONFIG), "{}").expect("written");
        };
        profile("config/Claude");
        profile("home/ClaudeProfiles/account2");
        std::fs::create_dir_all(dir.join("home/ClaudeProfiles/empty")).expect("a folder");
        let found = found_in(Some(&dir.join("config")), Some(&dir.join("home")));
        let names: Vec<&str> = found.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["desktop", "account2-desktop"]);
        assert!(found.iter().all(|w| !w.connected));
        let mut config = read(&found[1].profile).expect("read");
        change(&mut config, "account2-desktop", Some(Path::new("p"))).expect("connected");
        save(&found[1].profile, &config).expect("saved");
        let found = found_in(Some(&dir.join("config")), Some(&dir.join("home")));
        assert!(!found[0].connected && found[1].connected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_window_is_told_from_an_account() {
        assert_eq!(window_name(&window_id("desktop")), Some("desktop"));
        assert_eq!(window_name("0b0c"), None);
    }
}
