//! Installing an agent CLI the way its makers publish it.
//!
//! On macOS and Linux each CLI comes from its official shell script, and on Windows from its
//! official PowerShell script. OpenCode publishes no PowerShell script, so on Windows its release
//! archive is downloaded and unpacked where its shell script would have put it. A CLI with no
//! script for the system (Auggie, and Kimi Code on Windows) is installed with npm. Each CLI lands
//! in the folder its installer picks by default, which Patchwork already searches.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::core::provider::AgentKind;
use crate::core::{Error, Core};

/// How long reaching a download server may take. The download itself is not timed, because the
/// OpenCode archive is about 80 MB.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// OpenCode's newest version, which its npm package publishes before the release archives exist.
const OPENCODE_VERSION_URL: &str = "https://registry.npmjs.org/opencode-ai/latest";

/// Where OpenCode's release archives are, by version tag.
const OPENCODE_RELEASES_URL: &str = "https://github.com/anomalyco/opencode/releases/download";

/// How a CLI is installed.
enum Installer {
    /// An official install script, saved under `name` and run by `shell`.
    Script {
        url: &'static str,
        shell: &'static str,
        name: &'static str,
    },
    /// OpenCode's release archive, for Windows, where it has no install script.
    OpenCodeArchive,
    /// A global npm install of this package.
    Npm(&'static str),
}

impl Core {
    /// Downloads `kind`'s CLI with its official installer and runs it without questions.
    ///
    /// A script is saved before it runs, so the file that runs is the one that was fetched. Codex
    /// and OpenCode are kept from editing the shell profile; Antigravity's script always adds its
    /// folder to it. On Windows the CLI's folder is put on the user's PATH, so a terminal opened
    /// afterwards finds it.
    ///
    /// # Errors
    ///
    /// Returns an error when the agent has no CLI, the home or app data folder is unavailable, the
    /// installer cannot be downloaded or run, or it finishes without leaving the CLI in place.
    pub fn install_cli(self: &Arc<Self>, kind: AgentKind) -> Result<(), Error> {
        let home = crate::core::system::files::paths::home_dir()
            .ok_or("Could not find the home folder")?;
        let (installer, bin) = plan(kind, &home)?;
        std::fs::create_dir_all(&self.installers_dir)
            .map_err(|e| format!("Could not make {}: {e}", self.installers_dir.display()))?;
        let http: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .build()
            .into();
        match installer {
            Installer::Script { url, shell, name } => {
                run_script(&http, &self.installers_dir, kind, url, shell, name, &home)?;
            }
            Installer::OpenCodeArchive => {
                let bin = bin.as_deref().ok_or("OpenCode's archive needs a folder")?;
                install_opencode_archive(&http, &self.installers_dir, bin)?;
            }
            Installer::Npm(package) => install_npm(package)?,
        }
        // Where an installer puts a CLI it does not say is found the way a turn finds it.
        let bin = match bin {
            Some(bin) if bin.is_file() => bin,
            Some(bin) => {
                return Err(format!(
                    "The installer finished, but the CLI is not at {}",
                    bin.display()
                )
                .into());
            }
            None => crate::core::provider::agent_binary(kind).map_err(|e| {
                format!("The installer finished, but the CLI could not be found: {e}")
            })?,
        };
        #[cfg(windows)]
        if let Some(folder) = bin.parent() {
            add_to_user_path(folder)?;
        }
        let found = crate::core::provider::agent_binary(kind)
            .map_err(|e| format!("The installer finished, but the CLI could not be found: {e}"))?;
        if !same_file(&found, &bin) {
            return Err(format!(
                "Installed at {}, but Patchwork finds another copy first, at {}",
                bin.display(),
                found.display()
            )
            .into());
        }
        crate::core::provider::cli_version(kind)
            .ok_or_else(|| format!("The installer finished, but {} does not run", bin.display()))?;
        log::info!(agent:? = kind, path:% = bin.display(); "installed {{agent}} at {{path}}");
        self.cli_changed();
        Ok(())
    }
}

/// Puts `folder` at the end of the user's PATH unless it is on it, and tells running programs,
/// so a terminal opened from now on finds the CLI.
///
/// Claude's installer only says to add its folder by hand, and OpenCode's archive has no
/// installer; Codex's and Antigravity's add their own, which this then finds there.
#[cfg(windows)]
fn add_to_user_path(folder: &Path) -> Result<(), Error> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, RegType};
    use winreg::types::FromRegValue;
    use winreg::{RegKey, RegValue};

    let failed = |e: std::io::Error| format!("Could not add {} to PATH: {e}", folder.display());
    let env = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Environment", KEY_READ | KEY_SET_VALUE)
        .map_err(failed)?;
    // The value keeps its type, so `%NAME%` entries in an expandable one go on working.
    let (current, vtype) = match env.get_raw_value("Path") {
        Ok(raw) => (String::from_reg_value(&raw).map_err(failed)?, raw.vtype),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (String::new(), RegType::REG_EXPAND_SZ)
        }
        Err(e) => return Err(failed(e).into()),
    };
    let wanted = folder.to_string_lossy();
    let same = |entry: &str| {
        let entry =
            crate::core::system::expand_windows_vars(entry, &|name| std::env::var(name).ok());
        entry
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(wanted.trim_end_matches('\\'))
    };
    if current.split(';').any(same) {
        return Ok(());
    }
    let current = current.trim_end_matches(';');
    let updated = if current.is_empty() {
        wanted.into_owned()
    } else {
        format!("{current};{wanted}")
    };
    let bytes: Vec<u8> = updated
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    env.set_raw_value(
        "Path",
        &RegValue {
            bytes: bytes.into(),
            vtype,
        },
    )
    .map_err(failed)?;
    announce_environment();
    Ok(())
}

