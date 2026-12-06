//! Saving and removing rules from an approval: "Always allow", and "Ask next time" on a rule
//! that answered one.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use crate::core::{Error, Core};

use super::matching::host;
use super::types::{
    Effect, PermissionKind, PermissionRule, PermissionScope, PermissionSettings, ScopeRules,
};

#[must_use]
pub fn lint_rule(rule: &PermissionRule, existing: &[PermissionRule]) -> Vec<String> {
    let mut warnings = Vec::new();
    let trimmed = rule.pattern.trim();
    if trimmed.is_empty() {
        warnings.push("Rule pattern is empty and matches nothing".into());
        return warnings;
    }
    match rule.kind {
        PermissionKind::Edit | PermissionKind::Folder if trimmed != "*" => {
            if trimmed.contains(['*', '?', '[', '{'])
                && let Err(error) = globset::GlobBuilder::new(trimmed)
                    .literal_separator(false)
                    .build()
            {
                warnings.push(format!("Invalid glob syntax: {error}"));
            }
        }
        PermissionKind::Command if trimmed != "*" => {
            if let Some(program) = trimmed.split_whitespace().next()
                && (program.contains('/') || program.contains('\\'))
            {
                warnings.push(
                    "Command rule uses a path; prefer the command name so it matches regardless of location".into(),
                );
            }
        }
        PermissionKind::Web if trimmed != "*" => {
            if trimmed.contains("://") || trimmed.contains(['/', '?', '#']) {
                warnings.push("Web rule should be a host pattern without scheme or path".into());
            }
            let without_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
            if host(without_scheme.trim_start_matches("*.")).is_empty() {
                warnings.push("Web rule host is empty and matches nothing".into());
            }
        }
        _ => {}
    }
    if rule.effect == Effect::Allow {
        if existing.iter().any(|other| {
            other.id != rule.id
                && other.kind == rule.kind
                && other.effect == Effect::Deny
                && (other.pattern.trim() == "*" || other.pattern.trim() == trimmed)
        }) {
            warnings.push("Allow rule is shadowed by an existing Deny rule".into());
        }
    } else if rule.effect == Effect::Deny
        && existing.iter().any(|other| {
            other.id != rule.id
                && other.kind == rule.kind
                && other.effect == Effect::Allow
                && other.pattern.trim() == trimmed
        })
    {
        warnings.push("Deny rule overrides an existing Allow rule".into());
    }
    warnings
}

fn normalize_rule(mut rule: PermissionRule) -> Option<PermissionRule> {
    let trimmed = rule.pattern.trim();
    if trimmed.is_empty() {
        return None;
    }
    rule.pattern = match rule.kind {
        PermissionKind::Web if trimmed != "*" => {
            let without_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
            let wildcard = without_scheme.starts_with("*.");
            let cleaned = host(without_scheme.trim_start_matches("*."));
            if cleaned.is_empty() {
                return None;
            }
            if wildcard {
                format!("*.{cleaned}")
            } else {
                cleaned
            }
        }
        PermissionKind::Command if trimmed != "*" => {
            trimmed.split_whitespace().collect::<Vec<_>>().join(" ")
        }
        PermissionKind::Edit | PermissionKind::Folder if trimmed != "*" => {
            if trimmed.contains(['*', '?', '[', '{'])
                && let Err(error) = globset::GlobBuilder::new(trimmed)
                    .literal_separator(false)
                    .build()
            {
                log::warn!(pattern:% = trimmed, error:% = error; "saving permission rule with invalid glob pattern");
            }
            trimmed.to_string()
        }
        _ => trimmed.to_string(),
    };
    Some(rule)
}

impl Core {
    /// Adds `rules` to `scope`. A rule of the same kind and pattern is replaced, so saving one
    /// twice keeps one.
    ///
    /// # Errors
    ///
    /// Returns an error when the settings cannot be saved.
    pub fn save_permission_rules(
        self: &Arc<Self>,
        scope: &PermissionScope,
        rules: Vec<PermissionRule>,
    ) -> Result<(), Error> {
        let mut settings = self.store.settings();
        let existing = scope_rules(&mut settings.permissions, scope).rules.clone();
        for rule in &rules {
            for warning in lint_rule(rule, &existing) {
                log::warn!(kind:? = rule.kind, pattern:% = rule.pattern, warning:% = warning; "permission rule lint warning");
            }
        }
        let rules: Vec<PermissionRule> = rules.into_iter().filter_map(normalize_rule).collect();
        if rules.is_empty() {
            return Ok(());
        }
        self.change_rules(scope, |to| {
            to.retain(|r| {
                !rules
                    .iter()
                    .any(|n| n.kind == r.kind && n.pattern == r.pattern)
            });
            to.extend(rules);
        })
    }

    /// Removes the rule `rule_id` from `scope`, so its requests are asked about again.
    ///
    /// # Errors
    ///
    /// Returns an error when the settings cannot be saved.
    pub fn remove_permission_rule(
        self: &Arc<Self>,
        scope: &PermissionScope,
        rule_id: &str,
    ) -> Result<(), Error> {
        self.change_rules(scope, |to| to.retain(|r| r.id != rule_id))
    }

    fn change_rules(
        self: &Arc<Self>,
        scope: &PermissionScope,
        change: impl FnOnce(&mut Vec<PermissionRule>),
    ) -> Result<(), Error> {
        let mut settings = self.store.settings();
        change(&mut scope_rules(&mut settings.permissions, scope).rules);
        self.update_settings(|s| *s = settings)
    }
}

/// The rules `scope` keeps, made empty for a project that has none yet.
fn scope_rules<'a>(p: &'a mut PermissionSettings, scope: &PermissionScope) -> &'a mut ScopeRules {
    match scope {
        PermissionScope::Everywhere => &mut p.everywhere,
        PermissionScope::Chats => &mut p.chats,
        PermissionScope::Project(id) => p.projects.entry(id.clone()).or_default(),
    }
}
