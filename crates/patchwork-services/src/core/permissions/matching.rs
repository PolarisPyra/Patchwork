//! Whether a rule's patterns cover a request: paths inside folders, hosts, and command prefixes, compared unit by unit.

// Rust guideline compliant 2026-10-09

use std::path::{Component, Path, PathBuf};
use globset::GlobBuilder;
use crate::core::system::files::paths::{home_dir, real, resolve};
use crate::core::system::ssh;
use super::{Effect, PermissionKind, PermissionRule};
use super::command::{does_more, handed_code, may_run, split_writes};
use super::{Target, opencode_name};

pub(super) fn is_remote(root: &Path) -> bool {
    root.to_str().is_some_and(ssh::is_remote)
}

fn lexical_fold(base: &str, rel: &str) -> String {
    let joined = if rel.starts_with('/') || ssh::has_drive(rel) {
        PathBuf::from(rel)
    } else if rel.is_empty() {
        PathBuf::from(base)
    } else {
        Path::new(base).join(rel)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    let text = out.to_string_lossy().replace('\\', "/");
    if text.is_empty() && (base.starts_with('/') || rel.starts_with('/')) {
        "/".into()
    } else {
        text
    }
}

pub(super) fn resolve_path(root: &Path, path: &str) -> PathBuf {
    let trimmed = path.trim();
    if let Some(remote) = ssh::split(trimmed) {
        let folded = lexical_fold(remote.path, "");
        return PathBuf::from(ssh::root(remote.host, &folded));
    }
    if let Some(loc) = root.to_str().and_then(ssh::split) {
        if trimmed == "~" || trimmed.starts_with("~/") {
            return PathBuf::from(ssh::root(loc.host, &format!("/{trimmed}")));
        }
        let folded = lexical_fold(loc.path, trimmed);
        return PathBuf::from(ssh::root(loc.host, &folded));
    }
    resolve(root, trimmed)
}

pub(super) fn real_path(root: &Path, path: &Path) -> PathBuf {
    if is_remote(root) {
        path.to_path_buf()
    } else {
        real(path)
    }
}

pub(super) fn is_inside_root(root: &Path, resource: &str) -> bool {
    let target = real_path(root, &folder_of(root, resource));
    let base = real_path(root, root);
    target.starts_with(&base)
}

fn has_glob_syntax(pattern: &str) -> bool {
    let stripped = pattern.strip_suffix("/*").unwrap_or(pattern);
    stripped.contains(['*', '?', '[', '{'])
}

fn matches_glob(pattern: &str, path: &Path, root: &Path) -> bool {
    let relative_only = pattern.starts_with("./");
    let normalized = pattern.strip_prefix("./").unwrap_or(pattern);
    let Ok(glob) = GlobBuilder::new(normalized)
        .literal_separator(false)
        .build()
    else {
        return false;
    };
    let matcher = glob.compile_matcher();
    let real_root = real_path(root, root);
    if relative_only {
        return path
            .strip_prefix(&real_root)
            .is_ok_and(|rel| matcher.is_match(rel));
    }
    if let Ok(rel) = path.strip_prefix(&real_root)
        && matcher.is_match(rel)
    {
        return true;
    }
    if matcher.is_match(path) {
        return true;
    }
    let display = shown(path);
    if matcher.is_match(Path::new(&display)) {
        return true;
    }
    if !normalized.contains('/')
        && let Some(name) = path.file_name()
        && matcher.is_match(Path::new(name))
    {
        return true;
    }
    false
}

/// One part of a request a rule has to cover.
#[derive(Debug, PartialEq)]
pub(super) enum Unit {
    Path(PathBuf),
    /// A simple command's words.
    Command(Vec<String>),
    /// Code a command hands an interpreter to run, as `python -c` does.
    Code(String),
    Host(String),
    /// An MCP `server/tool`.
    Tool(String),
    /// A request with nothing to match, which only `*` covers.
    Unknown,
}

/// The parts of `target`, whether allow rules may answer it at all, and the files its commands
/// write by redirection, which Edit rules answer for.
pub(super) fn units(target: &Target, root: &Path) -> (Vec<Unit>, bool, Vec<String>) {
    let mut allowable = true;
    let mut writes = Vec::new();
    let mut units: Vec<Unit> = match target.kind {
        PermissionKind::Edit => target
            .resources
            .iter()
            .map(|r| Unit::Path(real_path(root, &resolve_path(root, r))))
            .collect(),
        PermissionKind::Folder => target
            .resources
            .iter()
            .map(|r| Unit::Path(real_path(root, &folder_of(root, r))))
            .collect(),
        PermissionKind::Command => target
            .resources
            .iter()
            .flat_map(|line| {
                let (segments, safe, written) = split_writes(line);
                if segments.is_empty() && !line.trim().is_empty() {
                    allowable = false;
                }
                allowable &= safe;
                writes.extend(written);
                let code: Vec<Unit> = segments
                    .iter()
                    .filter_map(|words| handed_code(words, line))
                    .map(Unit::Code)
                    .collect();
                segments.into_iter().map(Unit::Command).chain(code)
            })
            .collect(),
        PermissionKind::Web => target
            .resources
            .iter()
            .map(|r| Unit::Host(host(r)))
            .collect(),
        PermissionKind::Mcp => target
            .resources
            .iter()
            .map(|r| Unit::Tool(r.clone()))
            .collect(),
        // The screen is one resource, named `screen`, and a rule either covers it or not.
        PermissionKind::Screen => target
            .resources
            .iter()
            .map(|r| Unit::Tool(r.clone()))
            .collect(),
    };
    if units.is_empty() {
        units.push(Unit::Unknown);
    }
    (units, allowable, writes)
}

pub(super) fn covers(rule: &PermissionRule, unit: &Unit, root: &Path) -> bool {
    let pattern = rule.pattern.trim();
    if pattern == "*" {
        return true;
    }
    match unit {
        Unit::Path(path) => match pattern {
            "." | "./" | "./*" => path.starts_with(real_path(root, root)),
            "/" | "/*" => {
                if let Some(loc) = root.to_str().and_then(ssh::split) {
                    path.starts_with(Path::new(&ssh::root(loc.host, "/")))
                } else {
                    path.starts_with(Path::new("/"))
                }
            }
            "~" | "~/" | "~/*" => {
                if is_remote(root) {
                    path.starts_with(resolve_path(root, "~"))
                } else {
                    home_dir().is_some_and(|home| path.starts_with(real(&home)))
                }
            }
            _ if has_glob_syntax(pattern) => matches_glob(pattern, path, root),
            _ => path.starts_with(real_path(root, &folder_of(root, pattern))),
        },
        Unit::Command(words) => {
            let wanted: Vec<&str> = pattern.split_whitespace().collect();
            !wanted.is_empty()
                && words.len() >= wanted.len()
                && wanted
                    .iter()
                    .zip(words)
                    .enumerate()
                    .all(|(i, (want, word))| {
                        let want = if i == 0 && rule.effect != Effect::Allow {
                            want.rsplit('/').next().unwrap_or(want)
                        } else {
                            *want
                        };
                        let word = if i == 0 && rule.effect != Effect::Allow {
                            word.rsplit('/').next().unwrap_or(word)
                        } else {
                            word.as_str()
                        };
                        want == word
                    })
                && (rule.effect != Effect::Allow || !does_more(&words[0], &words[wanted.len()..]))
        }
        Unit::Code(code) => {
            rule.effect == Effect::Allow
                || pattern
                    .split_whitespace()
                    .next()
                    .is_some_and(|program| may_run(code, program))
        }
        Unit::Host(req_host) => {
            let trimmed = pattern.trim();
            let without_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
            let cleaned = host(without_scheme.trim_start_matches("*."));
            !req_host.is_empty()
                && !cleaned.is_empty()
                && (*req_host == cleaned || req_host.ends_with(&format!(".{cleaned}")))
        }
        Unit::Tool(tool) => {
            let opencode_id = match pattern.split_once('/') {
                Some((server, name)) => {
                    format!("{}_{}", opencode_name(server), opencode_name(name))
                }
                None => opencode_name(pattern),
            };
            tool == pattern
                || tool
                    .strip_prefix(pattern)
                    .is_some_and(|rest| rest.starts_with('/'))
                || !tool.contains('/')
                    && (*tool == opencode_id
                        || (!pattern.contains('/')
                            && tool
                                .strip_prefix(&opencode_id)
                                .is_some_and(|rest| rest.starts_with('_'))))
        }
        Unit::Unknown => {
            rule.effect != Effect::Allow
                && matches!(rule.kind, PermissionKind::Edit | PermissionKind::Folder)
                && matches!(
                    pattern,
                    "." | "./" | "./*" | "/" | "/*" | "~" | "~/" | "~/*"
                )
        }
    }
}

pub(super) fn folder_of(root: &Path, resource: &str) -> PathBuf {
    let raw = resource.trim();
    let trimmed = raw.trim_end_matches('*').trim_end_matches('/');
    match trimmed {
        "" if raw.starts_with('/') => resolve_path(root, "/"),
        "~" => {
            if is_remote(root) {
                resolve_path(root, "~")
            } else {
                home_dir().unwrap_or_default()
            }
        }
        _ => resolve_path(root, trimmed),
    }
}

pub(super) fn shown(path: &Path) -> String {
    if path.to_str().is_some_and(ssh::is_remote) {
        return path.display().to_string();
    }
    let rest = home_dir().and_then(|home| {
        path.strip_prefix(&home)
            .ok()
            .or_else(|| path.strip_prefix(real(&home)).ok())
            .map(Path::to_path_buf)
    });
    match rest {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

pub(super) fn host(resource: &str) -> String {
    let rest = resource
        .trim()
        .split_once("://")
        .map_or(resource.trim(), |(_, rest)| rest);
    if rest.contains(|c: char| c == '\\' || c.is_whitespace() || c.is_control()) {
        return String::new();
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if let Some(bracketed) = host.strip_prefix('[') {
        bracketed.split_once(']').map_or("", |(ip, _)| ip)
    } else if host.parse::<std::net::IpAddr>().is_ok() {
        host
    } else {
        host.split(':').next().unwrap_or_default()
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}
