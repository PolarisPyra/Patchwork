//! The canvas's state: the open file, its tabs, and what is loaded for it.

use gpui::{
    Entity, FocusHandle, ScrollHandle, SharedString, Subscription, UniformListScrollHandle, Window,
    prelude::*,
};
use patchwork_domain::chats::{Message, TurnTrees};
use patchwork_client::local::core::projects::{FileMedia, PreviewKind};
use gpui::component::input::{InputEvent, InputState, TextareaState};
use patchwork_ui::text::{highlight::MAX_HIGHLIGHT_LINES, highlight::Run, highlight::highlight_file};
use crate::canvas::host::{CanvasEvent, CanvasHost};
use super::diff;
use std::rc::Rc;

/// How many characters wide a conflict's first line is with its buttons, about.
const CONFLICT_ROW_CHARS: usize = 90;

/// What the canvas shows of its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasTab {
    /// A Markdown file's source, to edit and save.
    Markdown,
    Code,
    Diff,
    History,
    Image,
    Video,
    Pdf,
    /// The chat's browser, live.
    Browser,
}

/// A load's result: the value, or the error it hit.
pub(super) type Loaded<T> = Option<Result<T, String>>;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about what the panel shows"
)]
pub struct Canvas {
    pub(super) host: Rc<dyn CanvasHost>,
    pub project_id: String,
    pub(super) root: String,
    pub path: Option<String>,
    /// The reply it was opened from, as it was then; the open chat's copy wins while it has one.
    pub(super) message: Option<Message>,
    pub(super) tab: CanvasTab,
    pub(super) file: Loaded<SharedString>,
    /// Byte ends in the original file, excluding each newline.
    pub(super) lines: Vec<usize>,
    pub(super) runs: Vec<Vec<Run>>,
    pub(super) widest: Option<usize>,
    pub(super) diff: Loaded<SharedString>,
    pub(super) staged: Vec<bool>,
    /// Which part of the file's change the diff shows, for a file staged in part.
    pub side: patchwork_client::local::core::source_control::DiffSide,
    /// The commit the diff starts from in place of the last one: a task's branch shown against
    /// where it left the branch it goes back into. Such a diff is read, not staged.
    pub since: Option<String>,
    pub(super) media: Option<FileMedia>,
    /// A PDF's pages as images, once drawn.
    pub(super) pdf: Loaded<Vec<std::path::PathBuf>>,
    /// The conflicts git left in the file, and the one last stepped to.
    pub(super) conflicts: Vec<patchwork_client::local::core::source_control::Conflict>,
    pub(super) conflict_shown: Option<usize>,
    /// Whether the code shows who last changed each line, and those runs of lines once read.
    pub(super) blame_on: bool,
    pub(super) blame:
        Loaded<std::rc::Rc<Vec<patchwork_client::local::core::source_control::BlameRange>>>,
    /// The commits that changed the file, once its history was opened, and whether more follow.
    pub(super) history: Loaded<Vec<patchwork_client::local::core::source_control::FileRevision>>,
    pub(super) history_more: bool,
    /// The commit whose changes the diff shows, in place of the uncommitted ones.
    pub(super) revision: Option<patchwork_client::local::core::source_control::FileRevision>,
    pub(super) load_seq: usize,
    pub(super) busy: bool,
    pub(super) action_error: Option<String>,
    pub(super) was_streaming: bool,
    pub(super) body: ScrollHandle,
    pub(super) code_scroll: UniformListScrollHandle,
    /// The diff read into rows once it loads, for its changes' text and the notes' lines.
    pub(super) diff_rows: Option<std::rc::Rc<diff::Parsed>>,
    /// The same diff as gpui-kit's viewer shows it.
    pub(super) diff_state: Entity<gpui::component::diff::DiffState>,
    pub(super) draft: Option<diff::Draft>,
    pub(super) editing: Option<usize>,
    pub(super) note_input: Entity<TextareaState>,
    /// Ctrl+Enter in the note field, for as long as the canvas has the field.
    _note_events: Subscription,
    /// The placeholder the note field shows, so it is set only when it changes.
    pub(super) note_label: std::cell::RefCell<String>,
    /// The diff's find field; what it holds is marked in the diff.
    pub(super) diff_find: Entity<InputState>,
    /// Redraws the diff's marks as the find field changes.
    _find_events: Subscription,
    /// Whether the diff wraps its long lines rather than scrolling sideways.
    pub(super) diff_wrap: bool,
    /// Whether the diff marks the line under the pointer.
    pub(super) diff_hover: bool,
    pub(super) focus: FocusHandle,
    /// The Markdown tab's editor, once the tab was shown.
    pub(super) markdown: Option<super::markdown::MarkdownEditor>,
    /// When the file was last downloaded, to drop the download icon's arrow.
    pub(super) downloaded: Option<std::time::Instant>,
    /// The Browser tab's view, while the tab is shown; dropping it takes the page off the window.
    pub(super) browser: Option<Entity<super::browser::BrowserPane>>,
    /// The address the Browser tab goes to when it next opens.
    pub browser_url: Option<String>,
    /// Redraws the header as the Browser tab's page changes.
    pub(super) browser_events: Vec<Subscription>,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Canvas")
            .field("project_id", &self.project_id)
            .field("path", &self.path)
            .field("tab", &self.tab)
            .finish_non_exhaustive()
    }
}

