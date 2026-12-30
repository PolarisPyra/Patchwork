//! Files the open chat and the file panel show from outside any project, followed so their
//! content, size and previews stay current.

use std::path::{Path, PathBuf};

use patchwork_client::GitModel;
use gpui::prelude::*;
use patchwork_services::core::projects::watch::FilesWatcher;
use patchwork_services::platform::ssh::is_remote;

use crate::window::Workspace;

/// The files outside the project being watched, and their watch while it runs.
#[derive(Default)]
pub(crate) struct OutsideWatch {
    files: Vec<String>,
    _watcher: Option<FilesWatcher>,
}

impl Workspace {
    /// Watches the files outside the project that the open chat's replies changed and the file
    /// panel shows, starting again only when they differ from the ones already watched.
    pub(crate) fn watch_outside(&mut self, cx: &mut Context<Self>) {
        let root = self
            .chat_folder()
            .or_else(|| self.project(cx).map(|p| p.path.clone()));
        let mut files: Vec<String> = Vec::new();
        if let (Some(chat), Some(root)) = (&self.chat, root.as_deref())
            && !is_remote(root)
        {
            files.extend(
                chat.messages
                    .iter()
                    .flat_map(|m| m.files.iter())
                    .filter(|f| outside(f, root))
                    .cloned(),
            );
        }
        if let Some(canvas) = &self.canvas {
            let canvas = canvas.read(cx);
            if canvas.outside()
                && let Some(path) = &canvas.path
            {
                files.push(path.clone());
            }
        }
        files.sort();
        files.dedup();
        if self.outside_watch.files == files {
            return;
        }
        let watcher = if files.is_empty() {
            None
        } else {
            let events = self.outside_events.clone();
            FilesWatcher::start(&files, move |paths| {
                let _ = events.unbounded_send(paths);
            })
            .inspect_err(|e| log::warn!("couldn't watch files outside the project: {e}"))
            .ok()
        };
        self.outside_watch = OutsideWatch {
            files,
            _watcher: watcher,
        };
    }

    /// Shows the files outside the project again once they change: their previews, the reply
    /// cards that list them and the file panel.
    pub(crate) fn on_outside_changed(&mut self, paths: &[String], cx: &mut Context<Self>) {
        for path in paths {
            gpui::ImageSource::from(PathBuf::from(path)).remove_asset(cx);
        }
        GitModel::update(cx, |git, _| {
            git.invalidate_paths(paths.iter().map(String::as_str), paths.is_empty());
        });
        if let Some(canvas) = &self.canvas {
            canvas.update(cx, |c, cx| c.on_paths(paths, cx));
        }
        cx.notify();
    }
}

fn outside(file: &str, root: &str) -> bool {
    let path = Path::new(file);
    path.is_absolute() && !path.starts_with(root)
}
