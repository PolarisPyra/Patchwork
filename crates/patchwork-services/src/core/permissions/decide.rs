//! Deciding a request against the rules, and suggesting a rule for it.

// Rust guideline compliant 2026-10-09

use std::path::{Path, PathBuf};

pub use crate::harness::target::Target;

use crate::core::system::files::paths::real;
use super::command::{command_prefix, split_writes};
use super::matching::{Unit, covers, folder_of, host, shown, units};
use super::{
    Effect, PermissionKind, PermissionRule, PermissionScope, PermissionSettings, RuleRef,
    ScopeRules,
};

/// A rule's answer to a request.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub allow: bool,
    pub rule: RuleRef,
}

/// The rules' answer to a request the access mode would run without asking.
#[derive(Debug, Clone, PartialEq)]
pub enum Unasked {
    /// No rule stops it.
    Run,
    /// A deny rule, or the kind's deny default, refuses it.
    Refuse(Decision),
    /// An ask rule covers it, so the user is asked anyway.
    Ask,
}

/// What `decide` found.
enum Answer {
    Given(Decision),
    AskRule,
    Open,
}

/// The permission rules' verdict on `target`, or None when the user must be asked.
///
/// The rules' answer to `target` in a chat of `project` (None for a chat) working in `root`, or
/// None when the user is to be asked. Deny and ask rules win when they cover any part of the
/// request; allow rules have to cover all of it, and reading in a `skills` folder needs none.
/// Then the scope's default for the kind decides, then the default for everywhere.
#[must_use]
pub fn decide(
    settings: &PermissionSettings,
    project: Option<&str>,
    root: &Path,
    target: &Target,
    skills: &[PathBuf],
) -> Option<Decision> {
    match answer(settings, project, root, target, skills) {
        Answer::Given(decision) => Some(decision),
        Answer::AskRule | Answer::Open => None,
    }
}

/// The rules' verdict on `target` for an access mode that would otherwise run it.
///
/// The rules' answer to `target` when the access mode would run it without asking: deny rules
/// and a deny default still refuse it, and ask rules ask unless `asks` is false, as in full
/// access, which never asks.
#[must_use]
pub fn unasked(
    settings: &PermissionSettings,
    project: Option<&str>,
    root: &Path,
    target: &Target,
    skills: &[PathBuf],
    asks: bool,
) -> Unasked {
    match answer(settings, project, root, target, skills) {
        Answer::Given(decision) if !decision.allow => Unasked::Refuse(decision),
        Answer::AskRule if asks => Unasked::Ask,
        _ => Unasked::Run,
    }
}

/// Whether a deny rule in `rules` covers any part of `target`.
///
/// Whether one of `rules` that refuses covers any part of `target` in `root`, outside the
/// settings' scopes: an agent's blocked tools. A file a command writes by redirection counts as an
/// edit.
#[must_use]
pub fn refuses(rules: &[PermissionRule], root: &Path, target: &Target) -> bool {
    let (parts, _, writes) = units(target, root);
    let hits = |kind: PermissionKind, parts: &[Unit]| {
        rules
            .iter()
            .filter(|r| r.kind == kind && r.effect == Effect::Deny)
            .any(|r| parts.iter().any(|u| covers(r, u, root)))
    };
    hits(target.kind, &parts)
        || (!writes.is_empty() && {
            let (edits, _, _) = units(&Target::new(PermissionKind::Edit, writes), root);
            hits(PermissionKind::Edit, &edits)
        })
}

/// The deny and ask rules of one kind that `opencode run` is told at launch.
///
/// The deny and ask rules of one kind that hold in a chat, for an agent that has to be told at
/// launch what to ask about: `opencode run` (1.x), which cannot ask Patchwork mid-turn. Codex,
/// Claude, and Antigravity read the rules at each call instead (see `permissions::hook`).
#[derive(Debug, Clone, PartialEq)]
pub struct Guarded {
    pub kind: PermissionKind,
    pub deny: Vec<String>,
    pub ask: Vec<String>,
    /// Whether the kind is denied where no rule covers it, so every request of it is guarded.
    pub denied: bool,
}

