pub(crate) mod engine;
pub(crate) mod models;
mod view;

pub(crate) use view::level_meter;

use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use gpui::{App, Context, Focusable as _, Task, Window};
use patchwork_client::AppState;
use patchwork_domain::chats::{Chat, MessageStatus, Role};
use super::Composer;
use engine::{Audio, Event, Job, Phase};
use unicode_segmentation::UnicodeSegmentation as _;

struct Turn {
    previous: Option<String>,
    text: String,
    sent: Instant,
    spoken: String,
    observed: usize,
}

pub(super) struct Session {
    audio: Audio,
    read_only: bool,
    dictate: bool,
    chat: Option<String>,
    project: Option<String>,
    waiting: Option<Turn>,
    status: Phase,
    caption: String,
    levels: [f32; 17],
    then: Option<Job>,
    _task: Task<()>,
}

impl Composer {
    pub(super) fn send_with_voice(
        &mut self,
        text: String,
        queue: bool,
        working: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = &AppState::get(cx).settings;
        let read = settings.voice.read_typed_replies
            && !working
            && !queue
            && self.host.picks_project(cx)
            && !self.host.has_queued(cx);
        let turn = read.then(|| Turn::new(self.host.chat(cx), &text));
        let installing = self.voice.as_ref().is_some_and(|v| v.then.is_some());
        if !installing {
            self.voice = None;
        }
        self.dispatch(text, queue, window, cx);
        if let Some(turn) = turn
            && !installing
            && self.host.chat(cx).is_some()
        {
            self.begin_voice(Job::Typed, Some(turn), window, cx);
        }
    }

    pub(crate) fn toggle_voice(
        &mut self,
        playback: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if self.voice.take().is_some() || self.voice_offer.take().is_some() {
            return;
        }
        let job = playback.map_or(Job::Conversation, Job::Read);
        self.start_voice_job(job, window, cx);
    }

    fn start_voice_job(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if !missing_packs(&job).is_empty() {
            self.voice_offer = Some(job);
            return;
        }
        self.begin_voice(job, None, window, cx);
    }

    fn begin_voice(
        &mut self,
        job: Job,
        waiting: Option<Turn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dictate = matches!(job, Job::Dictate);
        let read_only = !matches!(job, Job::Conversation | Job::Dictate);
        let audio = match Audio::start(job, AppState::get(cx).settings.voice.clone()) {
            Ok(audio) => audio,
            Err(error) => return AppState::set_error(cx, Some(error.to_string())),
        };
        self.focus(window, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(engine::FRAME).await;
                if !matches!(this.update_in(cx, Self::poll_voice), Ok(true)) {
                    break;
                }
            }
        });
        self.voice = Some(Session {
            audio,
            read_only,
            dictate,
            chat: self.host.chat(cx).map(|c| c.id.clone()),
            project: self.host.project(cx).map(|p| p.id.clone()),
            waiting,
            status: Phase::Starting,
            caption: String::new(),
            levels: [0.; 17],
            then: None,
            _task: task,
        });
    }

    pub(super) fn download_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.voice_offer.take() else {
            return;
        };
        self.begin_voice(Job::Install(missing_packs(&job)), None, window, cx);
        if let Some(session) = &mut self.voice {
            session.then = Some(job);
        }
        cx.notify();
    }

    fn poll_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mut session) = self.voice.take() else {
            return false;
        };
        match session.update(self, window, cx) {
            Ok(true) => {
                self.voice = Some(session);
                return true;
            }
            Ok(false) => {
                if let Some(job) = session.then.take()
                    && missing_packs(&job).is_empty()
                    && session.active(self, window, cx)
                {
                    drop(session);
                    self.begin_voice(job, None, window, cx);
                    cx.notify();
                    return false;
                }
            }
            Err(error) => AppState::set_error(cx, Some(format!("Voice mode: {error:#}"))),
        }
        cx.notify();
        false
    }
}

impl Session {
    pub(in crate::chat::composer) fn installing(&self) -> bool {
        self.then.is_some()
    }
}

pub(super) fn missing_packs(job: &Job) -> Vec<models::Pack> {
    let needed: &[models::Pack] = match job {
        Job::Conversation | Job::Test => &[models::Pack::Voices, models::Pack::Recognition],
        Job::Read(_) | Job::Typed => &[models::Pack::Voices],
        Job::Dictate => &[models::Pack::Recognition],
        Job::Install(_) => &[],
    };
    needed
        .iter()
        .copied()
        .filter(|pack| !pack.installed())
        .collect()
}