/// Tells running programs that the user's environment changed, as the System Properties dialog
/// does, so Explorer passes the new PATH to the terminals it starts.
#[cfg(windows)]
fn announce_environment() {
    const SCRIPT: &str = "$name = 'PATCHWORK_ENVIRONMENT_CHANGED'; \
        [Environment]::SetEnvironmentVariable($name, '1', 'User'); \
        [Environment]::SetEnvironmentVariable($name, $null, 'User')";
    let _ = crate::platform::host_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// How `kind` is installed on this system, and where its CLI is once it is.
fn plan(kind: AgentKind, home: &Path) -> Result<(Installer, Option<PathBuf>), Error> {
    let windows = cfg!(windows);
    let local_app_data = || {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or("Could not find the local app data folder")
    };
    let script = |url, shell, name| Installer::Script { url, shell, name };
    if let Some(spec) = crate::core::provider::acp::spec(kind) {
        let found = |dir: &str| home.join(dir).join(spec.binary);
        let installer = if windows {
            spec.install_script_windows
                .map_or(Installer::Npm(spec.npm_package), |url| {
                    script(url, "powershell", spec.binary)
                })
        } else {
            spec.install_script
                .map_or(Installer::Npm(spec.npm_package), |url| {
                    script(url, "bash", spec.binary)
                })
        };
        // A script's own folder, when the spec names one; otherwise wherever PATH finds it.
        let bin = match installer {
            Installer::Script { .. } if !windows => spec.install_dirs.first().map(|d| found(d)),
            _ => None,
        };
        return Ok((installer, bin));
    }
    let (installer, bin) = match kind {
        AgentKind::Claude if windows => (
            script("https://claude.ai/install.ps1", "powershell", "claude"),
            home.join(r".local\bin\claude.exe"),
        ),
        AgentKind::Claude => (
            script("https://claude.ai/install.sh", "bash", "claude"),
            home.join(".local/bin/claude"),
        ),
        AgentKind::Codex if windows => (
            script(
                "https://chatgpt.com/codex/install.ps1",
                "powershell",
                "codex",
            ),
            local_app_data()?.join(r"Programs\OpenAI\Codex\bin\codex.exe"),
        ),
        AgentKind::Codex => (
            script("https://chatgpt.com/codex/install.sh", "sh", "codex"),
            home.join(".local/bin/codex"),
        ),
        AgentKind::Antigravity if windows => (
            script(
                "https://antigravity.google/cli/install.ps1",
                "powershell",
                "antigravity",
            ),
            local_app_data()?.join(r"agy\bin\agy.exe"),
        ),
        AgentKind::Antigravity => (
            script(
                "https://antigravity.google/cli/install.sh",
                "bash",
                "antigravity",
            ),
            home.join(".local/bin/agy"),
        ),
        AgentKind::Grok if windows => (
            script("https://x.ai/cli/unified/install.ps1", "powershell", "grok"),
            home.join(r".grok\bin\grok.exe"),
        ),
        AgentKind::Grok => (
            script("https://x.ai/cli/unified/install.sh", "bash", "grok"),
            home.join(".grok/bin/grok"),
        ),
        AgentKind::OpenCode if windows => (
            Installer::OpenCodeArchive,
            home.join(r".opencode\bin\opencode.exe"),
        ),
        AgentKind::OpenCode => (
            script("https://opencode.ai/install", "bash", "opencode"),
            home.join(".opencode/bin/opencode"),
        ),
        _ => return Err("This agent has no CLI to install".into()),
    };
    Ok((installer, Some(bin)))
}

fn same_file(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| {
        crate::core::system::files::paths::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
    };
    real(a) == real(b)
}

/// Installs `package` globally with the npm on the user's PATH.
fn install_npm(package: &str) -> Result<(), Error> {
    let mut cmd = crate::core::provider::user_command("npm");
    cmd.args(["install", "-g", package]);
    let run = cmd
        .output()
        .map_err(|e| format!("Could not run npm, which installs this CLI: {e}"))?;
    if run.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&run.stderr);
    Err(format!("npm install -g {package} failed: {}", last_lines(&said, 3)).into())
}