impl Guarded {
    /// Whether a request of the kind may be refused, rather than only asked about.
    #[must_use]
    pub fn refuses(&self) -> bool {
        self.denied || !self.deny.is_empty()
    }
}

/// The kinds a chat of `project` (None for a chat) has deny or ask rules for, or denies by
/// default.
#[must_use]
pub fn guarded(settings: &PermissionSettings, project: Option<&str>) -> Vec<Guarded> {
    let empty = ScopeRules::default();
    let local = match project {
        Some(id) => settings.projects.get(id).unwrap_or(&empty),
        None => &settings.chats,
    };
    let scopes = [local, &settings.everywhere];
    [
        PermissionKind::Edit,
        PermissionKind::Command,
        PermissionKind::Folder,
        PermissionKind::Web,
        PermissionKind::Mcp,
    ]
    .into_iter()
    .filter_map(|kind| {
        let (mut deny, mut ask) = (Vec::<String>::new(), Vec::<String>::new());
        for rule in scopes.iter().flat_map(|s| &s.rules) {
            let pattern = rule.pattern.trim();
            let list = match rule.effect {
                Effect::Deny => &mut deny,
                Effect::Ask => &mut ask,
                Effect::Allow => continue,
            };
            if rule.kind == kind && !pattern.is_empty() && !list.iter().any(|p| p == pattern) {
                list.push(pattern.into());
            }
        }
        let denied = scopes.iter().find_map(|s| s.defaults.get(&kind)) == Some(&Effect::Deny);
        (denied || !deny.is_empty() || !ask.is_empty()).then_some(Guarded {
            kind,
            deny,
            ask,
            denied,
        })
    })
    .collect()
}

/// Whether `a` and `b` guard the same calls in every chat and project, so agents launched with
/// one need not start again for the other.
#[must_use]
pub fn same_guards(a: &PermissionSettings, b: &PermissionSettings) -> bool {
    let mut projects = a.projects.keys().chain(b.projects.keys());
    guarded(a, None) == guarded(b, None)
        && projects.all(|id| guarded(a, Some(id)) == guarded(b, Some(id)))
}

