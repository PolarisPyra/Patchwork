//! A queued task's way into its project: the project's branch is brought into the task's, the
//! project's checks run on the result, and that very commit is merged.

use std::time::Duration;

use super::git::{git, identity, in_progress, in_worktree, merge_lock};
use super::state::Worktree;
use crate::core::chats::{NOT_FOUND, Role};
use crate::core::{Core, Error, checks};

/// How long a queued task's checks may run, which a cold build in a new worktree can take up.
const CHECK_LIMIT: Duration = Duration::from_secs(20 * 60);

/// What a queued task's turn came to, when nothing went wrong that the person has to see to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Queued {
    /// It is in the branch named, or had nothing that wasn't.
    Merged(String),
    /// Its work, up to `commit`, meets the project's in these files.
    Conflict {
        commit: String,
        from: String,
        files: Vec<String>,
    },
    /// The project's checks don't pass on `commit`.
    Failing {
        commit: String,
        command: String,
        output: String,
    },
    /// It is at work, or the project's branch moved on meanwhile.
    Later,
    /// It was taken out of the queue.
    Left,
}

/// What a queued task is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Doing {
    Updating,
    Checking,
    Merging,
}

/// A task's commit that has all of its project's branch, as it stood at `head`.
#[derive(Debug)]
struct Ready {
    into: String,
    head: String,
    commit: String,
}

impl Core {
    /// Whether the worktree of task `chat_id` is at rest: nobody works in it, and no message
    /// waits. After a message to its agent was `sent`, whether that was answered too.
    pub(crate) fn queue_ready(&self, chat_id: &str, sent: bool) -> bool {
        if self.busy(chat_id) {
            return false;
        }
        let Some(chat) = self.store.chat(chat_id) else {
            return true;
        };
        let waits = chat.messages.iter().any(|m| m.queued);
        let answered = chat
            .messages
            .last()
            .is_some_and(|m| m.role == Role::Assistant);
        !waits && (answered || !sent)
    }

    /// Brings task `chat_id` into its project, holding its worktree meanwhile. `doing` is told
    /// each step, and `left` says whether the task was taken out of the queue.
    ///
    /// # Errors
    ///
    /// Returns an error when the task has no worktree, the project isn't on the branch the task
    /// started from or has changes in the way, or git or the check command can't run.
    pub(crate) fn merge_queued(
        &self,
        chat_id: &str,
        doing: &dyn Fn(Doing),
        left: &dyn Fn() -> bool,
    ) -> Result<Queued, Error> {
        let worktree = self
            .chat_worktree(chat_id)
            .ok_or("This task doesn't have a worktree")?;
        let Ok(_step) = self.begin_step(chat_id, "") else {
            return Ok(Queued::Later);
        };
        // A message to an idle agent wouldn't see the hold; the next one starts a new agent.
        for id in self.sharing(chat_id) {
            self.runner.retire_idle(&id);
        }
        doing(Doing::Updating);
        let chat = self.store.chat(chat_id).ok_or(NOT_FOUND)?;
        let top = self.verify(chat_id, &worktree)?;
        let into = on_base(&top, &worktree)?;
        if in_progress(&worktree.top) {
            return Err(
                "Finish or abort the merge, rebase or cherry-pick in progress in the task's worktree first"
                    .into(),
            );
        }
        let committed = Self::commit_worktree(&worktree, &chat.title)?;
        self.record_step_commit(&worktree.root, chat_id, committed.as_deref());
        let ready = match bring_in(&top, &worktree, into)? {
            Ok(ready) => ready,
            Err(conflict) => return Ok(conflict),
        };
        if contains(&top, &ready.head, &ready.commit) {
            return Ok(Queued::Merged(ready.into));
        }
        if left() {
            return Ok(Queued::Left);
        }
        // What the project runs is the project's to say, not the task's.
        let project = self.project_root(chat.project_id.as_deref().ok_or(NOT_FOUND)?)?;
        if let Some(check) = checks::command_at(&project) {
            doing(Doing::Checking);
            let env = self.worktree_env(&worktree.root);
            let outcome =
                checks::run_until(&worktree.root, &check.line, CHECK_LIMIT, env, &|| left())?;
            if left() {
                return Ok(Queued::Left);
            }
            if outcome.timed_out {
                return Err(format!(
                    "{} was still running after {} minutes, so it was stopped and nothing was merged",
                    check.line,
                    CHECK_LIMIT.as_secs() / 60
                )
                .into());
            }
            if !outcome.passed {
                return Ok(Queued::Failing {
                    commit: ready.commit,
                    command: check.line,
                    output: outcome.output,
                });
            }
        }
        doing(Doing::Merging);
        let message = format!("Merge {}", chat.title);
        let Some(merged) = land(&top, &worktree, &ready, &message)? else {
            return Ok(Queued::Later);
        };
        self.record_step_commit(&top, chat_id, Some(&merged));
        Ok(Queued::Merged(ready.into))
    }
}