/// Saves the install script at `url` in `dir`, runs it with `shell`, then deletes it.
fn run_script(
    http: &ureq::Agent,
    dir: &Path,
    kind: AgentKind,
    url: &str,
    shell: &str,
    name: &str,
    home: &Path,
) -> Result<(), Error> {
    let windows = cfg!(windows);
    let script = dir.join(format!(
        "install-{name}.{}",
        if windows { "ps1" } else { "sh" }
    ));
    download(http, url, &script)?;
    let mut cmd = crate::core::system::host_command(shell);
    if windows {
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ]);
    }
    cmd.arg(&script);
    match kind {
        AgentKind::Codex => {
            // On macOS and Linux the script adds its folder to the shell profile unless it is on
            // PATH already.
            if !windows {
                let mut paths = vec![home.join(".local/bin")];
                if let Some(existing) = std::env::var_os("PATH") {
                    paths.extend(std::env::split_paths(&existing));
                }
                if let Ok(joined) = std::env::join_paths(paths) {
                    cmd.env("PATH", joined);
                }
            }
            cmd.env("CODEX_NON_INTERACTIVE", "1");
        }
        AgentKind::OpenCode => {
            cmd.arg("--no-modify-path");
        }
        _ => {}
    }
    let run = cmd.output();
    let _ = std::fs::remove_file(&script);
    let run = run.map_err(|e| format!("Could not run {shell}: {e}"))?;
    if run.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&run.stderr);
    let stdout = String::from_utf8_lossy(&run.stdout);
    let said = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    Err(format!("The installer stopped: {}", last_lines(&said, 3)).into())
}

/// Downloads OpenCode's newest Windows release and unpacks `opencode.exe` to `bin`.
fn install_opencode_archive(http: &ureq::Agent, dir: &Path, bin: &Path) -> Result<(), Error> {
    let latest: serde_json::Value = http
        .get(OPENCODE_VERSION_URL)
        .call()
        .and_then(|mut r| r.body_mut().read_json())
        .map_err(|e| format!("Could not look up OpenCode's newest version: {e}"))?;
    // npm's `latest` is OpenCode 1, the line `https://opencode.ai/install` installs. OpenCode 2 has
    // its own installer and is not on npm.
    let version = latest["version"]
        .as_str()
        .filter(|v| v.starts_with("1."))
        .ok_or("Could not look up OpenCode's newest version")?;
    let target = if has_avx2() {
        "windows-x64"
    } else {
        "windows-x64-baseline"
    };
    let archive = dir.join(format!("opencode-{target}.zip"));
    let url = format!("{OPENCODE_RELEASES_URL}/v{version}/opencode-{target}.zip");
    let unpacked =
        download(http, &url, &archive).and_then(|()| unpack(&archive, "opencode.exe", bin));
    let _ = std::fs::remove_file(&archive);
    unpacked
}

/// Whether this processor runs OpenCode's main build, which needs AVX2. Other processors get its
/// baseline build.
fn has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Writes what `url` serves to `to`.
fn download(http: &ureq::Agent, url: &str, to: &Path) -> Result<(), Error> {
    let response = http
        .get(url)
        .call()
        .map_err(|e| format!("Could not download {url}: {e}"))?;
    let mut file =
        File::create(to).map_err(|e| format!("Could not write {}: {e}", to.display()))?;
    std::io::copy(&mut response.into_body().into_reader(), &mut file)
        .map_err(|e| format!("Could not download {url}: {e}"))?;
    Ok(())
}

/// Unpacks the file `name` from the zip `archive` to `to`, making its folder first.
///
/// It is written beside `to` and renamed into place, so a stopped unpack leaves no broken CLI.
fn unpack(archive: &Path, name: &str, to: &Path) -> Result<(), Error> {
    let broken = |e: &dyn std::fmt::Display| format!("Could not unpack {}: {e}", archive.display());
    let file = File::open(archive).map_err(|e| broken(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| broken(&e))?;
    let mut entry = zip.by_name(name).map_err(|e| broken(&e))?;
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("Could not make {}: {e}", folder.display()))?;
    }
    let part = to.with_extension("part");
    let written = File::create(&part)
        .and_then(|mut out| std::io::copy(&mut entry, &mut out))
        .and_then(|_| std::fs::rename(&part, to));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Could not write {}: {e}", to.display()).into());
    }
    Ok(())
}

/// The last `count` lines of `text` that say something, joined by spaces.
fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(count)..].join(" ")
}