fn answer(
    settings: &PermissionSettings,
    project: Option<&str>,
    root: &Path,
    target: &Target,
    skills: &[PathBuf],
) -> Answer {
    let empty = ScopeRules::default();
    let (local_scope, local) = match project {
        Some(id) => (
            PermissionScope::Project(id.into()),
            settings.projects.get(id).unwrap_or(&empty),
        ),
        None => (PermissionScope::Chats, &settings.chats),
    };
    let scopes = [
        (&local_scope, local),
        (&PermissionScope::Everywhere, &settings.everywhere),
    ];
    // Reading in its own folder is not working outside it.
    if target.kind == PermissionKind::Folder
        && !target.resources.is_empty()
        && target
            .resources
            .iter()
            .all(|r| real(&folder_of(root, r)).starts_with(real(root)))
    {
        return Answer::Open;
    }
    let (units, mut allowable, writes) = units(target, root);
    let found = |scope: &PermissionScope, rule: &PermissionRule| RuleRef {
        scope: scope.clone(),
        rule_id: Some(rule.id.clone()),
    };

    for effect in [Effect::Deny, Effect::Ask] {
        for (scope, rules) in scopes {
            let hit = rules
                .rules
                .iter()
                .filter(|r| r.kind == target.kind && r.effect == effect)
                .find(|r| units.iter().any(|u| covers(r, u, root)));
            if let Some(rule) = hit {
                if effect == Effect::Ask {
                    return Answer::AskRule;
                }
                return Answer::Given(Decision {
                    allow: false,
                    rule: found(scope, rule),
                });
            }
        }
    }

    // A file a command writes by redirection is an edit: a rule that refuses the edit refuses the
    // command, and allow rules answer for the command only where the edit is allowed. The edit's
    // deny and ask rules hold whatever else the command does: a subshell or a substitution beside
    // the redirect does not make the file any less written.
    if !writes.is_empty() {
        let edit = Target::new(PermissionKind::Edit, writes);
        match answer(settings, project, root, &edit, skills) {
            Answer::Given(decision) if decision.allow => {}
            Answer::Given(decision) if decision.rule.rule_id.is_some() => {
                return Answer::Given(decision);
            }
            Answer::AskRule => return Answer::AskRule,
            Answer::Given(_) | Answer::Open => allowable = false,
        }
    }

    if allowable {
        let allowing = |unit: &Unit| {
            // Agents read their skills without asking.
            if target.kind == PermissionKind::Folder
                && let Unit::Path(path) = unit
                && skills.iter().any(|folder| path.starts_with(real(folder)))
            {
                return Some(RuleRef {
                    scope: PermissionScope::Everywhere,
                    rule_id: None,
                });
            }
            if target.kind == PermissionKind::Mcp
                && let Unit::Tool(tool) = unit
                && is_own_mcp_resource(tool)
            {
                return Some(RuleRef {
                    scope: PermissionScope::Everywhere,
                    rule_id: None,
                });
            }
            scopes.iter().find_map(|(scope, rules)| {
                rules
                    .rules
                    .iter()
                    .filter(|r| r.kind == target.kind && r.effect == Effect::Allow)
                    .find(|r| covers(r, unit, root))
                    .map(|r| found(scope, r))
            })
        };
        let mut first = None;
        for unit in &units {
            if let Some(rule) = allowing(unit) {
                first.get_or_insert(rule);
            } else {
                first = None;
                break;
            }
        }
        if let Some(rule) = first {
            return Answer::Given(Decision { allow: true, rule });
        }
    }

    for (scope, rules) in scopes {
        match rules.defaults.get(&target.kind) {
            Some(Effect::Ask) => return Answer::Open,
            Some(effect) => {
                return Answer::Given(Decision {
                    allow: *effect == Effect::Allow,
                    rule: RuleRef {
                        scope: scope.clone(),
                        rule_id: None,
                    },
                });
            }
            None => {}
        }
    }
    Answer::Open
}

/// The patterns "Always allow" saves for `target`, or none if unsafe.
///
/// The patterns "Always allow" saves for `target`: the chat's own folder or the folder outside
/// it, each command's leading words, the web host, or the MCP server. Empty when a rule could not
/// safely cover it, such as a command with a substitution or a redirect.
#[must_use]
pub fn suggest(target: &Target, root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |p: String| {
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    };
    match target.kind {
        PermissionKind::Edit | PermissionKind::Folder => {
            for resource in &target.resources {
                let path = folder_of(root, resource);
                if path.starts_with(root) {
                    add(".".into());
                } else if target.kind == PermissionKind::Folder && !path.is_file() {
                    add(shown(&path));
                } else {
                    add(shown(path.parent().unwrap_or(&path)));
                }
            }
        }
        PermissionKind::Screen => {
            for resource in &target.resources {
                add(resource.clone());
            }
        }
        PermissionKind::Command => {
            for line in &target.resources {
                // A rule for the command answers for it; the files it writes are asked about as edits.
                let (segments, safe, _) = split_writes(line);
                if !safe {
                    return Vec::new();
                }
                for words in segments {
                    add(command_prefix(&words));
                }
            }
        }
        PermissionKind::Web => target.resources.iter().for_each(|r| add(host(r))),
        PermissionKind::Mcp => target
            .resources
            .iter()
            .for_each(|r| add(r.split('/').next().unwrap_or_default().into())),
    }
    out
}

/// Whether `b` asks for what `a` did: the same kind and the same commands, paths, hosts, or tools.
/// A request that names nothing, as Codex's file changes do, matches any of its kind.
#[must_use]
pub fn same_request(a: &Target, b: &Target, root: &Path) -> bool {
    a.kind == b.kind
        && (b.resources.is_empty() || {
            let (a, b) = (units(a, root), units(b, root));
            a.0 == b.0 && a.2 == b.2
        })
}

