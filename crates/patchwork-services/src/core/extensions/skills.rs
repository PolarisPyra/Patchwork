//! Patchwork's skills: folders holding a `SKILL.md`, kept in one skills folder that every agent
//! loads. The folder is `skills` in the config folder unless the user picks another.
//!
//! Skills travel both ways between Patchwork and the CLIs. Patchwork also lists the skills in the
//! CLIs' own user folders (`~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills`), so one
//! installed for a CLI shows in the `$` menu and reaches every agent. And it links each of its own
//! enabled skills into `~/.claude/skills` and `~/.agents/skills` while sharing with the CLIs is on
//! in Settings, so a `claude` or `codex` started outside Patchwork has them too. A CLI is handed
//! only the skills it does not find on its own.
//!
//! The skills folder: listing, mentioning, and mirroring skills into each agent, and watching for changes.

use crate::core::Error;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use notify::{RecommendedWatcher, RecursiveMode};

use crate::core::projects::watch::BURST;
use crate::core::system::Locked;
use crate::core::system::files::paths;
use serde::Serialize;

use crate::core::provider::{AgentKind, ProviderKind, SkillCall};
use crate::core::settings::Settings;

static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Remembers the config folder, creates the default skills folder in it, and removes the folders
/// an older version built for the CLIs.
pub fn init(config_dir: &Path) {
    let _ = CONFIG_DIR.set(config_dir.to_path_buf());
    if let Err(e) = std::fs::create_dir_all(default_dir()) {
        log::warn!(error:% = e; "could not create the skills folder: {{error}}");
    }
    for old in ["skills-enabled", "agents-for-claude", "agents-for-codex"] {
        match std::fs::remove_dir_all(config_dir.join(old)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                log::warn!(error:% = e; "could not remove an old folder: {{error}}");
            }
            _ => {}
        }
    }
}

fn default_dir() -> PathBuf {
    CONFIG_DIR.get().cloned().unwrap_or_default().join("skills")
}

/// The skills folder in use.
pub fn dir(settings: &Settings) -> PathBuf {
    match settings.skills_dir.as_deref().map(str::trim) {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => default_dir(),
    }
}

/// The folder a skill was found in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// Patchwork's skills folder.
    Patchwork,
    /// `~/.claude/skills`, which Claude Code and OpenCode read.
    Claude,
    /// `~/.agents/skills`, which Codex, OpenCode and `npx skills` share.
    Agents,
    /// `~/.codex/skills`, which Codex reads.
    Codex,
}

impl Source {
    /// The CLIs' user folders, in the order a skill found in two of them is taken from.
    const CLIS: [Self; 3] = [Self::Claude, Self::Agents, Self::Codex];

    /// The folder under the home folder, for the CLIs' sources.
    fn home_folder(self) -> Option<&'static str> {
        match self {
            Self::Patchwork => None,
            Self::Claude => Some(".claude/skills"),
            Self::Agents => Some(".agents/skills"),
            Self::Codex => Some(".codex/skills"),
        }
    }
}

/// The user folders `cli` loads skills from by itself, without Patchwork handing them over.
fn own_sources(cli: &str) -> &'static [Source] {
    match cli {
        "claude" => &[Source::Claude],
        "codex" => &[Source::Agents, Source::Codex],
        "opencode" => &[Source::Claude, Source::Agents],
        _ => &[],
    }
}

/// The folders Patchwork links its skills into, so the CLIs started outside it find them.
const EXPORT_TO: [Source; 2] = [Source::Claude, Source::Agents];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub name: String,
    pub description: Option<String>,
    /// The skill's `SKILL.md`.
    pub path: String,
    /// Switched on in Settings; agents only load enabled skills.
    pub enabled: bool,
    /// The folder it was found in.
    pub source: Source,
    #[serde(skip)]
    pub conflicts: Vec<(Source, String)>,
    /// Its folder as found there, which may be a link: the name a CLI knows it by.
    #[serde(skip)]
    entry: PathBuf,
}

impl Skill {
    /// The name of its folder where it was found.
    fn folder_name(&self) -> Option<&std::ffi::OsStr> {
        self.entry.file_name()
    }

    /// Whether `cli` finds this skill in its own user folders under `home`, so it needs no copy.
    fn found_by(&self, cli: &str, home: Option<&Path>) -> bool {
        let (Some(home), Some(name)) = (home, self.folder_name()) else {
            return false;
        };
        let Ok(real) = std::fs::canonicalize(&self.entry) else {
            return false;
        };
        own_sources(cli)
            .iter()
            .filter_map(|source| source.home_folder())
            .any(|folder| {
                std::fs::canonicalize(home.join(folder).join(name)).is_ok_and(|p| p == real)
            })
    }
}