impl Canvas {
    #[expect(
        clippy::too_many_arguments,
        reason = "each argument is a separate piece of what it draws"
    )]
    pub fn new(
        host: Rc<dyn CanvasHost>,
        project_id: String,
        root: String,
        path: Option<String>,
        message: Option<Message>,
        tab: CanvasTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note_input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12));
        // Enter makes a new line; Ctrl+Enter saves the note.
        let note_events = cx.subscribe_in(
            &note_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter {
                    secondary: true, ..
                } = event
                {
                    this.save_note(window, cx);
                }
            },
        );
        let diff_find = cx.new(|cx| InputState::new(window, cx).placeholder("Find in the diff"));
        let find_events = cx.subscribe(&diff_find, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        let was_streaming = message.as_ref().is_some_and(Message::is_streaming);
        let mut this = Self {
            host,
            project_id,
            root,
            path,
            message,
            tab,
            file: None,
            lines: Vec::new(),
            runs: Vec::new(),
            widest: None,
            diff: None,
            staged: Vec::new(),
            side: patchwork_client::local::core::source_control::DiffSide::All,
            since: None,
            media: None,
            conflicts: Vec::new(),
            conflict_shown: None,
            blame_on: false,
            blame: None,
            history: None,
            history_more: false,
            pdf: None,
            revision: None,
            load_seq: 0,
            busy: false,
            action_error: None,
            was_streaming,
            body: ScrollHandle::new(),
            code_scroll: UniformListScrollHandle::new(),
            diff_rows: None,
            diff_state: cx.new(|cx| {
                let mode = cx.default_global::<super::Layout>().0;
                gpui::component::diff::DiffState::new([], cx).with_mode(mode)
            }),
            draft: None,
            editing: None,
            note_input,
            _note_events: note_events,
            note_label: std::cell::RefCell::default(),
            diff_find,
            _find_events: find_events,
            diff_wrap: false,
            diff_hover: true,
            focus: cx.focus_handle(),
            markdown: None,
            downloaded: None,
            browser: None,
            browser_url: None,
            browser_events: Vec::new(),
        };
        // A Markdown file opens on its source to edit.
        if this.tab == CanvasTab::Code && this.is_markdown() {
            this.tab = CanvasTab::Markdown;
        }
        this.load(cx);
        this
    }

    pub(super) fn code_line(&self, i: usize) -> SharedString {
        let Some(Ok(text)) = &self.file else {
            return SharedString::default();
        };
        SharedString::new(display_line(indexed_line(text, &self.lines, i)))
    }

    pub(super) fn with_live_message<T>(
        &self,
        cx: &Context<Self>,
        read: impl FnOnce(&Message) -> T,
    ) -> Option<T> {
        let saved = self.message.as_ref()?;
        let live = self.host.message(&saved.id, cx);
        Some(read(live.as_deref().unwrap_or(saved)))
    }

    /// A file the reply changed shows what its turn did, which stays after a commit.
    pub(super) fn turn(&self, cx: &Context<Self>) -> Option<TurnTrees> {
        let path = self.path.as_ref()?;
        self.with_live_message(cx, |message| {
            if message.files.contains(path) {
                message.turn.clone()
            } else {
                None
            }
        })?
    }

    /// The workspace opens and updates the canvas while it is itself being updated, and a load
    /// reads it, so the load waits for that update to end.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, Canvas::load_now);
        })
        .detach();
    }

    /// Reads the file, its diff, which of its changes are staged, and whether it is an image or a
    /// video, off the main thread.
    pub(super) fn load_now(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.load_seq += 1;
        let seq = self.load_seq;
        let (root, turn, side) = (self.root.clone(), self.turn(cx), self.side);
        let revision = self.revision.clone();
        let since = self.since.clone();
        let task = cx.background_spawn(async move {
            use patchwork_client::local::core::orchestration::changes::turn_files::turn_file_diff;
            use patchwork_client::local::core::source_control as ws;
            let file = patchwork_client::local::core::projects::read_file(&root, &path)
                .map_err(|e| e.to_string());
            // One part of a file staged in part, while it still has that part.
            let part = match (&turn, side) {
                _ if revision.is_some() || since.is_some() => None,
                (Some(_), _) | (None, ws::DiffSide::All) => None,
                (None, side) => ws::git_file_diff(&root, &path, side)
                    .ok()
                    .filter(|diff| !diff.trim().is_empty()),
            };
            let staged = match &part {
                None if revision.is_some() || since.is_some() => Vec::new(),
                Some(diff) => {
                    let changes = diff.lines().filter(|l| l.starts_with("@@")).count();
                    vec![side == ws::DiffSide::Staged; changes]
                }
                None => ws::staged_hunks(&root, &path, turn.as_ref()).unwrap_or_default(),
            };
            let diff = match (&revision, &since, &turn, part) {
                (Some(shown), _, _, _) => ws::commit_file_diff(&root, &shown.hash, &shown.path),
                (None, Some(since), _, _) => ws::diff_since(&root, &path, since),
                (None, None, _, Some(part)) => Ok(part),
                (None, None, Some(turn), None) => turn_file_diff(&root, turn, &path),
                (None, None, None, None) => ws::git_file_diff(&root, &path, ws::DiffSide::All),
            }
            .map_err(|e| e.to_string());
            let media = patchwork_client::local::core::projects::file_media(
                &root,
                std::slice::from_ref(&path),
            )
            .ok()
            .and_then(|m| m.into_iter().find(|m| m.path == path));
            let text = file.as_deref().unwrap_or_default();
            let lines = line_ends(text);
            let runs = if lines.len() <= MAX_HIGHLIGHT_LINES {
                let display: Vec<_> = text.split_terminator('\n').map(display_line).collect();
                let refs: Vec<&str> = display.iter().map(AsRef::as_ref).collect();
                highlight_file(&path, &refs)
            } else {
                Vec::new()
            };
            let conflicts = file.as_deref().map(ws::conflicts_in).unwrap_or_default();
            let widest = text
                .split_terminator('\n')
                .map(|line| {
                    line.chars()
                        .map(|c| if c == '\t' { 2 } else { 1 })
                        .sum::<usize>()
                })
                .enumerate()
                .max_by_key(|&(_, width)| width)
                // A conflict's first line also holds its buttons, which a file of short lines
                // would otherwise cut off.
                .map(|(i, width)| match conflicts.first() {
                    Some(first) if width < CONFLICT_ROW_CHARS => first.opens,
                    _ => i,
                });
            let pdf = media
                .as_ref()
                .filter(|m| m.kind == PreviewKind::Pdf)
                .map(|m| {
                    patchwork_client::local::core::projects::pdf_pages(std::path::Path::new(
                        &m.absolute,
                    ))
                    .map_err(|e| e.to_string())
                });
            (
                file, diff, staged, media, lines, runs, widest, conflicts, pdf,
            )
        });
        cx.spawn(async move |this, cx| {
            let (file, diff, staged, media, lines, runs, widest, conflicts, pdf) = task.await;
            this.update(cx, |this, cx| {
                if this.load_seq != seq {
                    return;
                }
                this.lines = lines;
                this.runs = runs;
                this.widest = widest;
                this.conflicts = conflicts;
                this.conflict_shown = None;
                this.file = Some(file.map(SharedString::from));
                let diff = diff.map(SharedString::from);
                // Only a diff that changed is read again, as the project's watcher reloads on
                // every burst of changes.
                if this.diff.as_ref() != Some(&diff) {
                    this.diff_rows = diff
                        .as_ref()
                        .ok()
                        .map(|text| std::rc::Rc::new(diff::parse(text)));
                    let files = diff
                        .as_ref()
                        .ok()
                        .and_then(|text| {
                            gpui::component::diff::DiffFile::parse_with(
                                text,
                                gpui::component::diff::DiffParseOptions::new()
                                    .truncated_hunks(true),
                            )
                            .ok()
                        })
                        .unwrap_or_default();
                    this.diff_state.update(cx, |s, cx| s.set_files(files, cx));
                }
                this.diff = Some(diff);
                this.staged = staged;
                this.media = media;
                this.pdf = pdf;
                // What was read of the file's past is of the file as it was.
                this.blame = None;
                if this.blame_on {
                    this.load_blame(cx);
                }
                if this.history.is_some() {
                    this.load_history(false, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Reloads when a settled burst of changes touched the file, or `.git`, since staging and
    /// commits change its diff.
    pub fn on_paths(&mut self, paths: &[String], cx: &mut Context<Self>) {
        let Some(path) = &self.path else {
            return;
        };
        if paths.iter().any(|p| p == path || p.starts_with(".git/")) {
            self.load(cx);
        }
    }

    /// The file is an image, a video or a PDF, shown in place of its code and diff.
    pub(super) fn preview(&self) -> Option<CanvasTab> {
        match self.media.as_ref()?.kind {
            PreviewKind::Image => Some(CanvasTab::Image),
            PreviewKind::Video => Some(CanvasTab::Video),
            PreviewKind::Pdf => Some(CanvasTab::Pdf),
            _ => None,
        }
    }

    pub(super) fn active_tab(&self) -> CanvasTab {
        if self.tab == CanvasTab::Browser {
            return CanvasTab::Browser;
        }
        match (self.path.is_some(), self.preview()) {
            (false, _) => CanvasTab::Code,
            (true, Some(preview)) => preview,
            (true, None) if self.tab == CanvasTab::Markdown && !self.is_markdown() => {
                CanvasTab::Code
            }
            (true, None) if self.outside() && self.tab != CanvasTab::Markdown => CanvasTab::Code,
            _ => self.tab,
        }
    }

    /// The file is named by a full path outside the folder the canvas reads, so git has no diff,
    /// history or blame of it.
    pub(crate) fn outside(&self) -> bool {
        self.path.as_deref().is_some_and(|path| {
            let path = std::path::Path::new(path);
            path.is_absolute() && !path.starts_with(&self.root)
        })
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(CanvasEvent::Close);
    }
}

fn line_ends(text: &str) -> Vec<usize> {
    let mut ends: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    if !text.is_empty() && !text.ends_with('\n') {
        ends.push(text.len());
    }
    ends.shrink_to_fit();
    ends
}

fn indexed_line<'a>(text: &'a str, ends: &[usize], i: usize) -> &'a str {
    let start = if i == 0 { 0 } else { ends[i - 1] + 1 };
    &text[start..ends[i]]
}

fn display_line(line: &str) -> std::borrow::Cow<'_, str> {
    if line.contains('\t') {
        line.replace('\t', "  ").into()
    } else {
        line.into()
    }
}

#[test]
fn indexed_lines_match_highlight_input() {
    for text in ["", "\n", "\n\n", "a\nb", "a\r\n\n", "é\t字\n\t", "a\t\tb\n"] {
        let ends = line_ends(text);
        let old = patchwork_ui::text::highlight::split_lines(text);
        assert_eq!(ends.len(), old.len());
        for (i, line) in old.iter().enumerate() {
            assert_eq!(
                display_line(indexed_line(text, &ends, i)),
                line.replace('\t', "  ")
            );
        }
    }
}
