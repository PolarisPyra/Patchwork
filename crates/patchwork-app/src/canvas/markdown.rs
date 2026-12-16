//! The canvas's Markdown tab: a Markdown file's source in an editor, saved back to the file.

// Rust guideline compliant 2026-10-09

use gpui::component::input::{Editor, EditorState, InputEvent};
use gpui::{AnyElement, Entity, SharedString, Window, prelude::*, relative};

use super::open_file::Canvas;

/// The extensions of the files the Markdown tab edits.
const MARKDOWN_EXTENSIONS: [&str; 3] = ["md", "markdown", "mdx"];

/// Whether `path` names a Markdown file, by its extension.
#[must_use]
pub(super) fn is_markdown(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            MARKDOWN_EXTENSIONS
                .iter()
                .any(|m| e.eq_ignore_ascii_case(m))
        })
}

/// The Markdown tab's editor and what it was last read from or saved to.
pub(super) struct MarkdownEditor {
    pub(super) state: Entity<EditorState>,
    /// The file's text as last read from disk or written to it.
    disk: SharedString,
    /// The editor's text when it last matched the file, so a change since is unsaved.
    saved: SharedString,
    /// Redraws the canvas as the text changes, so Save follows it.
    _changes: gpui::Subscription,
}

impl Canvas {
    /// Whether the open file is Markdown.
    pub(super) fn is_markdown(&self) -> bool {
        self.path.as_deref().is_some_and(is_markdown)
    }

    /// Whether the Markdown tab holds changes the file does not have yet.
    pub(super) fn markdown_unsaved(&self, cx: &gpui::App) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|m| m.state.read(cx).value() != m.saved)
    }

    /// The file's source in an editor that selects, copies, pastes and undoes like any text
    /// editor. A change on disk replaces the text while there is nothing unsaved in it.
    pub(super) fn markdown_view(
        &mut self,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let remote = patchwork_services::platform::ssh::is_remote(&self.root);
        match &mut self.markdown {
            Some(editor) if editor.disk != text => {
                if editor.state.read(cx).value() == editor.saved {
                    editor
                        .state
                        .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
                    editor.saved = editor.state.read(cx).value();
                }
                editor.disk = text;
            }
            Some(_) => {}
            None => {
                let state = cx.new(|cx| {
                    EditorState::new(window, cx)
                        .language("markdown")
                        .line_number(false)
                        .soft_wrap(true)
                        .searchable(true)
                        .default_value(text.clone())
                });
                let changes = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                });
                let saved = state.read(cx).value();
                self.markdown = Some(MarkdownEditor {
                    state,
                    disk: text,
                    saved,
                    _changes: changes,
                });
            }
        }
        let Some(editor) = &self.markdown else {
            return gpui::Empty.into_any_element();
        };
        Editor::new(&editor.state)
            .appearance(false)
            .readonly(remote)
            .aria_label("Markdown source")
            .h(relative(1.))
            .into_any_element()
    }

    /// Writes the Markdown tab's text over the file, off the main thread.
    pub(super) fn save_markdown(&mut self, cx: &mut Context<Self>) {
        let (Some(path), Some(editor)) = (self.path.clone(), &self.markdown) else {
            return;
        };
        let text = editor.state.read(cx).value();
        if text == editor.saved {
            return;
        }
        let root = self.root.clone();
        let written = text.clone();
        let task = cx.background_spawn(async move {
            patchwork_client::local::core::projects::write_file(&root, &path, &written)
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(editor) = &mut this.markdown {
                            // The reload the write sets off then finds the text it already has.
                            editor.disk = text.clone();
                            editor.saved = text;
                        }
                        this.action_error = None;
                    }
                    Err(e) => this.action_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::is_markdown;

    #[test]
    fn markdown_by_extension() {
        assert!(is_markdown("docs/Guide.md"));
        assert!(is_markdown("/tmp/NOTES.MARKDOWN"));
        assert!(is_markdown("page.mdx"));
        assert!(!is_markdown("src/main.rs"));
        assert!(!is_markdown("README"));
    }
}