impl Session {
    fn active(&self, composer: &Composer, window: &Window, cx: &App) -> bool {
        let host = &composer.host;
        let editor = composer.editor.read(cx);
        window.is_window_active()
            && editor.focus_handle(cx).is_rendered(window)
            && editor.content.is_empty()
            && composer.attachments.is_empty()
            && !host.folder_missing(cx)
            && !host.answering(cx)
            && !host.has_queued(cx)
            && self.chat.as_deref() == host.chat(cx).map(|c| c.id.as_str())
            && self.project.as_deref() == host.project(cx).map(|p| p.id.as_str())
            && host
                .chat(cx)
                .is_none_or(|c| c.ask().is_none() && (self.waiting.is_some() || !c.is_replying()))
    }

    fn status(&mut self, label: Phase, caption: String) {
        self.status = label;
        self.caption = caption;
        self.levels.fill(0.);
    }

    fn update(
        &mut self,
        composer: &mut Composer,
        window: &mut Window,
        cx: &mut Context<Composer>,
    ) -> anyhow::Result<bool> {
        if self.then.is_none() && !self.active(composer, window, cx) {
            return Ok(false);
        }
        if let Some(turn) = &mut self.waiting {
            let Some(chat) = composer.host.chat(cx) else {
                return Ok(false);
            };
            if let Some(reply) = turn.reply(chat)? {
                let done = reply.status == MessageStatus::Complete;
                if let Some(chunk) = turn.advance(&reply.text, done) {
                    self.audio.replies.send(Some(chunk))?;
                }
                if done {
                    self.audio.replies.send(None)?;
                    self.waiting = None;
                }
            }
        }
        loop {
            let event = match self.audio.events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => return Ok(true),
                Err(TryRecvError::Disconnected) => return Ok(false),
            };
            cx.notify();
            match event {
                Event::Status(label) => self.status(label, String::new()),
                Event::Caption(text) => self.caption = text,
                Event::Speaking(text) => self.status(Phase::Speaking, text),
                Event::Error(message) => anyhow::bail!("{message}"),
                Event::Level(level) => {
                    self.levels.rotate_left(1);
                    if let Some(latest) = self.levels.last_mut() {
                        *latest = level;
                    }
                }
                Event::Transcript(text) if self.dictate => {
                    composer
                        .editor
                        .update(cx, |field, cx| field.replace(0..0, &text, window, cx));
                    composer.focus(window, cx);
                    return Ok(false);
                }
                Event::Transcript(text) => {
                    let turn = Turn::new(composer.host.chat(cx), &text);
                    composer.dispatch(text.clone(), false, window, cx);
                    let Some(chat) = composer.host.chat(cx) else {
                        return Ok(false);
                    };
                    self.chat = Some(chat.id.clone());
                    self.waiting = Some(turn);
                    self.status(Phase::Waiting, text);
                    return Ok(true);
                }
            }
        }
    }
}

impl Turn {
    fn new(chat: Option<&Chat>, text: &str) -> Self {
        Self {
            previous: chat
                .and_then(|c| c.messages.iter().rfind(|m| m.role == Role::User))
                .map(|m| m.id.clone()),
            text: text.to_owned(),
            sent: Instant::now(),
            spoken: String::new(),
            observed: 0,
        }
    }

    fn advance(&mut self, markdown: &str, done: bool) -> Option<String> {
        if !done && self.observed == markdown.len() {
            return None;
        }
        self.observed = markdown.len();
        let text = engine::prose(markdown);
        let remaining = text.strip_prefix(&self.spoken)?;
        let length = if done {
            remaining.len()
        } else {
            let complete = remaining.split_sentence_bound_indices().last()?.0;
            let pending = &remaining[complete..];
            complete + engine::phrase_break(pending).unwrap_or_default()
        };
        let chunk = &remaining[..length];
        self.spoken.push_str(chunk);
        (!chunk.trim().is_empty()).then(|| chunk.to_owned())
    }

    fn reply<'a>(
        &self,
        chat: &'a Chat,
    ) -> anyhow::Result<Option<&'a patchwork_domain::chats::Message>> {
        if let Some(i) = chat.messages.iter().rposition(|m| m.role == Role::User)
            && Some(&chat.messages[i].id) != self.previous.as_ref()
        {
            anyhow::ensure!(
                chat.messages[i].text.trim() == self.text,
                "Chat changed during voice input"
            );
            if let Some(reply) = chat.messages.get(i + 1) {
                anyhow::ensure!(
                    reply.role == Role::Assistant
                        && matches!(
                            reply.status,
                            MessageStatus::Streaming | MessageStatus::Complete
                        ),
                    "Reply stopped"
                );
                return Ok(Some(reply));
            }
        }
        anyhow::ensure!(
            self.sent.elapsed() < Duration::from_secs(30),
            "Message was not acknowledged"
        );
        Ok(None)
    }
}