/// The skills in `dir`, by name: each subfolder with a `SKILL.md`.
#[must_use]
pub fn list(dir: &Path) -> Vec<Skill> {
    list_in(dir, Source::Patchwork)
}

fn list_in(dir: &Path, source: Source) -> Vec<Skill> {
    let mut skills: Vec<Skill> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|entry| {
            let path = entry.path().join("SKILL.md");
            let text = std::fs::read_to_string(&path).ok()?;
            let (name, description) = frontmatter(&text);
            let name = name.unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
            // The real path, also for skills reached through the links agents load.
            let path = std::fs::canonicalize(&path)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned();
            Some(Skill {
                name,
                description,
                path,
                enabled: true,
                source,
                conflicts: Vec::new(),
                entry: entry.path(),
            })
        })
        .collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// The skills in `dir`, then those in the CLIs' user folders under `home` that are not the same
/// skill or named the same as one already found.
fn gather(dir: &Path, home: Option<&Path>) -> Vec<Skill> {
    let mut skills = list_in(dir, Source::Patchwork);
    let mut paths = HashSet::new();
    let mut names = HashMap::<String, usize>::new();
    for index in 0..skills.len() {
        let skill = &skills[index];
        if paths.insert(skill.path.clone()) {
            let first = *names.entry(skill.name.clone()).or_insert(index);
            if first != index {
                let (before, after) = skills.split_at_mut(index);
                let (a, b) = (&mut before[first], &mut after[0]);
                a.conflicts.push((b.source, b.path.clone()));
                b.conflicts.push((a.source, a.path.clone()));
            }
        }
    }
    let Some(home) = home else {
        return skills;
    };
    for source in Source::CLIS {
        let Some(folder) = source.home_folder() else {
            continue;
        };
        for skill in list_in(&home.join(folder), source) {
            if !paths.insert(skill.path.clone()) {
                continue;
            }
            if let Some(&first) = names.get(&skill.name) {
                skills[first].conflicts.push((source, skill.path));
            } else {
                names.insert(skill.name.clone(), skills.len());
                skills.push(skill);
            }
        }
    }
    skills
}

fn home() -> Option<PathBuf> {
    crate::core::system::files::paths::home_dir()
}

/// Patchwork's skills and the CLIs' own, each marked enabled unless switched off in Settings.
#[must_use]
pub fn all(settings: &Settings) -> Vec<Skill> {
    let mut skills = gather(&dir(settings), home().as_deref());
    for skill in &mut skills {
        skill.enabled = !settings.disabled_skills.contains(&skill.name);
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

#[must_use]
pub fn enabled(settings: &Settings) -> Vec<Skill> {
    all(settings).into_iter().filter(|s| s.enabled).collect()
}

/// `name` and `description` from the `---` block at the top of a `SKILL.md`.
pub(crate) fn frontmatter(text: &str) -> (Option<String>, Option<String>) {
    (field(text, "name"), field(text, "description"))
}

/// `key`'s value in the `---` block at the top of a Markdown file. A value may be quoted, or
/// folded onto the indented lines below its key.
pub(crate) fn field(text: &str, key: &str) -> Option<String> {
    let rest = text.strip_prefix("---")?;
    let block = rest.split("\n---").next().unwrap_or_default();
    let lines: Vec<&str> = block.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.strip_prefix(key).is_some_and(|r| r.starts_with(':')))?;
    let inline = lines[at][key.len() + 1..].trim();
    let text = if matches!(inline, "" | ">" | "|" | ">-" | "|-") {
        lines[at + 1..]
            .iter()
            .take_while(|l| l.starts_with([' ', '\t']))
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        inline.trim_matches(['"', '\'']).to_string()
    };
    Some(text).filter(|t| !t.is_empty())
}

/// The names of the `$name` words in a message, wherever they are, without trailing punctuation.
pub fn mentioned(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .filter_map(|word| word.strip_prefix('$'))
        .map(|name| name.trim_end_matches(['.', ',', '!', '?', ';', ':', ')']))
}

/// The first skill a message names as `$name`, and the text it goes with: the text after the
/// name when the message starts with it, or else the whole message as written.
#[must_use]
pub fn invoked<'a>(text: &'a str, skills: &[Skill]) -> Option<(Skill, &'a str)> {
    let skill = mentioned(text)
        .find_map(|name| skills.iter().find(|s| s.name == name))?
        .clone();
    let rest = text.trim_start();
    let after = rest
        .strip_prefix('$')
        .and_then(|r| r.strip_prefix(skill.name.as_str()))
        .filter(|r| r.is_empty() || r.starts_with(char::is_whitespace));
    Some((skill, after.unwrap_or(rest).trim()))
}