/// The branch the project at `top` is on, when it is the one `worktree` goes back into.
fn on_base(top: &str, worktree: &Worktree) -> Result<String, Error> {
    let into = git(top, &["symbolic-ref", "-q", "--short", "HEAD"])
        .ok()
        .ok_or("The project is on a detached HEAD. Check out the branch to merge into first")?
        .trim()
        .to_owned();
    match &worktree.base {
        Some(base) if *base != into => Err(format!(
            "The project is on {into}, but this task started from {base}. Check out {base} to merge into it"
        )
        .into()),
        _ => Ok(into),
    }
}

/// Whether commit `commit` is in `head` already.
fn contains(top: &str, head: &str, commit: &str) -> bool {
    git(top, &["merge-base", "--is-ancestor", commit, head]).is_ok()
}

/// Merges the project's branch `into`, checked out at `top`, into `worktree`'s. A merge that
/// conflicts is undone, and what it conflicts in returned as the inner error.
fn bring_in(top: &str, worktree: &Worktree, into: String) -> Result<Result<Ready, Queued>, Error> {
    let head = git(top, &["rev-parse", "HEAD"])?.trim().to_owned();
    let message = format!("Merge {into} into {}", worktree.branch);
    let mut args = identity(&worktree.top);
    args.extend(["merge", "--no-edit", "--no-verify", "-m", &message, &head]);
    if let Err(e) = in_worktree(worktree, &args) {
        if in_worktree(worktree, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_err() {
            return Err(e);
        }
        let files = in_worktree(worktree, &["diff", "--name-only", "--diff-filter=U"])?;
        in_worktree(worktree, &["merge", "--abort"])?;
        let files = files.lines().filter(|l| !l.is_empty());
        let commit = in_worktree(worktree, &["rev-parse", "HEAD"])?;
        return Ok(Err(Queued::Conflict {
            commit: commit.trim().to_owned(),
            from: into,
            files: files.map(str::to_owned).collect(),
        }));
    }
    let commit = in_worktree(worktree, &["rev-parse", "HEAD"])?;
    Ok(Ok(Ready {
        into,
        head,
        commit: commit.trim().to_owned(),
    }))
}

/// Merges the commit that was checked, and nothing made since, into the project at `top`, and
/// returns the merge. None when the project's branch isn't where it was brought in from.
fn land(
    top: &str,
    worktree: &Worktree,
    ready: &Ready,
    message: &str,
) -> Result<Option<String>, Error> {
    let _merging = merge_lock(top, || {})?;
    if in_progress(top) {
        return Err(
            "Finish or abort the merge, rebase or cherry-pick in progress in the project first"
                .into(),
        );
    }
    if on_base(top, worktree)? != ready.into
        || git(top, &["rev-parse", "HEAD"])?.trim() != ready.head
    {
        return Ok(None);
    }
    let mut args = identity(top);
    args.extend([
        "merge",
        "--no-ff",
        "--no-edit",
        "--no-verify",
        "-m",
        message,
    ]);
    args.push(&ready.commit);
    // It has all of the branch, so this can't conflict; git refuses it, changing nothing, when the
    // person's own changes are in the way.
    git(top, &args)?;
    Ok(Some(git(top, &["rev-parse", "HEAD"])?.trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::core::system::new_id;

    /// A project with two tasks' worktrees, gone when it is dropped.
    struct Project(PathBuf);

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Project {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("patchwork-queue-{}", new_id()));
            std::fs::create_dir_all(dir.join("main")).expect("a folder");
            let made = Self(dir);
            let top = made.top();
            git(&top, &["init", "-q", "-b", "main"]).expect("a repository");
            git(&top, &["config", "user.email", "test@localhost"]).expect("an address");
            git(&top, &["config", "user.name", "Test"]).expect("a name");
            git(&top, &["config", "core.autocrlf", "false"]).expect("plain line ends");
            made.write(Path::new(&top), "a.txt", "start\n");
            git(&top, &["add", "-A"]).expect("added");
            git(&top, &["commit", "-q", "-m", "start"]).expect("committed");
            made
        }

        fn top(&self) -> String {
            self.0.join("main").to_string_lossy().into_owned()
        }

        fn task(&self, name: &str) -> Worktree {
            let top = self.0.join(name).to_string_lossy().into_owned();
            let branch = format!("patchwork/{name}");
            git(&self.top(), &["worktree", "add", "-q", "-b", &branch, &top]).expect("a worktree");
            Worktree {
                root: top.clone(),
                top,
                branch,
                base: Some("main".into()),
                parked: false,
            }
        }

        fn write(&self, dir: &Path, name: &str, text: &str) {
            std::fs::write(self.0.join(dir).join(name), text).expect("written");
        }

        /// Has `task` write `text` in `name` and commit it.
        fn work(&self, task: &Worktree, name: &str, text: &str) {
            self.write(Path::new(&task.top), name, text);
            Core::commit_worktree(task, "work").expect("committed");
        }

        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join("main").join(name)).expect("in the project")
        }

        fn bring(&self, task: &Worktree) -> Result<Ready, Queued> {
            let into = on_base(&self.top(), task).expect("on its branch");
            bring_in(&self.top(), task, into).expect("git runs")
        }

        fn land(&self, task: &Worktree, ready: &Ready) -> Option<String> {
            land(&self.top(), task, ready, "Merge work").expect("git merges")
        }
    }

    #[test]
    fn of_two_that_conflict_one_merges_and_the_other_returns() {
        let project = Project::new();
        let (one, two) = (project.task("one"), project.task("two"));
        project.work(&one, "a.txt", "one\n");
        project.work(&two, "a.txt", "two\n");
        let ready = project.bring(&one).expect("no conflict");
        project.land(&one, &ready).expect("merged");
        assert_eq!(project.read("a.txt"), "one\n");
        let commit = git(&two.top, &["rev-parse", "HEAD"]).expect("a commit");
        let conflict = project.bring(&two).expect_err("a conflict");
        assert_eq!(
            conflict,
            Queued::Conflict {
                commit: commit.trim().into(),
                from: "main".into(),
                files: vec!["a.txt".into()]
            }
        );
        // It is as its agent left it, to resolve there.
        let left = std::fs::read_to_string(Path::new(&two.top).join("a.txt")).expect("there");
        assert_eq!(left, "two\n");
        assert!(!in_progress(&two.top));
        // Resolved, it goes in on its next turn.
        in_worktree(&two, &["merge", "-q", "--no-edit", "-X", "ours", "main"]).expect("resolved");
        let ready = project.bring(&two).expect("resolved");
        project.land(&two, &ready).expect("merged");
        assert_eq!(project.read("a.txt"), "two\n");
    }

    #[test]
    fn only_what_was_checked_is_merged() {
        let project = Project::new();
        let (one, two) = (project.task("one"), project.task("two"));
        project.work(&one, "b.txt", "checked\n");
        project.work(&two, "c.txt", "two\n");
        let first = project.bring(&one).expect("no conflict");
        let second = project.bring(&two).expect("no conflict");
        // Written after the checks began.
        project.work(&one, "b.txt", "not checked\n");
        project.land(&one, &first).expect("merged");
        assert_eq!(project.read("b.txt"), "checked\n");
        // The branch it was checked with has moved on, so it has to be checked again.
        assert_eq!(project.land(&two, &second), None);
        let second = project.bring(&two).expect("no conflict");
        project.land(&two, &second).expect("merged");
        assert_eq!(project.read("c.txt"), "two\n");
    }

    #[test]
    fn the_persons_own_changes_stay() {
        let project = Project::new();
        let task = project.task("one");
        project.work(&task, "a.txt", "one\n");
        let ready = project.bring(&task).expect("no conflict");
        project.write(Path::new("main"), "a.txt", "mine\n");
        land(&project.top(), &task, &ready, "Merge work").expect_err("changes in the way");
        assert_eq!(project.read("a.txt"), "mine\n");
        assert!(!in_progress(&project.top()));
    }

    #[test]
    fn a_project_on_another_branch_is_left_alone() {
        let project = Project::new();
        let task = project.task("one");
        project.work(&task, "a.txt", "one\n");
        git(&project.top(), &["checkout", "-q", "-b", "other"]).expect("switched");
        on_base(&project.top(), &task).expect_err("not the branch it started from");
        assert_eq!(project.read("a.txt"), "start\n");
    }

    #[test]
    fn a_task_with_nothing_new_is_in_the_branch_already() {
        let project = Project::new();
        let task = project.task("one");
        let ready = project.bring(&task).expect("no conflict");
        assert!(contains(&project.top(), &ready.head, &ready.commit));
        project.work(&task, "a.txt", "one\n");
        let ready = project.bring(&task).expect("no conflict");
        assert!(!contains(&project.top(), &ready.head, &ready.commit));
    }
}
