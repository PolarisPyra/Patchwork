//! The variables an agent CLI is started with, set on its Details page: restarting its
//! processes so they take the variables as set now, and checking which processes have them.

// Rust guideline compliant 2026-11-29

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use crate::core::Core;
use crate::core::orchestration::Runner;
use crate::core::provider::AgentKind;

/// What restarting a CLI's processes did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Restarted {
    /// Idle processes stopped now; their chats' next message starts a new one.
    pub stopped: usize,
    /// Processes replying, which stop once the reply ends.
    pub after_reply: usize,
}

/// How the CLI's processes that are up compare with the variables set for it now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvCheck {
    /// Processes up with the variables as they are set now.
    pub applied: usize,
    /// Processes up with other variables, which a restart brings up to date.
    pub outdated: usize,
    /// The names of the variables that differ in any outdated process, sorted.
    pub differing: Vec<String>,
}

impl EnvCheck {
    /// The processes up, with the variables as set now or not.
    #[must_use]
    pub fn processes(&self) -> usize {
        self.applied + self.outdated
    }
}

/// The names of the variables that differ between `launched` and `wanted`: set in one and not
/// the other, or set to another value.
fn differing<'a>(
    launched: &'a [(String, String)],
    wanted: &'a [(String, String)],
) -> BTreeSet<&'a str> {
    let missing = wanted.iter().filter(|w| !launched.contains(w));
    let extra = launched
        .iter()
        .filter(|(name, _)| !wanted.iter().any(|(n, _)| n == name));
    missing
        .chain(extra)
        .map(|(name, _)| name.as_str())
        .collect()
}

/// Compares each process's variables, as `launched`, with `wanted`.
fn check(launched: &[Vec<(String, String)>], wanted: &[(String, String)]) -> EnvCheck {
    let mut out = EnvCheck::default();
    let mut names = BTreeSet::new();
    for env in launched {
        let differ = differing(env, wanted);
        if differ.is_empty() {
            out.applied += 1;
        } else {
            out.outdated += 1;
            names.extend(differ.into_iter().map(str::to_string));
        }
    }
    out.differing = names.into_iter().collect();
    out
}

impl Runner {
    /// The chats with an `agent` process up, each with whether it is idle.
    fn agent_chats(&self, agent: AgentKind) -> Vec<(String, bool)> {
        self.with_runs(|runs| {
            runs.iter()
                .filter_map(|(id, run)| {
                    let turn = run.turn.as_ref().filter(|t| t.agent == agent)?;
                    Some((id.clone(), turn.idle.load(Ordering::SeqCst)))
                })
                .collect()
        })
    }

    /// The variables each `agent` process that is up was started with.
    fn agent_env(&self, agent: AgentKind) -> Vec<Vec<(String, String)>> {
        self.with_runs(|runs| {
            runs.values()
                .filter_map(|run| run.turn.as_ref().filter(|t| t.agent == agent))
                .map(|turn| turn.user_env.clone())
                .collect()
        })
    }
}

impl Core {
    /// Restarts `agent`'s CLI: stops its idle processes, and has those replying stop once the
    /// reply ends, so every chat's next message starts it with the variables as set now.
    pub fn restart_cli(&self, agent: AgentKind) -> Restarted {
        let mut out = Restarted::default();
        for (chat_id, idle) in self.runner.agent_chats(agent) {
            if idle {
                out.stopped += 1;
            } else {
                out.after_reply += 1;
            }
            self.runner.retire_idle(&chat_id);
        }
        log::info!(
            agent:? = agent, stopped:% = out.stopped, after_reply:% = out.after_reply;
            "restarted {{agent}}: {{stopped}} stopped, {{after_reply}} after their reply"
        );
        out
    }

    /// Checks which of `agent`'s processes that are up were started with its variables as
    /// they are set now.
    #[must_use]
    pub fn check_cli_env(&self, agent: AgentKind) -> EnvCheck {
        let wanted = self.store.settings().agent_vars(agent);
        check(&self.runner.agent_env(agent), &wanted)
    }
}

#[cfg(test)]
mod tests {
    use super::check;

    fn env(vars: &[(&str, &str)]) -> Vec<(String, String)> {
        vars.iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn a_process_started_with_the_variables_as_set_has_them() {
        let wanted = env(&[("A", "1"), ("B", "2")]);
        let out = check(&[env(&[("B", "2"), ("A", "1")])], &wanted);
        assert_eq!((out.applied, out.outdated), (1, 0));
        assert!(out.differing.is_empty());
    }

    #[test]
    fn a_variable_added_changed_or_removed_since_makes_a_process_outdated() {
        let wanted = env(&[("A", "1"), ("B", "3")]);
        let launched = [
            env(&[("A", "1")]),
            env(&[("A", "1"), ("B", "2")]),
            env(&[("A", "1"), ("B", "3"), ("C", "x")]),
            env(&[("A", "1"), ("B", "3")]),
        ];
        let out = check(&launched, &wanted);
        assert_eq!((out.applied, out.outdated), (1, 3));
        assert_eq!(out.differing, ["B", "C"]);
        assert_eq!(out.processes(), 4);
    }

    #[test]
    fn no_process_up_is_nothing_to_check() {
        let out = check(&[], &env(&[("A", "1")]));
        assert_eq!(out.processes(), 0);
    }
}
