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

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use crate::core::system::{Locked, ssh};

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

    fn meets(&self, other: &Self) -> bool {
        let touch = match (self, other) {
            (Self::File(a), Self::File(b)) => a == b,
            (Self::File(file), Self::Folder(folder)) | (Self::Folder(folder), Self::File(file)) => {
                file.starts_with(folder)
            }
            (Self::Folder(a), Self::Folder(b)) => a.starts_with(b) || b.starts_with(a),
        };
        if !touch {
            return false;
        }
        let a_remote = self.path().to_str().and_then(ssh::split);
        let b_remote = other.path().to_str().and_then(ssh::split);
        match (a_remote, b_remote) {
            (Some(a), Some(b)) => a.host == b.host,
            (None, None) => {
                crate::core::worktree::top_of(self.path())
                    == crate::core::worktree::top_of(other.path())
            }
            _ => false,
        }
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

pub(crate) fn place(root: &Path, named: &str) -> PathBuf {
    let target = if let Some(remote) = ssh::split(named) {
        Some((remote.host, PathBuf::from(remote.path)))
    } else if let Some(loc) = root.to_str().and_then(ssh::split) {
        let joined = if named.is_empty() {
            PathBuf::from(loc.path)
        } else if named.starts_with('/') || ssh::has_drive(named) {
            PathBuf::from(named)
        } else {
            Path::new(loc.path).join(named)
        };
        Some((loc.host, joined))
    } else {
        None
    };
    if let Some((host, joined)) = target {
        let mut folded = PathBuf::new();
        for part in joined.components() {
            match part {
                Component::ParentDir => {
                    folded.pop();
                }
                Component::CurDir => {}
                other => folded.push(other),
            }
        }
        let text = folded.to_string_lossy().replace('\\', "/");
        return PathBuf::from(ssh::root(host, &text));
    }
    let full = root.join(named);
    let mut rest = Vec::new();
    let mut at = full.as_path();
    let found = loop {
        if let Ok(found) = std::fs::canonicalize(at) {
            break found;
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
            break at.to_path_buf();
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