/// The message as the agent should get it when it invokes `skill`.
///
/// Claude runs the skill as a command: its own for one in `~/.claude/skills`, and else one of the
/// `claude` plugin. Codex reads a `$name` mention, and the rest are told which `SKILL.md` to
/// follow.
#[must_use]
pub fn invocation(agent: AgentKind, skill: &Skill, rest: &str) -> String {
    let text = match agent.capabilities().skill_call {
        SkillCall::PluginCommand if skill.found_by("claude", home().as_deref()) => {
            format!("/{} {rest}", skill.name)
        }
        SkillCall::PluginCommand => format!("/{PLUGIN}:{} {rest}", skill.name),
        // A `$name` later in the message already mentions the skill.
        SkillCall::Mention if mentioned(rest).any(|name| name == skill.name) => rest.to_string(),
        SkillCall::Mention => format!("${} {rest}", skill.name),
        SkillCall::ReadFile => {
            format!(
                "Use the {} skill: read {} and follow it.\n\n{rest}",
                skill.name, skill.path
            )
        }
    };
    text.trim_end().to_string()
}

/// Claude loads the skills as the plugin in `<cache>/launch/claude`, which takes its name from
/// that folder, so they show up as `claude:<name>`.
const PLUGIN: &str = "claude";

/// The folder a CLI loads its skills and agents from: `<cache>/launch/<cli>`, holding `skills`
/// and `agents`.
pub(crate) fn cli_dir(cli: &str) -> PathBuf {
    crate::core::system::dirs().launch(cli)
}

/// Syncs a CLI's `skills` folder with the enabled skills, and returns the CLI's folder.
///
/// Makes the `skills` folder in a CLI's folder hold a copy of each enabled skill the CLI does not
/// find in its own user folders, and nothing else, and returns the CLI's folder. The copies are
/// brought up to date on every launch, so switched-off skills stay out. They are copies rather
/// than links, since Windows needs a privilege to make links.
pub fn sync(settings: &Settings, cli: &str) -> Option<PathBuf> {
    export(settings);
    let root = cli_dir(cli);
    let skills = root.join("skills");
    std::fs::create_dir_all(&skills).ok()?;
    let home = home();
    let wanted: Vec<(std::ffi::OsString, PathBuf)> = enabled(settings)
        .iter()
        .filter(|skill| !skill.found_by(cli, home.as_deref()))
        .filter_map(|skill| {
            let folder = Path::new(&skill.path).parent()?;
            Some((skill.folder_name()?.to_owned(), folder.to_path_buf()))
        })
        .collect();
    for entry in std::fs::read_dir(&skills).ok()?.filter_map(Result::ok) {
        if !wanted.iter().any(|(name, _)| *name == entry.file_name()) {
            remove_path(&entry.path());
        }
    }
    for (name, folder) in &wanted {
        if let Err(e) = mirror(folder, &skills.join(name)) {
            log::warn!(
                skill:% = name.to_string_lossy(), cli:%, error:% = e;
                "failed to copy the {{skill}} skill for {{cli}}: {{error}}"
            );
        }
    }
    Some(root)
}

/// Makes `to` a copy of the folder `from`: files that differ are rewritten, and files `from` no
/// longer has are removed.
fn mirror(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        if source.is_dir() {
            mirror(&source, &target)?;
            continue;
        }
        let bytes = std::fs::read(&source)?;
        if std::fs::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
            // Written whole and then moved in, so a turn starting at the same time never reads half.
            let part = to.join(format!("{}.part", uuid::Uuid::new_v4().simple()));
            std::fs::write(&part, bytes)?;
            std::fs::rename(&part, &target)?;
        }
    }
    for entry in std::fs::read_dir(to)? {
        let entry = entry?;
        if !from.join(entry.file_name()).exists() {
            remove_path(&entry.path());
        }
    }
    Ok(())
}

/// Removes a file or a folder with everything in it, without following links inside it.
fn remove_path(path: &Path) {
    let _ = std::fs::remove_dir_all(path).or_else(|_| std::fs::remove_file(path));
}

/// The agents' own skills folders under the home folder.
const AGENT_SKILLS: [&str; 8] = [
    ".claude/skills",
    ".claude/plugins",
    ".codex/skills",
    ".agents/skills",
    ".config/opencode/skills",
    ".config/opencode/skill",
    ".config/opencode/.opencode/skills",
    ".opencode/skills",
];

