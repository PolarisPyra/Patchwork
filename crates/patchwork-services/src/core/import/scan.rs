//! Finding the conversations other apps saved, and importing the ones asked for.

use crate::core::Core;
use crate::core::Error;
use std::collections::HashSet;
use std::path::Path;

use super::sessions::{KnownSessions, ScanMode, sessions_with_mode};
use crate::core::import::ilog;
use crate::core::import::{ImportScan, ImportSource};
use crate::core::{import, projects};

/// What a scan of one source found.
struct Scan {
    /// Sessions that are the user's own, imported or not.
    found: u32,
    /// Sub-agent runs, which are never imported.
    subagents: u32,
    /// Sessions not yet in Patchwork.
    new: Vec<import::Session>,
}

impl Core {
    /// Sessions `source` saved on disk that can be imported: ones whose folder
    /// still exists, that Patchwork did not run as a chat, and that are not already
    /// chats: an agent session or imported transcript in `known`.
    fn importable(&self, source: ImportSource, known: &KnownSessions, count_only: bool) -> Scan {
        let default_agent = self.store.settings().default_agent();
        let mode = if count_only {
            ScanMode::CountOnly {
                chats_dir: &self.chats_dir,
            }
        } else {
            ScanMode::NewOnly {
                chats_dir: &self.chats_dir,
                known,
            }
        };
        let all = sessions_with_mode(source, default_agent, &mode);
        let subagents = all.iter().filter(|s| s.subagent).count() as u32;
        // Patchwork's own chats are not the user's imports, so they are not counted.
        let all: Vec<_> = all
            .into_iter()
            .filter(|s| {
                if s.subagent {
                    ilog!("{source:?}: skipped {}: sub-agent run", s.session_id);
                    return false;
                }
                if Path::new(&s.cwd).starts_with(&self.chats_dir) {
                    ilog!("{source:?}: skipped {}: a Patchwork chat", s.session_id);
                    return false;
                }
                true
            })
            .collect();
        let found = all.len() as u32;
        let new: Vec<_> = all
            .into_iter()
            .filter(|s| {
                let already = known.contains(s.agent, &s.session_id, s.imported);
                if already {
                    ilog!("{source:?}: skipped {}: already in Patchwork", s.session_id);
                }
                !already
            })
            .collect();
        ilog!(
            "{source:?}: {found} found, {} new, {subagents} sub-agent runs",
            new.len()
        );
        Scan {
            found,
            subagents,
            new,
        }
    }

    /// The sources Patchwork offers to import from: each connected agent's own files, then
    /// OpenCode's.
    pub(crate) fn import_sources(&self) -> Vec<ImportSource> {
        ImportSource::offered(&self.store.settings().agents)
    }

    /// The conversations those sources saved that Patchwork neither ran nor imported, each once.
    pub(crate) fn outside_sessions(&self) -> Vec<import::Session> {
        let known =
            KnownSessions::from_store(self.store.session_keys(), self.store.imported_sources());
        let mut seen = HashSet::new();
        self.import_sources()
            .into_iter()
            .flat_map(|source| self.importable(source, &known, false).new)
            .filter(|s| seen.insert((s.agent, s.session_id.clone())))
            .collect()
    }

    pub fn scan_imports(&self, source: ImportSource) -> ImportScan {
        ilog!("{source:?}: scan started");
        let known =
            KnownSessions::from_store(self.store.session_keys(), self.store.imported_sources());
        let Scan {
            found,
            subagents,
            new,
        } = self.importable(source, &known, true);
        ImportScan {
            kind: source,
            found,
            new: new.len() as u32,
            subagents,
        }
    }

    /// Imports new sessions as chats in the project for their folder, adding
    /// the project if needed. A conversation found by more than one source (a
    /// T3 Code chat is also in the agent's own files) is imported once.
    /// Returns how many chats were added. A session whose folder cannot be added as a project
    /// is left out.
    ///
    /// # Errors
    ///
    /// Returns an error when the imported chats cannot be saved.
    pub fn import_chats(&self, sources: &[ImportSource]) -> Result<u32, Error> {
        ilog!("import started: {sources:?}");
        let mut known =
            KnownSessions::from_store(self.store.session_keys(), self.store.imported_sources());
        let mut chats = Vec::new();
        for &source in sources {
            for session in self.importable(source, &known, false).new {
                if !known.insert(session.agent, session.session_id.clone(), session.imported) {
                    ilog!(
                        "{source:?}: skipped {}: imported from another source",
                        session.session_id
                    );
                    continue;
                }
                let project_id = if import::is_chat_folder(Path::new(&session.cwd)) {
                    ilog!(
                        "{source:?}: importing {} as a chat ({})",
                        session.session_id,
                        session.cwd
                    );
                    None
                } else {
                    ilog!(
                        "{source:?}: importing {} into project {}",
                        session.session_id,
                        session.cwd
                    );
                    // A folder that cannot be a project costs its own sessions, not the rest.
                    match projects::make_project(&session.cwd)
                        .and_then(|p| self.register_project(p, false))
                    {
                        Ok(project) => Some(project.id),
                        Err(e) => {
                            ilog!("{source:?}: couldn't add project {}: {e}", session.cwd);
                            continue;
                        }
                    }
                };
                chats.push(import::to_chat(session, project_id));
            }
        }
        let count = chats.len() as u32;
        self.store
            .insert_chats(chats)
            .inspect_err(|e| ilog!("import failed saving threads: {e}"))?;
        ilog!("import finished: {count} threads added");
        Ok(count)
    }
}
