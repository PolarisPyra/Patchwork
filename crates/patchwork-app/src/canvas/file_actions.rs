//! What the canvas's buttons do: stage, reject, open in the editor, copy, download, and review.

use gpui::{PromptLevel, Window, prelude::*};
use patchwork_client::local::core::source_control::HunkAction;
use patchwork_ui::text::base_name;
use super::diff::{Review, review_message};
use super::open_file::Canvas;
use crate::canvas::host::CanvasEvent;

impl Canvas {
    /// Runs a git action on the file, then refreshes git's state and the panel.
    pub(super) fn run_action(
        &mut self,
        action: impl FnOnce(&str) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.action_error = None;
        let root = self.root.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || action(&root),
            move |this, done, cx| {
                this.busy = false;
                if let Err(e) = done {
                    this.action_error = Some(e);
                }
                cx.emit(CanvasEvent::GitChanged);
                this.load(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn stage_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.run_action(
            move |root| {
                patchwork_client::local::core::source_control::accept_file(root, &path)
                    .map_err(|e| e.to_string())
            },
            cx,
        );
    }

    pub(super) fn reject(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard",
            Some(&format!("Discard changes to {}?", base_name(&path))),
            &["Discard", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.run_action(
                    move |root| {
                        patchwork_client::local::core::source_control::revert_file(root, &path)
                            .map_err(|e| e.to_string())
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    /// Stages, unstages, or discards one change, asking before a discard.
    pub(super) fn act_on_hunk(
        &mut self,
        hunk: String,
        action: HunkAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let turn = self.turn(cx);
        let run = move |this: &mut Self, cx: &mut Context<Self>| {
            this.run_action(
                move |root| {
                    patchwork_client::local::core::source_control::apply_hunk(
                        root,
                        &path,
                        turn.as_ref(),
                        &hunk,
                        action,
                    )
                    .map_err(|e| e.to_string())
                },
                cx,
            );
        };
        if !matches!(action, HunkAction::Discard) {
            return run(self, cx);
        }
        let name = self.path.as_deref().map(base_name).unwrap_or_default();
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard",
            Some(&format!("Discard this change to {name}?")),
            &["Discard", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, run);
            }
        })
        .detach();
    }

    pub(super) fn open_in_editor(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.action_error = None;
        let root = self.root.clone();
        let task = cx.background_spawn(async move {
            patchwork_services::platform::open_in_editor(&root, &path, None)
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.action_error = Some(e.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Saves a copy of the file where the user picks, then drops the download icon's arrow.
    pub(super) fn download(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.action_error = None;
        let from = std::path::PathBuf::from(&self.root).join(&path);
        let name = base_name(&path).to_owned();
        let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) else {
            self.action_error = Some("Couldn't find a folder to save to".to_owned());
            cx.notify();
            return;
        };
        let picked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let saved = match picked.await {
                Ok(Ok(Some(to))) => cx
                    .background_spawn(async move { std::fs::copy(&from, to).map(|_| ()) })
                    .await
                    .map_err(|e| e.to_string()),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(e)) => Err(e.to_string()),
            };
            let _ = this.update(cx, |this, cx| {
                match saved {
                    Ok(()) => this.downloaded = Some(std::time::Instant::now()),
                    Err(e) => this.action_error = Some(format!("Couldn't download {name}. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Scrolls to the next or previous change.
    pub(super) fn jump_to_change(&mut self, step: isize, cx: &mut Context<Self>) {
        self.diff_state.update(cx, |s, cx| {
            if step > 0 {
                s.next_change(cx);
            } else {
                s.previous_change(cx);
            }
        });
    }

    pub(super) fn send_review(&mut self, cx: &mut Context<Self>) {
        let notes = cx
            .try_global::<Review>()
            .map(|r| r.notes(&self.project_id).to_vec())
            .unwrap_or_default();
        if notes.is_empty() {
            return;
        }
        let text = review_message(&notes);
        cx.default_global::<Review>().clear(&self.project_id);
        let project = self.project_id.clone();
        cx.emit(CanvasEvent::Review { project, text });
        cx.notify();
    }
}