/// Every folder agents read skills from, which they may read without asking.
///
/// Patchwork's skills folder, each CLI's copies of the enabled skills, the agents' own skills
/// folders, and the real folder of each skill reached through a link.
#[must_use]
pub fn folders(settings: &Settings) -> Vec<PathBuf> {
    let mut out = vec![dir(settings)];
    out.extend(
        ["claude", "codex", "opencode"]
            .iter()
            .map(|cli| cli_dir(cli).join("skills")),
    );
    if let Some(home) = home() {
        out.extend(AGENT_SKILLS.iter().map(|folder| home.join(folder)));
    }
    for skill in all(settings) {
        if let Some(folder) = Path::new(&skill.path).parent()
            && !out.iter().any(|f| folder.starts_with(f))
        {
            out.push(folder.to_path_buf());
        }
    }
    out
}

/// The folders whose skills Patchwork lists: its own and the CLIs', whether or not they exist yet.
#[must_use]
pub fn watched(settings: &Settings) -> Vec<PathBuf> {
    let home = home();
    std::iter::once(dir(settings))
        .chain(
            Source::CLIS
                .iter()
                .filter_map(|s| Some(home.as_ref()?.join(s.home_folder()?))),
        )
        .collect()
}

/// Links Patchwork's enabled skills into the CLIs' skills folders.
///
/// The folders are `~/.claude/skills` and `~/.agents/skills`, and the links are made while
/// [`Settings::share_with_clis`] is on. Links it made for skills since switched off or deleted
/// are removed, and all of them once sharing is off.
pub fn export(settings: &Settings) {
    let Some(home) = home() else {
        return;
    };
    let ours: Vec<Skill> = if settings.share_with_clis {
        enabled(settings)
            .into_iter()
            .filter(|s| s.source == Source::Patchwork)
            .collect()
    } else {
        Vec::new()
    };
    export_in(&dir(settings), &ours, &home);
}

/// Links `skills`, found in `dir`, into the CLIs' folders under `home`.
fn export_in(dir: &Path, skills: &[Skill], home: &Path) {
    // Without the `\\?\` prefix Windows gives a resolved path, as a junction reads back.
    let Ok(dir) = paths::canonicalize(dir) else {
        return;
    };
    for folder in EXPORT_TO.iter().filter_map(|s| s.home_folder()) {
        let target = home.join(folder);
        // Nothing to link, and no links of ours to remove.
        if skills.is_empty() && !target.is_dir() {
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(&target) {
            log::warn!(folder:% = target.display(), error:% = e; "could not create {{folder}}: {{error}}");
            continue;
        }
        // Patchwork's skills folder set to a CLI's own: the skills are there already.
        if paths::canonicalize(&target).is_ok_and(|t| t == dir) {
            continue;
        }
        let wanted: Vec<&std::ffi::OsStr> = skills.iter().filter_map(Skill::folder_name).collect();
        for entry in std::fs::read_dir(&target).into_iter().flatten().flatten() {
            let path = entry.path();
            if links_into(&path, &dir)
                && !wanted.contains(&entry.file_name().as_os_str())
                && let Err(e) = unlink(&path)
            {
                log::warn!(path:% = path.display(), error:% = e; "could not remove the skill link {{path}}: {{error}}");
            }
        }
        for skill in skills {
            let Some(name) = skill.folder_name() else {
                continue;
            };
            let link = target.join(name);
            // A dangling link of ours is made again; anything else there is the user's.
            if std::fs::symlink_metadata(&link).is_ok() {
                if link.exists() || !links_into(&link, &dir) {
                    continue;
                }
                if let Err(e) = unlink(&link) {
                    log::warn!(path:% = link.display(), error:% = e; "could not remove the skill link {{path}}: {{error}}");
                    continue;
                }
            }
            if let Err(e) = link_dir(&dir.join(name), &link) {
                log::warn!(
                    skill:% = skill.name, folder:% = target.display(), error:% = e;
                    "could not link the {{skill}} skill into {{folder}}: {{error}}"
                );
            }
        }
    }
}

/// Whether `path` is a link to somewhere inside `dir`. A Windows symbolic link made earlier may
/// read back with the `\\?\` prefix, which `dir` goes without.
fn links_into(path: &Path, dir: &Path) -> bool {
    std::fs::read_link(path).is_ok_and(|to| {
        let to = path.parent().map_or(to.clone(), |p| p.join(&to));
        paths::without_verbatim(&to)
            .map_or(to, PathBuf::from)
            .starts_with(dir)
    })
}

#[cfg(unix)]
fn link_dir(from: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, link)
}

