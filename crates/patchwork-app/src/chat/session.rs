//! Opening chats, starting them, sending to them, and applying their agents' events.

use crate::nav::Page;
use crate::window::Workspace;
use patchwork_client::GitModel;
use patchwork_client::AppState;
use std::sync::Arc;
use std::time::Duration;
use gpui::{Focusable, FollowMode, Window, prelude::*};
use patchwork_client::local::core::events::{
    ChatEvent, ChatEventEnvelope, Place as Shown, ToWindow, WindowCommand,
};
use patchwork_client::local::core::chats::{Attachment, Chat, MessageStatus, NewChat, Part};
use crate::chat::window::{Redraw, ReplyNotice, end_thinking, message_mut};

/// Puts `chat` where `held` was. Returns whether that shows anything new.
pub(crate) fn put(held: &mut Option<Chat>, chat: Chat) -> bool {
    let changed = held.as_ref().is_none_or(|held| !held.is_same(&chat));
    if changed {
        *held = Some(chat);
    }
    changed
}

impl Workspace {
    /// Makes a change to what is stored off the UI thread, which a write to the database would
    /// hold up, then shows what the store holds. `what` names the change in the log if it fails.
    pub(crate) fn change(
        &mut self,
        what: &'static str,
        change: impl FnOnce(
            &Arc<patchwork_client::local::core::Core>,
        ) -> Result<(), patchwork_client::local::core::Error>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || change(&core),
            move |this, done, cx| {
                if let Err(e) = done {
                    log::warn!(what, error:% = e; "could not {{what}}: {{error}}");
                }
                // A project's name is in the settings.
                AppState::update(cx, AppState::reload_settings);
                this.reload(cx);
            },
        );
    }

    /// Shows chat `id`, and whether it could be opened.
    pub(crate) fn show_chat(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        // The chat comes from memory; a long one's tool outputs are read in off the UI thread.
        let opened = if let Some((mut chat, whole)) = self.core.chat_as_held(id) {
            // A chat opened from the orchestrator page is shown in place of the page.
            self.page = Page::Chats;
            self.peeking = false;
            let changed_project =
                self.chat.as_ref().map(|t| &t.project_id) != Some(&chat.project_id);
            // Leaving a chat with its options still open counts as putting them away.
            if self.chat.as_ref().map(|t| t.id.as_str()) != Some(id)
                && let Some(shown) = self.shown_choice.take()
            {
                self.dismissed_choices.insert(shown);
            }
            self.remember_project(chat.project_id.clone(), cx);
            if self.core.in_cli(id) {
                self.in_cli.insert(id.to_owned());
            }
            let unread = chat.unread || AppState::get(cx).chat(id).is_some_and(|c| c.unread);
            chat.unread = false;
            self.chat = Some(chat);
            if unread {
                let seen = id.to_owned();
                self.change(
                    "mark the chat read",
                    move |core| core.chats().set_unread(&seen, false),
                    cx,
                );
            }
            self.mark_visible_chats_read(cx);
            let (core, last) = (Arc::clone(&self.core), id.to_string());
            cx.background_spawn(async move {
                if let Err(e) = core.set_last_chat_id(&last) {
                    log::warn!(error:% = e; "could not record the open chat: {{error}}");
                }
            })
            .detach();
            self.opened_at = std::time::Instant::now();
            patchwork_ui::tasks::after(cx, super::OPEN_HOLD, |_, cx| cx.notify());
            if changed_project {
                self.load_git(cx);
            } else {
                // Another task of the project may work in a worktree of its own.
                self.read_git(false, cx);
            }
            self.load_worktree(cx);
            // A task known to have a worktree syncs the terminal once its worktree root loads,
            // so switching to it does not open a shell in the project folder first.
            if self.chat_folder().is_some() || !self.worktree_marks.contains_key(id) {
                self.sync_panel(cx);
            }
            if !whole {
                self.read_outputs(id, cx);
            }
            true
        } else {
            log::warn!(id:%; "could not open chat {{id}}: no such chat");
            false
        };
        cx.notify();
        opened
    }

    /// Reads the tool outputs of the open chat `id` in the background, then shows them.
    pub(crate) fn read_outputs(&mut self, id: &str, cx: &mut Context<Self>) {
        self.outputs_loading = Some(id.to_owned());
        let (core, id) = (Arc::clone(&self.core), id.to_owned());
        let read = cx.background_spawn({
            let (core, id) = (Arc::clone(&core), id.clone());
            async move { core.read_chat_outputs(&id) }
        });
        cx.spawn(async move |this, cx| {
            let _loaded = read.await;
            this.update(cx, |this, cx| {
                if this.outputs_loading.as_deref() == Some(id.as_str()) {
                    this.outputs_loading = None;
                }
                if this.chat.as_ref().is_some_and(|t| t.id == id)
                    && let Some((chat, _)) = core.chat_as_held(&id)
                {
                    this.chat = Some(chat);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// Reads in the background the whole output of the call `tool_id` in the message
    /// `message_id`, which the chat holds only part of, and shows it while its step is open.
    pub(crate) fn read_whole_output(
        &mut self,
        message_id: &str,
        tool_id: &str,
        cx: &mut Context<Self>,
    ) {
        let (core, message, tool) = (
            Arc::clone(&self.core),
            message_id.to_owned(),
            tool_id.to_owned(),
        );
        let read = cx.background_spawn(async move { core.tool_output(&message, &tool) });
        let tool = tool_id.to_owned();
        cx.spawn(async move |this, cx| {
            let Some(output) = read.await else { return };
            let _closed = this.update(cx, |this, cx| {
                if this.transcript.open_steps.contains(&tool) {
                    this.transcript.whole_outputs.insert(tool, output);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opens `id` and sends it `text`, as the pull request's feedback does.
    pub(crate) fn send_to(&mut self, id: &str, text: String, cx: &mut Context<Self>) {
        self.reveal_chat(id, cx);
        let core = Arc::clone(&self.core);
        let id = id.to_string();
        let task =
            cx.background_spawn(async move { core.chats().send(&id, text, Vec::new(), true) });
        cx.spawn(async move |this, cx| {
            let sent = task.await;
            this.update(cx, |this, cx| {
                if let Err(e) = sent {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    /// Starts a task in the open project with `text` its first message, named `title`.
    pub(crate) fn start_task(&mut self, title: &str, text: String, cx: &mut Context<Self>) {
        let Some(project) = self.project(cx).map(|p| p.id.clone()) else {
            return;
        };
        let new = self
            .composer
            .read(cx)
            .new_chat(Some(project), &AppState::get(cx).settings);
        self.start_chat(new, title, text, cx);
    }

    /// Creates `new`, named `title`, opens it, and sends `text` as its first message.
    pub(crate) fn start_chat(
        &mut self,
        new: NewChat,
        title: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let chat = match self.core.chats().create(new) {
            Ok(chat) => chat,
            Err(e) => {
                AppState::set_error(cx, Some(e.to_string()));
                return cx.notify();
            }
        };
        if let Err(e) = self.core.chats().rename(&chat.id, title) {
            log::warn!(error:% = e; "could not name the chat: {{error}}");
        }
        self.reload(cx);
        self.reveal_chat(&chat.id, cx);
        let core = Arc::clone(&self.core);
        let id = chat.id;
        let task =
            cx.background_spawn(async move { core.chats().send(&id, text, Vec::new(), false) });
        cx.spawn(async move |this, cx| {
            let sent = task.await;
            this.update(cx, |this, cx| {
                if let Err(e) = sent {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    /// Applies what the core sent: an event about a chat, or a command for the window.
    pub(crate) fn on_core(&mut self, sent: ToWindow, window: &mut Window, cx: &mut Context<Self>) {
        match sent {
            ToWindow::Event(envelope) => self.on_event(envelope, cx),
            ToWindow::Command(command) => self.on_command(command, window, cx),
        }
    }

    /// Carries out a command the core gave the window alone.
    pub(crate) fn on_command(
        &mut self,
        command: WindowCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            // The system notification's tag starts with its chat, so a click on it opens that
            // chat.
            WindowCommand::Notify { chat_id, notice } => {
                cx.show_system_notification(gpui::SystemNotification {
                    tag: format!("{chat_id}|{}", notice.tag).into(),
                    title: notice.title.into(),
                    body: notice.body.into(),
                    actions: Vec::new(),
                });
            }
            // Changed from a chat app: what Settings does when it changes them.
            WindowCommand::ReloadSettings => {
                AppState::update(cx, AppState::reload_settings);
                patchwork_ui::text::markdown::set_copy_as_plain_text(
                    AppState::get(cx).settings.copy_as_plain_text,
                    cx,
                );
                self.backgrounds.reload();
                self.sync_panel(cx);
                self.apply_theme(window, cx);
                self.reload(cx);
            }
            // The core checked that nothing is lost by it.
            WindowCommand::RestartToUpdate => self.restart_to_update(cx),
            WindowCommand::OpenChat { chat_id } => {
                self.reload(cx);
                self.reveal_chat(&chat_id, cx);
                window.activate_window();
            }
            WindowCommand::Show { place } => {
                self.reload(cx);
                match &place {
                    Shown::Project { id } => self.select_project(id, cx),
                    Shown::File { project_id, path } => {
                        if AppState::get(cx)
                            .settings
                            .window
                            .active_project_id
                            .as_deref()
                            != Some(project_id)
                        {
                            self.select_project(project_id, cx);
                        }
                        self.open_change(path, window, cx);
                    }
                    Shown::Settings { section } => {
                        // Settings that is open already moves to the section asked for.
                        self.reopen_settings(section.as_deref(), window, cx);
                    }
                }
                window.activate_window();
            }
            // A change in where updating stands is drawn by the window.
            WindowCommand::RedrawUpdate => self.on_update_change(window, cx),
            // A second launch asks on the relay's thread; the window is shown on the app's.
            WindowCommand::Raise => {
                log::info!("a second launch asked for this window");
                cx.activate(true);
                window.activate_window();
                window.refresh();
            }
            // Git asks for a sign-in on the thread that runs it; the question is shown here.
            WindowCommand::AskCredentials(request) => {
                self.ask_credentials(request, window, cx);
            }
        }
    }

    /// Applies one event from an agent. Text streams in place; anything else reloads what the
    /// window shows from the store, which saved it before sending it.
    pub(crate) fn on_event(&mut self, envelope: ChatEventEnvelope, cx: &mut Context<Self>) {
        match &envelope.event {
            ChatEvent::DraftChanged { text, mentions } => {
                self.take_remote_draft(&envelope.chat_id, text, mentions, cx);
                return;
            }
            ChatEvent::ApprovalResolved { approval_id, .. } => {
                cx.dismiss_system_notification(&format!("{}|{approval_id}", envelope.chat_id))
                    .detach();
            }
            // A finished reply adds to what Costs counts, and Source Control shows where its
            // files ended, whether or not the file watcher saw every change.
            ChatEvent::TurnCompleted { status, .. } => {
                let visible = self.is_chat_visible(&envelope.chat_id);
                if self.chat.as_ref().is_some_and(|t| t.id == envelope.chat_id) {
                    self.read_git(false, cx);
                }
                if !visible && matches!(status, MessageStatus::Complete | MessageStatus::Error) {
                    self.mark_unread(&envelope.chat_id, cx);
                }
                self.refresh_costs(cx);
            }
            _ => {}
        }
        // A notice lasts until the agent's next output in that chat.
        let notice = match &envelope.event {
            ChatEvent::Retrying {
                message_id,
                reason,
                attempt,
                max_attempts,
            } => Some((
                message_id,
                ReplyNotice::Retrying(reason.clone(), *attempt, *max_attempts),
            )),
            ChatEvent::Quiet { message_id, since } => {
                Some((message_id, ReplyNotice::Quiet(*since)))
            }
            _ => None,
        };
        if let Some((message_id, notice)) = notice {
            self.notices
                .insert(message_id.clone(), (envelope.chat_id.clone(), notice));
            self.redraw_chats(cx);
            return;
        }
        if !self.notices.is_empty() {
            self.notices
                .retain(|_, (chat_id, _)| *chat_id != envelope.chat_id);
        }
        // The open chat, or one shown in a pane out of focus.
        let open = if self.chat.as_ref().is_some_and(|t| t.id == envelope.chat_id) {
            self.chat.as_mut()
        } else {
            self.pane_chat_mut(&envelope.chat_id)
        };
        match envelope.event {
            ChatEvent::TextDelta { message_id, text } => {
                if let Some(message) = open.and_then(|t| message_mut(t, &message_id)) {
                    end_thinking(&mut message.parts);
                    message.text.push_str(&text);
                    match message.parts.last_mut() {
                        Some(Part::Text { text: last }) => last.push_str(&text),
                        _ => message.parts.push(Part::Text { text }),
                    }
                    self.redraw_chats(cx);
                }
            }
            ChatEvent::Thinking {
                message_id,
                text,
                started_at,
                ended_at,
            } => {
                if let Some(message) = open.and_then(|t| message_mut(t, &message_id)) {
                    match message.parts.last_mut() {
                        Some(Part::Thinking {
                            text: last,
                            ended_at: None,
                            ..
                        }) => last.push_str(&text),
                        _ => message.parts.push(Part::Thinking {
                            text,
                            started_at: started_at
                                .unwrap_or_else(patchwork_services::platform::now_ms),
                            ended_at,
                        }),
                    }
                    self.redraw_chats(cx);
                }
            }
            // The steps of a turn, which come many times a second from each working agent, show
            // in the chat alone.
            ChatEvent::ToolStarted { .. }
            | ChatEvent::ToolFinished { .. }
            | ChatEvent::PlanUpdated { .. }
            | ChatEvent::FileTouched { .. }
            | ChatEvent::Usage { .. }
            | ChatEvent::Cursor { .. } => self.queue_reload(Redraw::Chats, cx),
            _ => self.queue_reload(Redraw::Window, cx),
        }
    }

    /// Draws the chats on screen again, and nothing beside them.
    pub(crate) fn redraw_chats(&self, cx: &mut Context<Self>) {
        self.chat_view().update(cx, |_, cx| cx.notify());
    }

    /// Clears `unread` on every chat currently visible in the Chats view (focused and split panes).
    pub(crate) fn mark_visible_chats_read(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Chats {
            return;
        }
        let mut to_clear = Vec::new();
        if let Some(chat) = self.chat.as_mut()
            && (chat.unread || AppState::get(cx).chat(&chat.id).is_some_and(|c| c.unread))
        {
            chat.unread = false;
            to_clear.push(chat.id.clone());
        }
        for layout in self.layouts.values_mut() {
            for pane in &mut layout.panes {
                if let Some(chat) = pane.view.as_mut().and_then(|v| v.chat_mut())
                    && (chat.unread || AppState::get(cx).chat(&chat.id).is_some_and(|c| c.unread))
                {
                    chat.unread = false;
                    to_clear.push(chat.id.clone());
                }
            }
        }
        if !to_clear.is_empty() {
            self.change(
                "mark visible chats read",
                move |core| {
                    for id in to_clear {
                        core.chats().set_unread(&id, false)?;
                    }
                    Ok(())
                },
                cx,
            );
        }
    }

    /// Marks a chat a person started as having a reply not yet seen.
    pub(crate) fn mark_unread(&mut self, id: &str, cx: &mut Context<Self>) {
        let started = AppState::get(cx)
            .chats
            .iter()
            .any(|t| t.id == id && t.parent.is_none() && !t.unread);
        if started {
            let id = id.to_owned();
            let check_id = id.clone();
            let core = Arc::clone(&self.core);
            patchwork_ui::tasks::off_thread(
                cx,
                move || core.chats().set_unread(&id, true),
                move |this, done, cx| {
                    if let Err(e) = done {
                        log::warn!(error:% = e; "could not mark the chat unread: {{error}}");
                    }
                    if this.is_chat_visible(&check_id) {
                        this.change(
                            "mark the chat read",
                            move |core| core.chats().set_unread(&check_id, false),
                            cx,
                        );
                    } else {
                        AppState::update(cx, AppState::reload_settings);
                        this.reload(cx);
                    }
                },
            );
        }
    }

    /// Reloads the chats and the open chat once, however many events asked for it this frame,
    /// and draws `redraw` again.
    pub(crate) fn queue_reload(&mut self, redraw: Redraw, cx: &mut Context<Self>) {
        let queued = self.reload_queued;
        self.reload_queued = queued.max(Some(redraw));
        if queued.is_some() {
            return;
        }
        // One frame at 60 Hz, so a burst of changes reloads the list once.
        patchwork_ui::tasks::after(cx, Duration::from_millis(16), |this, cx| {
            if this.reload_queued.take() == Some(Redraw::Window) {
                this.reload(cx);
            } else if this.read_chats(cx) {
                this.redraw_chats(cx);
            }
        });
    }

    /// Shows what the store holds now.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.read_chats(cx);
        cx.notify();
    }

    /// Reads the chats from the store again: the list, the open chat and those in panes. Returns
    /// whether a chat on screen changed; the lists are drawn again by what they observe.
    fn read_chats(&mut self, cx: &mut Context<Self>) -> bool {
        AppState::reload_chats(cx);
        let mut changed = false;
        if let Some(id) = self.chat.as_ref().map(|t| t.id.clone()) {
            let old_project = self.chat.as_ref().and_then(|chat| chat.project_id.clone());
            // While the chat's tool outputs are read in, it is taken as it is held, so the
            // read stays off the UI thread.
            if self.outputs_loading.as_deref() == Some(id.as_str()) {
                if let Some((chat, _)) = self.core.chat_as_held(&id) {
                    changed = put(&mut self.chat, chat);
                } else {
                    self.close_chat(cx);
                    changed = true;
                }
            } else {
                match self.core.chat(&id) {
                    Ok(chat) => changed = put(&mut self.chat, chat),
                    // A failed read keeps the chat on screen; a deleted chat is gone from the list.
                    Err(e) if AppState::get(cx).chats.iter().any(|t| t.id == id) => {
                        log::warn!(chat:% = id, error:% = e; "reloading chat {{chat}}: {{error}}");
                    }
                    Err(_) => {
                        self.close_chat(cx);
                        changed = true;
                    }
                }
            }
            if self.chat.as_ref().and_then(|chat| chat.project_id.clone()) != old_project
                && let Some(chat) = self.chat.as_ref()
            {
                self.remember_project(chat.project_id.clone(), cx);
                self.load_git(cx);
                self.load_worktree(cx);
                self.sync_panel(cx);
            }
        }
        changed |= self.reload_pane_chats();
        self.load_worktree_marks(cx);
        changed
    }

    /// Whether chat `id` has a reply starting or running.
    pub(crate) fn is_chat_working(&self, id: &str, cx: &gpui::App) -> bool {
        self.core.turn_live(id)
            || self
                .chat_by_id(id, cx)
                .is_some_and(crate::chat::window::is_working)
    }

    pub(crate) fn archive(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.is_chat_working(id, cx) {
            return;
        }
        if self.chat.as_ref().is_some_and(|t| t.id == id) {
            self.close_chat(cx);
        }
        let id = id.to_string();
        self.change(
            "archive the chat",
            move |core| core.chats().archive(&id, true),
            cx,
        );
        cx.notify();
    }

    /// Sends the composer's text to the open chat, or starts `new` with it, in the role of
    /// `role`, when none is open.
    pub(crate) fn send(
        &mut self,
        text: String,
        attachments: Vec<Attachment>,
        new: Option<NewChat>,
        role: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.send_with(text, attachments, new, role, false, cx);
    }

    /// `send`, holding the message in the chat's queue for after the running turn when `queue`
    /// is set, rather than steering the turn with it.
    pub(crate) fn send_with(
        &mut self,
        text: String,
        attachments: Vec<Attachment>,
        new: Option<NewChat>,
        role: Option<String>,
        queue: bool,
        cx: &mut Context<Self>,
    ) {
        let id = match (&self.chat, new) {
            (Some(chat), _) => {
                let id = chat.id.clone();
                self.transcript.primed = true;
                id
            }
            (None, None) => return,
            (None, Some(new)) => match self.core.chats().create(new) {
                Ok(chat) => {
                    let id = chat.id.clone();
                    if role.is_some()
                        && let Err(e) = self.core.set_chat_role(&id, role)
                    {
                        log::warn!(error:% = e; "could not set the chat's agent: {{error}}");
                    }
                    self.transcript.expect_new_chat = Some(id.clone());
                    self.chat = Some(chat);
                    let left = self.left_tab.take();
                    self.keep_tab(left.as_deref(), AppState::get(cx).settings.tasks_in_new_tab);
                    id
                }
                Err(e) => {
                    log::warn!(error:% = e; "could not start a chat: {{error}}");
                    return;
                }
            },
        };
        // Sending brings a chat carried on in its CLI back first.
        self.in_cli.remove(&id);
        if attachments.is_empty() {
            self.broadcast(&id, &text, queue, cx);
        }
        let core = Arc::clone(&self.core);
        let draft = (id.clone(), text.clone(), attachments.clone());
        let task =
            cx.background_spawn(async move { core.chats().send(&id, text, attachments, queue) });
        cx.spawn(async move |this, cx| {
            let sent = task.await;
            this.update(cx, |this, cx| {
                this.reload(cx);
                if let Err(e) = sent {
                    log::warn!(error:% = e; "could not send the message: {{error}}");
                    AppState::set_error(cx, Some(e.to_string()));
                    // A message refused before it was stored goes back to the composer.
                    let (id, text, attachments) = draft;
                    let open = this.chat.as_ref().filter(|t| t.id == id);
                    if open.is_some_and(|t| !t.messages.iter().any(|m| m.text == text)) {
                        this.composer
                            .update(cx, |c, cx| c.put_back(&text, attachments, cx));
                    }
                }
                this.transcript.list.set_follow_mode(FollowMode::Tail);
            })
        })
        .detach();
    }

    /// Sends `command` to the open chat's agent, as the compact picker's Compact now does.
    pub(crate) fn send_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let Some(id) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        let core = Arc::clone(&self.core);
        let command = command.to_string();
        let task =
            cx.background_spawn(async move { core.chats().send(&id, command, Vec::new(), false) });
        cx.spawn(async move |this, cx| {
            let sent = task.await;
            this.update(cx, |this, cx| {
                if let Err(e) = sent {
                    log::warn!(error:% = e; "could not send the command: {{error}}");
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            })
        })
        .detach();
    }

    /// Starts a chat from the open one's history up to `message_id`, and opens it. A task's fork
    /// works in its worktree, or with `new_worktree`, in one of its own; None follows the
    /// project's setting.
    pub(crate) fn fork(
        &mut self,
        chat_id: &str,
        message_id: &str,
        new_worktree: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let core = Arc::clone(&self.core);
        let (chat_id, message_id) = (chat_id.to_owned(), message_id.to_owned());
        let task =
            cx.background_spawn(async move { core.fork_chat(&chat_id, &message_id, new_worktree) });
        cx.spawn(async move |this, cx| {
            let forked = task.await;
            this.update(cx, |this, cx| match forked {
                Ok(chat) => {
                    this.fork_lineage_chat = None;
                    this.reload(cx);
                    this.open_chat(&chat.id, cx);
                }
                Err(e) => {
                    log::warn!(error:% = e; "could not fork the chat: {{error}}");
                    AppState::set_error(cx, Some(e.to_string()));
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// Clears the chat pane so the next message starts a new chat.
    pub(crate) fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.close_chat(cx);
        cx.notify();
    }

    /// Closes the open chat, and points Source Control back at the project's folder when it
    /// showed the chat's worktree.
    pub(crate) fn close_chat(&mut self, cx: &mut Context<Self>) {
        self.left_tab = self.chat.take().map(|c| c.id);
        let folder = self.project(cx).map(|p| p.path.clone());
        let root = &GitModel::read(cx).git_root;
        if root.is_some() && *root != folder {
            self.read_git(false, cx);
        }
        self.sync_panel(cx);
    }

    /// Starts a chat (no project) or a task in `project`, at the top of `folder` when given, shows
    /// it in the task list, opens it, and puts the cursor in the composer.
    pub(crate) fn new_chat_in(
        &mut self,
        project: Option<String>,
        folder: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new = self
            .composer
            .read(cx)
            .new_chat(project.clone(), &AppState::get(cx).settings);
        let chat = match self.core.chats().create(new) {
            Ok(chat) => chat,
            Err(e) => return log::warn!(error:% = e; "could not start a chat: {{error}}"),
        };
        if let Some(folder) = folder {
            let ids: Vec<String> = std::iter::once(chat.id.clone())
                .chain(
                    AppState::get(cx)
                        .chats
                        .iter()
                        .filter(|t| {
                            t.folder_id.as_deref() == Some(folder) && t.archived_at.is_none()
                        })
                        .map(|t| t.id.clone()),
                )
                .collect();
            if let Err(e) = self.core.reorder_chats(&ids, Some(folder)) {
                log::warn!(error:% = e; "could not put the task in its folder: {{error}}");
            }
        }
        self.remember_project(project, cx);
        self.reload(cx);
        self.reveal_chat(&chat.id, cx);
        let editor = self.composer.read(cx).editor.clone();
        window.focus(&editor.read(cx).focus_handle(cx), cx);
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(chat) = &self.chat {
            if chat.is_compacting() || self.core.compacting(&chat.id) {
                return;
            }
            if let Err(e) = self.core.chats().stop_with_goal(&chat.id) {
                AppState::set_error(cx, Some(e.to_string()));
            }
        }
        cx.notify();
    }
}
