//! Sending the draft, or queueing it, and what fills it: attachments and restored text.

use patchwork_client::{AppState, SendIntent};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, ClipboardEntry, ClipboardItem, Context, Focusable, PathPromptOptions,
    Pixels, Point, Window,
};
use patchwork_domain::composer::{attachment_mention, mentions};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::chats::{Attachment, GoalStatus, NewChat, is_long_paste};
use crate::chat::host::{ChatEvent, ChatHost, Outgoing};
use super::draft::Composer;
use super::sigil_menu;

/// What picked, pasted or dropped files are attached to.
#[derive(Debug)]
pub(super) enum AttachTo {
    Draft,
    /// The queued message with this id, while it is edited.
    Queued(String),
}

impl Composer {
    /// Sends the draft. While a turn runs it queues or steers, as the send menu picked;
    /// `alternate` (Ctrl+Enter) does the other one, or steers with the first queued message.
    pub(super) fn send(&mut self, alternate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).content.trim().to_string();
        let host = std::rc::Rc::clone(&self.host);
        // Nothing runs while the project's folder is missing.
        if host.folder_missing(cx) {
            return;
        }
        if host.answering(cx) {
            if !text.is_empty() || !self.attachments.is_empty() {
                let attachments = std::mem::take(&mut self.attachments);
                let answer = patchwork_client::local::core::chats::answer_with_attachments(
                    &text,
                    &attachments,
                );
                host.answer(answer, cx);
                self.editor.update(cx, |e, cx| e.clear(window, cx));
                cx.notify();
            }
            return;
        }
        let working = host
            .chat(cx)
            .is_some_and(patchwork_client::local::core::chats::Chat::is_replying);
        // While the agent compacts, nothing reaches it: a message waits in the queue instead.
        let compacting = host
            .chat(cx)
            .is_some_and(patchwork_client::local::core::chats::Chat::is_compacting);
        let working = working || compacting;
        if alternate && working && !compacting && host.has_queued(cx) {
            cx.emit(ChatEvent::SteerFirstQueued);
            return;
        }
        // A command typed later in the message is read only at its start, so it moves there.
        let provider = host
            .chat(cx)
            .map(|c| c.slash_commands.clone())
            .unwrap_or_default();
        let text = sigil_menu::command_first(&text, &provider).unwrap_or(text);
        // A command Patchwork runs itself runs with files attached too; they stay in the draft.
        if let Some(command) = sigil_menu::local_command(&text) {
            return self.run_local(command, None, window, cx);
        }
        // A chat brought in goes as its brief, so the message waits until each is written.
        if self.hold_for_handoffs(alternate, window, cx) {
            return;
        }
        let queue_next = self
            .queue_next
            .unwrap_or_else(|| queue_by_default(host.as_ref(), cx));
        let Some(intent) = SendIntent::for_draft(
            &text,
            !self.attachments.is_empty(),
            working,
            compacting || alternate != queue_next,
        ) else {
            return;
        };
        #[cfg(feature = "voice")]
        self.send_with_voice(text, intent == SendIntent::Queue, working, window, cx);
        #[cfg(not(feature = "voice"))]
        self.dispatch(text, intent == SendIntent::Queue, window, cx);
    }

    pub(super) fn dispatch(
        &mut self,
        text: String,
        queue: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picks = self.picks(cx);
        let overrides_project = self.draft.model_picked || self.draft.effort_picked;
        let new = NewChat {
            id: None,
            project_id: AppState::get(cx).settings.window.active_project_id.clone(),
            agent: picks.agent,
            model: picks.model,
            access_mode: picks.access,
            effort: picks.effort,
            compact_window: picks.compact,
            overrides_project,
        };
        if self.host.chat(cx).is_none() {
            self.draft.clear_model_override();
        }
        self.prune_inline(cx);
        self.inline.clear();
        let mut attachments = std::mem::take(&mut self.attachments);
        attachments.extend(self.chat_context(&text, cx));
        self.clear_handoffs();
        // The first-task permissions dialog reads this composer. Release its GPUI
        // update before dispatching the captured message on the same window.
        let host = std::rc::Rc::clone(&self.host);
        window.defer(cx, move |window, cx| {
            host.send(
                Outgoing {
                    text,
                    attachments,
                    new,
                    role: picks.role,
                    queue,
                },
                window,
                cx,
            );
        });
        self.editor.update(cx, |e, cx| e.clear(window, cx));
        self.queue_next = None;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.editor.focus_handle(cx), cx);
    }

    pub fn quote(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let quoted = text
            .lines()
            .map(|line| {
                if line.trim().is_empty() {
                    ">".to_owned()
                } else {
                    format!("> {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let content = self.editor.read(cx).content.clone();
        let (range, gap) = if content.trim().is_empty() {
            (0..content.len(), "")
        } else if content.ends_with("\n\n") {
            (content.len()..content.len(), "")
        } else if content.ends_with('\n') {
            (content.len()..content.len(), "\n")
        } else {
            (content.len()..content.len(), "\n\n")
        };
        let insert = format!("{gap}{quoted}\n\n");
        self.editor
            .update(cx, |e, cx| e.replace(range, &insert, window, cx));
        self.focus(window, cx);
        cx.notify();
    }

    /// What is written and attached, unsent.
    pub fn draft(&self, cx: &App) -> (String, Vec<Attachment>) {
        (
            self.editor.read(cx).content.clone(),
            self.attachments.clone(),
        )
    }

    /// Replaces what is written and attached.
    pub fn set_draft(&mut self, text: &str, attachments: Vec<Attachment>, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.set_text(text, cx));
        self.attachments = attachments;
        self.inline.clear();
        self.adopt_inline(cx);
        self.recalled = None;
        self.draft_changed();
        cx.notify();
    }

    pub fn add_code(
        &mut self,
        code: &str,
        lang: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ticks = code
            .lines()
            .map(|line| line.trim_start().bytes().take_while(|&b| b == b'`').count())
            .max()
            .unwrap_or_default();
        let fence = "`".repeat(3.max(ticks + 1));
        let lang = lang
            .filter(|v| !v.contains(['`', '\r', '\n']))
            .unwrap_or_default();
        let code = code.strip_suffix('\n').unwrap_or(code);
        let block = format!("{fence}{lang}\n{code}\n{fence}");
        let content = self.editor.read(cx).content.clone();
        let (range, gap) = if content.trim().is_empty() {
            (0..content.len(), "")
        } else if content.ends_with("\n\n") {
            (content.len()..content.len(), "")
        } else if content.ends_with('\n') {
            (content.len()..content.len(), "\n")
        } else {
            (content.len()..content.len(), "\n\n")
        };
        let insert = format!("{gap}{block}\n\n");
        self.editor
            .update(cx, |e, cx| e.replace(range, &insert, window, cx));
        self.focus(window, cx);
        cx.notify();
    }

    /// Puts a restored message back to edit or send again, ahead of anything written since.
    pub fn fill(
        &mut self,
        text: &str,
        attachments: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.put_back(text, attachments, cx);
        self.focus(window, cx);
    }

    /// Puts a message that was not sent back, ahead of anything written since.
    pub fn put_back(&mut self, text: &str, attachments: Vec<Attachment>, cx: &mut Context<Self>) {
        let restored = patchwork_ui::chat::image_markdown::without_image_markdown(text);
        let written = self.editor.read(cx).content.clone();
        let text = patchwork_domain::composer::join_draft_paragraphs(&restored, &written);
        self.editor.update(cx, |e, cx| e.set_text(&text, cx));
        // A file attached again since is kept once.
        self.attachments
            .retain(|a| !attachments.iter().any(|b| b.path == a.path));
        self.attachments.splice(0..0, attachments);
        self.adopt_inline(cx);
        self.recalled = None;
        self.draft_changed();
        cx.notify();
    }

    pub(crate) fn add_terminal_output(
        &mut self,
        output: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_long_paste(&output) {
            self.attach_with(
                AttachTo::Draft,
                move |core| Ok(vec![core.attach_text(&output)?]),
                cx,
            );
        } else {
            let width = output
                .split(|ch| ch != '`')
                .map(str::len)
                .max()
                .unwrap_or_default();
            let fence = "`".repeat(3.max(width + 1));
            self.editor.update(cx, |editor, cx| {
                let end = editor.content.len();
                let gap = if end == 0 || editor.content.ends_with("\n\n") {
                    ""
                } else if editor.content.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                let text = output.strip_suffix('\n').unwrap_or(&output);
                let block = format!("{gap}{fence}text\n{text}\n{fence}\n\n");
                editor.replace(end..end, &block, window, cx);
            });
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// Asks for files, or folders, and attaches the ones picked to `to`.
    pub(super) fn attach(&mut self, to: AttachTo, folders: bool, cx: &mut Context<Self>) {
        patchwork_ui::tasks::pick_paths(
            cx,
            PathPromptOptions {
                files: !folders,
                directories: folders,
                multiple: true,
                prompt: None,
            },
            move |this, paths, cx| this.attach_paths_to(to, &paths, cx),
        );
    }

    /// Attaches the files and folders at `paths` to the draft.
    pub fn attach_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.attach_paths_to(AttachTo::Draft, paths, cx);
    }

    pub(super) fn attach_paths_to(
        &mut self,
        to: AttachTo,
        paths: &[PathBuf],
        cx: &mut Context<Self>,
    ) {
        let paths: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        self.attach_with(to, move |core| Ok(core.attach_paths(&paths)), cx);
    }

    /// Attaches files dropped on the chat box or the transcript above it, and gives the chat box
    /// the keys. A drop is the start of a message: the usage popover goes, as a press outside it
    /// would close it.
    ///
    /// Each file or folder is written into the text as `@name`, where it was dropped when `at`
    /// (a point in the window) is over the text, else at the caret. Pictures go above the text.
    ///
    /// Files not dropped over the text go to the queued message being typed in, if there is one.
    pub fn drop_paths(
        &mut self,
        paths: &[PathBuf],
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(ChatEvent::DismissUsage);
        let editor = self.editor.read(cx);
        let over_text = at.and_then(|at| editor.offset_in_window(at));
        if over_text.is_none()
            && let to @ AttachTo::Queued(_) = self.attach_target(window, cx)
        {
            self.attach_paths_to(to, paths, cx);
            return;
        }
        let offset = over_text
            .or_else(|| editor.caret())
            .unwrap_or(editor.content.len());
        let paths: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let core = Arc::clone(AppState::get(cx).core());
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move { core.attach_paths(&paths) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.place_inline(loaded, offset, window, cx);
            });
        })
        .detach();
        self.focus(window, cx);
    }

    /// Attaches `loaded` and writes each file or folder into the text at `offset` as `@name`,
    /// keeping external files and duplicate basenames as tray chips so Undo and same-named files
    /// stay unambiguous.
    fn place_inline(
        &mut self,
        loaded: Vec<Attachment>,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project_root = self
            .host
            .project(cx)
            .filter(|p| p.host().is_none())
            .map(|p| PathBuf::from(&p.path));
        let mut written = Vec::new();
        for attachment in loaded {
            if let Some(mention) = attachment_mention(&attachment)
                && !self.inline.contains(&attachment.path)
            {
                let in_project = project_root
                    .as_ref()
                    .is_some_and(|root| std::path::Path::new(&attachment.path).starts_with(root));
                let has_collision = self.attachments.iter().any(|existing| {
                    existing.path != attachment.path
                        && attachment_mention(existing).as_deref() == Some(mention.as_str())
                }) || written.iter().any(|m| m == &mention);
                let has_spaces = mention.chars().any(char::is_whitespace);
                let has_dot_or_slash = mention.contains('.') || mention.contains('/');
                if in_project && !has_collision && !has_spaces && has_dot_or_slash {
                    self.inline.push(attachment.path.clone());
                    written.push(mention);
                }
            }
            if !self.attachments.iter().any(|a| a.path == attachment.path) {
                self.attachments.push(attachment);
            }
        }
        if !written.is_empty() {
            let content = &self.editor.read(cx).content;
            let mut at = offset.min(content.len());
            while !content.is_char_boundary(at) {
                at -= 1;
            }
            // The names stand as words of their own, apart from the text around them.
            let before = content[..at]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace());
            let after = content[at..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_whitespace());
            let text = format!(
                "{}{}{}",
                if before { " " } else { "" },
                written.join(" "),
                if after { " " } else { "" }
            );
            self.editor
                .update(cx, |e, cx| e.replace(at..at, &text, window, cx));
            self.sync_mentions(cx);
        }
        cx.notify();
    }

    /// Takes off the message each file whose `@name` is no longer in the text.
    pub(super) fn prune_inline(&mut self, cx: &mut Context<Self>) {
        if self.inline.is_empty() {
            return;
        }
        let gone: Vec<String> = {
            let text = &self.editor.read(cx).content;
            self.attachments
                .iter()
                .filter(|a| self.inline.contains(&a.path))
                .filter(|a| attachment_mention(a).is_none_or(|m| !mentions(text, &m)))
                .map(|a| a.path.clone())
                .collect()
        };
        let attachments = &self.attachments;
        self.inline
            .retain(|p| !gone.contains(p) && attachments.iter().any(|a| a.path == *p));
        if !gone.is_empty() {
            self.attachments.retain(|a| !gone.contains(&a.path));
            self.sync_mentions(cx);
            cx.notify();
        }
    }

    /// Counts as written in the text each file whose `@name` the restored text holds.
    pub(super) fn adopt_inline(&mut self, cx: &mut Context<Self>) {
        {
            let text = &self.editor.read(cx).content;
            for a in &self.attachments {
                if !self.inline.contains(&a.path)
                    && attachment_mention(a).is_some_and(|m| mentions(text, &m))
                {
                    self.inline.push(a.path.clone());
                }
            }
        }
        self.sync_mentions(cx);
    }

    /// Attaches to `to` what `load` brings in, which it reads off the main thread. Files for a
    /// queued message no longer edited by then are dropped.
    fn attach_with(
        &mut self,
        to: AttachTo,
        load: impl FnOnce(&Core) -> Result<Vec<Attachment>, patchwork_client::local::core::Error>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(AppState::get(cx).core());
        cx.spawn(async move |this, cx| {
            let loaded = cx.background_spawn(async move { load(&core) }).await;
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(loaded) => {
                        let held = match &to {
                            AttachTo::Draft => Some(&mut this.attachments),
                            AttachTo::Queued(id) => this.queued_attachments(id),
                        };
                        if let Some(held) = held {
                            for attachment in loaded {
                                if !held.iter().any(|a| a.path == attachment.path) {
                                    held.push(attachment);
                                }
                            }
                        }
                    }
                    Err(e) => AppState::set_error(cx, Some(e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Pastes what the clipboard holds once it arrives: pictures and files are attached, and text
    /// too long for the field as a file. Shorter text goes in the field, unless it lost focus or
    /// its selection moved meanwhile.
    pub(super) fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
        let read = patchwork_clipboard::read(cx);
        let editor = self.editor.clone();
        let at = editor.read(cx).paste_target();
        cx.spawn_in(window, async move |this, cx| {
            let Some(item) = read.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(text) = this.attach_pasted(&item, window, cx) else {
                    return;
                };
                editor.update(cx, |editor, cx| {
                    if editor.focus_handle(cx).is_focused(window) && editor.paste_target() == at {
                        editor.insert_pasted(&text, window, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// Attaches the pictures and files in `item`, and text too long for the field as a file.
    /// Returns shorter text, which is the field's to take.
    fn attach_pasted(
        &mut self,
        item: &ClipboardItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (mut paths, mut pictures, mut texts) = (Vec::new(), Vec::new(), Vec::new());
        // Text copied along with a picture is still pasted as text.
        let mut written = None;
        // Files come with their paths written out as text too, which is no text of the user's.
        let files = item
            .entries()
            .iter()
            .any(|entry| matches!(entry, ClipboardEntry::ExternalPaths(_)));
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => pictures.push(image.bytes.clone()),
                ClipboardEntry::ExternalPaths(copied) => {
                    paths.extend(copied.paths().iter().cloned());
                }
                ClipboardEntry::String(_) if files => {}
                // A file copied in a file manager can come as its address.
                ClipboardEntry::String(text) => {
                    let copied = copied_files(text.text());
                    if copied.is_empty() && is_long_paste(text.text()) {
                        texts.push(text.text().to_owned());
                    } else if copied.is_empty() && !text.text().trim().is_empty() {
                        written = Some(text.text().to_owned());
                    }
                    paths.extend(copied);
                }
            }
        }
        if paths.is_empty() && pictures.is_empty() && texts.is_empty() {
            return written;
        }
        let paths: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        self.attach_with(
            self.attach_target(window, cx),
            move |core| {
                let mut attachments = core.attach_paths(&paths);
                for picture in &pictures {
                    attachments.push(core.attach_image(picture)?);
                }
                for text in &texts {
                    attachments.push(core.attach_text(text)?);
                }
                Ok(attachments)
            },
            cx,
        );
        written
    }
}

/// The files `text` names when every line of it is a `file://` address, as a file manager copies
/// them.
fn copied_files(text: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let Some(path) = line.trim().strip_prefix("file://") else {
            return Vec::new();
        };
        // Addresses write a space as `%20`, and any other byte the same way.
        let mut bytes = Vec::with_capacity(path.len());
        let mut rest = path.as_bytes();
        while let Some((&byte, after)) = rest.split_first() {
            let hex = (byte == b'%')
                .then(|| after.get(..2))
                .flatten()
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            if let Some(decoded) = hex {
                bytes.push(decoded);
                rest = &after[2..];
            } else {
                bytes.push(byte);
                rest = after;
            }
        }
        files.push(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()));
    }
    files
}

/// Holds the next message for after the running turn, unless the setting makes Enter steer
/// a running reply. While a goal runs, follow-ups wait by default.
pub(super) fn queue_by_default(host: &dyn ChatHost, cx: &App) -> bool {
    let goal_active = host
        .chat(cx)
        .and_then(|t| t.goal.as_ref())
        .is_some_and(|g| g.status == GoalStatus::Active);
    goal_active || !AppState::get(cx).settings.steer_while_working
}