/// A directory junction, which Windows lets anyone make, where a symbolic link needs developer
/// mode or an administrator.
#[cfg(windows)]
fn link_dir(from: &Path, link: &Path) -> std::io::Result<()> {
    junction::create(from, link)
}

/// Removes the link at `path`, leaving what it points to.
#[cfg(unix)]
fn unlink(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

/// Removes the link at `path`, leaving what it points to. A link to a folder, a junction or a
/// symbolic one made in developer mode, is removed as a folder.
#[cfg(windows)]
fn unlink(path: &Path) -> std::io::Result<()> {
    std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))
}

/// Watches the skills folders until dropped.
#[derive(Debug)]
pub struct Watcher {
    _watcher: Arc<Mutex<Option<RecommendedWatcher>>>,
}

type Shared = Arc<Mutex<Box<dyn Fn() + Send>>>;

/// Watches `dirs` and everything in them, following links, and runs `on_change` on a thread of
/// its own once each burst of changes settles.
///
/// A folder that does not exist yet is waited for in
/// the nearest folder above it that does, and watched once it appears.
///
/// # Errors
///
/// Returns an error when the watcher cannot be created, cannot watch a folder, or its chat cannot
/// be started.
pub fn watch(dirs: &[PathBuf], on_change: impl Fn() + Send + 'static) -> Result<Watcher, Error> {
    let slot = Arc::new(Mutex::new(None));
    let on_change: Shared = Arc::new(Mutex::new(Box::new(on_change)));
    let watcher = arm(dirs.into(), on_change, Arc::downgrade(&slot))?;
    *slot.locked() = Some(watcher);
    Ok(Watcher { _watcher: slot })
}

fn arm(
    dirs: Arc<[PathBuf]>,
    on_change: Shared,
    slot: Weak<Mutex<Option<RecommendedWatcher>>>,
) -> Result<RecommendedWatcher, Error> {
    use notify::Watcher as _;
    let present: Vec<bool> = dirs.iter().map(|d| d.is_dir()).collect();
    let roots: Vec<PathBuf> = dirs.iter().filter(|d| d.is_dir()).cloned().collect();
    let mut parents: Vec<PathBuf> = dirs
        .iter()
        .filter(|d| !d.is_dir())
        .filter_map(|d| d.ancestors().skip(1).find(|a| a.is_dir()))
        .filter(|a| !roots.iter().any(|r| a.starts_with(r)))
        .map(Path::to_path_buf)
        .collect();
    parents.sort();
    parents.dedup();
    let inside = roots.clone();
    let (tx, rx) = channel::<bool>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let in_root = match &res {
            Ok(e) if matches!(e.kind, notify::EventKind::Access(_)) => return,
            Ok(e) => e
                .paths
                .iter()
                .any(|p| inside.iter().any(|r| p.starts_with(r))),
            Err(_) => true,
        };
        let _ = tx.send(in_root);
    })
    .map_err(|e| e.to_string())?;
    for dir in &roots {
        watcher
            .watch(dir, RecursiveMode::Recursive)
            .map_err(|e| format!("Could not watch {}: {e}", dir.display()))?;
    }
    for dir in &parents {
        watcher
            .watch(dir, RecursiveMode::NonRecursive)
            .map_err(|e| format!("Could not watch {}: {e}", dir.display()))?;
    }
    std::thread::Builder::new()
        .name("skills-watch".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut changed = first;
                while let Ok(more) = rx.recv_timeout(BURST) {
                    changed |= more;
                }
                let now: Vec<bool> = dirs.iter().map(|d| d.is_dir()).collect();
                if now != present
                    && let Some(slot) = slot.upgrade()
                {
                    match arm(Arc::clone(&dirs), Arc::clone(&on_change), Arc::downgrade(&slot)) {
                        Ok(watcher) => {
                            *slot.locked() = Some(watcher);
                            changed = true;
                        }
                        Err(e) => {
                            log::warn!(error:% = e; "could not watch a new skills folder: {{error}}");
                        }
                    }
                }
                if changed {
                    (on_change.locked())();
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(watcher)
}

/// What Patchwork's own agent is told about the skills, which it reads with its file tools.
#[must_use]
pub fn instructions(skills: &[Skill]) -> Option<String> {
    if skills.is_empty() {
        return None;
    }
    let mut text = String::from(
        "Skills: each is a SKILL.md with instructions for one kind of task. When a task matches a \
         skill, read its SKILL.md first and follow it.",
    );
    for skill in skills {
        let _ = write!(text, "\n- {} ({})", skill.name, skill.path);
        if let Some(description) = &skill.description {
            let _ = write!(text, ": {description}");
        }
    }
    Some(text)
}