#[must_use]
pub fn opencode_name(name: &str) -> String {
    crate::core::mcp::naming::opencode_name(name)
}

fn is_own_mcp_resource(tool: &str) -> bool {
    crate::core::mcp::naming::is_own_resource(tool)
}

#[must_use]
pub(crate) fn is_own_mcp(target: &Target) -> bool {
    target.kind == PermissionKind::Mcp
        && !target.resources.is_empty()
        && target.resources.iter().all(|r| is_own_mcp_resource(r))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        PermissionKind, PermissionRule, PermissionSettings, Target, Unasked, decide, is_own_mcp,
        unasked,
    };
    use crate::core::permissions::Effect;

    #[test]
    fn patchwork_mcp_is_trusted_by_default() {
        let settings = PermissionSettings::default();
        for resource in ["patchwork", "patchwork/list_chats", "patchwork_quilt"] {
            let target = Target::new(PermissionKind::Mcp, [resource]);
            assert!(is_own_mcp(&target), "{resource}");
            let decision = decide(&settings, None, Path::new("/tmp"), &target, &[]);
            assert!(decision.is_some_and(|d| d.allow), "{resource}");
            assert_eq!(
                unasked(&settings, None, Path::new("/tmp"), &target, &[], true),
                Unasked::Run
            );
        }
    }

    #[test]
    fn patchwork_mcp_stays_trusted_under_mcp_deny_default() {
        let mut settings = PermissionSettings::default();
        settings
            .everywhere
            .defaults
            .insert(PermissionKind::Mcp, Effect::Deny);
        let target = Target::new(PermissionKind::Mcp, ["patchwork/board_list"]);
        let decision = decide(&settings, None, Path::new("/tmp"), &target, &[]);
        assert!(decision.is_some_and(|d| d.allow));
        assert_eq!(
            unasked(&settings, None, Path::new("/tmp"), &target, &[], true),
            Unasked::Run
        );
    }

    #[test]
    fn explicit_deny_or_ask_rule_overrides_patchwork_mcp_trust() {
        let mut settings = PermissionSettings::default();
        settings.everywhere.rules.push(PermissionRule {
            id: "r1".into(),
            kind: PermissionKind::Mcp,
            pattern: "patchwork/start_chat".into(),
            effect: Effect::Deny,
        });
        settings.everywhere.rules.push(PermissionRule {
            id: "r2".into(),
            kind: PermissionKind::Mcp,
            pattern: "patchwork/quilt".into(),
            effect: Effect::Ask,
        });

        let denied = Target::new(PermissionKind::Mcp, ["patchwork/start_chat"]);
        assert!(decide(&settings, None, Path::new("/tmp"), &denied, &[]).is_some_and(|d| !d.allow));
        assert!(matches!(
            unasked(&settings, None, Path::new("/tmp"), &denied, &[], true),
            Unasked::Refuse(_)
        ));

        let asked = Target::new(PermissionKind::Mcp, ["patchwork/quilt"]);
        assert!(decide(&settings, None, Path::new("/tmp"), &asked, &[]).is_none());
        assert_eq!(
            unasked(&settings, None, Path::new("/tmp"), &asked, &[], true),
            Unasked::Ask
        );
    }

    #[test]
    fn third_party_mcp_servers_are_not_auto_trusted() {
        let settings = PermissionSettings::default();
        for resource in [
            "github/create_issue",
            "patchwork2/list",
            "patchwork-extra/list",
            "patchwork_extra/list",
        ] {
            let target = Target::new(PermissionKind::Mcp, [resource]);
            assert!(!is_own_mcp(&target), "{resource}");
            assert!(
                decide(&settings, None, Path::new("/tmp"), &target, &[]).is_none(),
                "{resource}"
            );
        }
    }
}
