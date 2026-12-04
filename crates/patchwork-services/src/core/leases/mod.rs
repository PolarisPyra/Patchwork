//! Who is writing where, so that two chats working in one folder don't overwrite each other.
//!
//! A chat takes a lease as its permission hook lets a call run: on the file an edit names, or on
//! its whole folder for a command, which can write anything. A call that meets another chat's
//! lease is refused. A lease lasts as long as the reply it was taken in, so one that was stopped
//! or crashed holds nothing.
//!
//! Tasks with a worktree each share no folder and never meet. Leases cover the calls that ask the
//! hook, and nothing a program left running writes later.

mod command;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::core::system::Locked;

pub(crate) use command::only_reads;

/// What a lease keeps other chats from writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Claim {
    File(PathBuf),
    /// The folder and everything in it.
    Folder(PathBuf),
}

impl Claim {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::File(path) | Self::Folder(path) => path,
        }
    }

    /// Whether the two can't be held by different chats at once.
    fn meets(&self, other: &Self) -> bool {
        let touch = match (self, other) {
            (Self::File(a), Self::File(b)) => a == b,
            (Self::File(file), Self::Folder(folder)) | (Self::Folder(folder), Self::File(file)) => {
                file.starts_with(folder)
            }
            (Self::Folder(a), Self::Folder(b)) => a.starts_with(b) || b.starts_with(a),
        };
        // A worktree is inside its project's folder, and apart from it.
        touch
            && crate::core::worktree::top_of(self.path())
                == crate::core::worktree::top_of(other.path())
    }
}

/// The chat that holds a lease, and the reply it was taken in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Holder {
    pub chat_id: String,
    pub reply_id: String,
}

/// The leases held now.
#[derive(Debug, Default)]
pub(crate) struct Leases(Mutex<Vec<(Holder, Claim)>>);

impl Leases {
    /// Takes `claims` for `holder`, all of them or none, or returns the first lease of another
    /// chat that is in the way. `live` says whether a holder is still in its reply.
    pub(crate) fn take(
        &self,
        holder: &Holder,
        claims: Vec<Claim>,
        live: impl Fn(&Holder) -> bool,
    ) -> Result<(), (Holder, Claim)> {
        let mut held = self.0.locked();
        held.retain(|(by, _)| live(by));
        let in_the_way = held
            .iter()
            .find(|(by, lease)| {
                by.chat_id != holder.chat_id && claims.iter().any(|claim| claim.meets(lease))
            })
            .cloned();
        if let Some(found) = in_the_way {
            return Err(found);
        }
        for claim in claims {
            let lease = (holder.clone(), claim);
            if !held.contains(&lease) {
                held.push(lease);
            }
        }
        Ok(())
    }
}

/// The one name of the file or folder `named`, as a call in `root` writes it: links followed as far
/// as it exists, and in one case on Windows, where names differ only by case for the eye.
pub(crate) fn place(root: &Path, named: &str) -> PathBuf {
    let full = root.join(named);
    let mut rest = Vec::new();
    let mut at = full.as_path();
    let found = loop {
        if let Ok(found) = std::fs::canonicalize(at) {
            break found;
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
            break full.clone();
        };
        rest.push(name.to_owned());
        at = parent;
    };
    let path = rest.iter().rev().fold(found, |path, name| path.join(name));
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holder(chat: &str) -> Holder {
        Holder {
            chat_id: chat.into(),
            reply_id: format!("{chat}-reply"),
        }
    }

    fn file(path: &str) -> Vec<Claim> {
        vec![Claim::File(PathBuf::from(path))]
    }

    fn folder(path: &str) -> Vec<Claim> {
        vec![Claim::Folder(PathBuf::from(path))]
    }

    #[test]
    fn one_chat_writes_a_file_at_a_time() {
        let leases = Leases::default();
        leases
            .take(&holder("a"), file("/p/x.rs"), |_| true)
            .expect("a free file");
        leases
            .take(&holder("a"), file("/p/x.rs"), |_| true)
            .expect("its own file again");
        leases
            .take(&holder("b"), file("/p/y.rs"), |_| true)
            .expect("another file");
        let (by, _) = leases
            .take(&holder("b"), file("/p/x.rs"), |_| true)
            .expect_err("a file another chat is writing");
        assert_eq!(by.chat_id, "a");
    }

    #[test]
    fn a_command_needs_the_whole_folder() {
        let leases = Leases::default();
        leases
            .take(&holder("a"), file("/p/src/x.rs"), |_| true)
            .expect("a free file");
        leases
            .take(&holder("b"), folder("/p"), |_| true)
            .expect_err("a folder another chat is writing in");
        leases
            .take(&holder("a"), folder("/p"), |_| true)
            .expect("only its own files are in it");
        leases
            .take(&holder("b"), file("/p/new.rs"), |_| true)
            .expect_err("a file in another chat's folder");
        leases
            .take(&holder("b"), folder("/other"), |_| true)
            .expect("another folder");
    }

    #[test]
    fn a_refused_call_takes_nothing() {
        let leases = Leases::default();
        leases
            .take(&holder("a"), file("/p/x.rs"), |_| true)
            .expect("a free file");
        let both = [file("/p/y.rs"), file("/p/x.rs")].concat();
        leases
            .take(&holder("b"), both, |_| true)
            .expect_err("one of the two is held");
        leases
            .take(&holder("c"), file("/p/y.rs"), |_| true)
            .expect("the other was not taken");
    }

    #[test]
    fn a_reply_that_ended_holds_nothing() {
        let leases = Leases::default();
        leases
            .take(&holder("a"), folder("/p"), |_| true)
            .expect("a free folder");
        leases
            .take(&holder("b"), file("/p/x.rs"), |by| by.chat_id != "a")
            .expect("its holder is gone");
    }

    #[test]
    fn a_worktree_is_apart_from_its_project() {
        let leases = Leases::default();
        let worktree = crate::core::worktree::home("/p").join("task-1");
        let inside = vec![Claim::File(worktree.join("x.rs"))];
        leases
            .take(&holder("a"), inside, |_| true)
            .expect("a free file");
        leases
            .take(&holder("b"), folder("/p"), |_| true)
            .expect("the project's own folder");
        leases
            .take(&holder("c"), vec![Claim::Folder(worktree)], |_| true)
            .expect_err("the same worktree");
    }

    #[test]
    fn a_file_has_one_name_before_and_after_it_is_made() {
        let root = std::env::temp_dir().join(format!("pw-place-{}", crate::core::system::new_id()));
        std::fs::create_dir_all(&root).expect("a scratch folder");
        let before = place(&root, "sub/new.rs");
        std::fs::create_dir_all(root.join("sub")).expect("made");
        std::fs::write(root.join("sub").join("new.rs"), "").expect("made");
        assert_eq!(place(&root, "sub/new.rs"), before);
        let full = root.join("sub").join("new.rs");
        assert_eq!(place(&root, &full.to_string_lossy()), before);
        let _ = std::fs::remove_dir_all(&root);
    }
}
