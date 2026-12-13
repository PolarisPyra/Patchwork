pub(crate) mod engine;
pub(crate) mod models;
pub(crate) mod orb;
mod view;

pub(crate) use view::level_meter;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use gpui::{App, Context, Focusable as _, Task, Window};
use patchwork_client::AppState;
use patchwork_domain::chats::{Chat, MessageStatus, Role};
use crate::chat::host::ChatEvent;
use super::Composer;
use engine::{Audio, Event, Job, Phase};
use unicode_segmentation::UnicodeSegmentation as _;

pub(crate) struct LiveVoiceState {
    pub phase: Phase,
    pub caption: String,
    pub live_level: Option<Arc<AtomicU32>>,
    pub offer_mb: Option<u32>,
    pub installing: bool,
}

struct Turn {
    previous: Option<String>,
    text: String,
    sent: Instant,
    spoken: String,
    observed: usize,
}

enum ReplyState<'a> {
    Pending,
    Active(&'a patchwork_domain::chats::Message),
    Ended,
}

pub(super) struct Session {
    audio: Audio,
    read_only: bool,
    dictate: bool,
    live: bool,
    reading_message: Option<String>,
    chat: Option<String>,
    project: Option<String>,
    waiting: Option<Turn>,
    status: Phase,
    caption: String,
    levels: [f32; 17],
    then: Option<Job>,
    then_read_id: Option<String>,
    _task: Task<()>,
}

impl Composer {
    pub(crate) fn is_live_voice(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| v.live)
            || matches!(self.voice_offer, Some(Job::Conversation))
    }

    pub(crate) fn reading_message_id(&self) -> Option<&str> {
        self.voice
            .as_ref()
            .and_then(|v| v.reading_message.as_deref().or(v.then_read_id.as_deref()))
            .or_else(|| {
                matches!(self.voice_offer, Some(Job::Read(_)))
                    .then_some(self.voice_read_id.as_deref())
                    .flatten()
            })
    }

    pub(crate) fn live_voice_snapshot(&self) -> Option<LiveVoiceState> {
        if let Some(session) = self.voice.as_ref().filter(|v| v.live) {
            return Some(LiveVoiceState {
                phase: session.status,
                caption: session.caption.clone(),
                live_level: Some(Arc::clone(&session.audio.live_level)),
                offer_mb: None,
                installing: session.then.is_some(),
            });
        }
        if matches!(self.voice_offer, Some(Job::Conversation)) {
            return Some(LiveVoiceState {
                phase: Phase::Downloading,
                caption: String::new(),
                live_level: None,
                offer_mb: Some(missing_size(&Job::Conversation)),
                installing: false,
            });
        }
        None
    }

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
        if !installing && self.voice.take().is_some() {
            cx.emit(ChatEvent::VoiceChanged);
        }
        self.dispatch(text, queue, window, cx);
        if let Some(turn) = turn
            && !installing
            && self.host.chat(cx).is_some()
        {
            self.begin_voice(Job::Typed, None, Some(turn), window, cx);
        }
    }

    pub(crate) fn toggle_voice(
        &mut self,
        playback: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.end_voice(cx) {
            return;
        }
        let job = playback.map_or(Job::Conversation, Job::Read);
        self.start_voice_job(job, None, window, cx);
    }

    pub(crate) fn toggle_read_message(
        &mut self,
        id: String,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_message_id() == Some(id.as_str()) {
            self.end_voice(cx);
            return;
        }
        self.voice = None;
        self.voice_offer = None;
        self.voice_read_id = None;
        self.start_voice_job(Job::Read(text), Some(id), window, cx);
    }

    pub(crate) fn end_voice(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.voice.take().is_some()
            | self.voice_offer.take().is_some()
            | self.voice_read_id.take().is_some();
        if had {
            cx.notify();
            cx.emit(ChatEvent::VoiceChanged);
        }
        had
    }

    pub(super) fn dismiss_voice_offer(&mut self, cx: &mut Context<Self>) {
        self.voice_offer = None;
        self.voice_read_id = None;
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    pub(crate) fn toggle_voice_mute(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.voice else {
            return;
        };
        if matches!(session.status, Phase::Speaking | Phase::Synthesizing) {
            session.audio.skip.store(true, Ordering::Relaxed);
            session.audio.muted.store(false, Ordering::Relaxed);
            cx.notify();
            cx.emit(ChatEvent::VoiceChanged);
            return;
        }
        if matches!(session.status, Phase::Waiting) {
            cx.emit(ChatEvent::Stop);
            return;
        }
        let next = !session.audio.muted.load(Ordering::Relaxed);
        session.audio.muted.store(next, Ordering::Relaxed);
        session.status = if next { Phase::Muted } else { Phase::Listening };
        if next {
            session.caption.clear();
            session
                .audio
                .live_level
                .store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    pub(crate) fn interrupt_or_send_voice(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.voice else {
            return;
        };
        match session.status {
            Phase::Speaking | Phase::Synthesizing => {
                session.audio.skip.store(true, Ordering::Relaxed);
                session.audio.muted.store(false, Ordering::Relaxed);
                cx.notify();
                cx.emit(ChatEvent::VoiceChanged);
            }
            Phase::Listening if !session.caption.trim().is_empty() => {
                session.audio.skip.store(true, Ordering::Relaxed);
            }
            Phase::Listening | Phase::Muted | Phase::Waiting => {
                self.toggle_voice_mute(cx);
            }
            _ => {}
        }
    }

    pub(super) fn start_voice_job(
        &mut self,
        job: Job,
        read_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if !missing_packs(&job).is_empty() {
            self.voice_offer = Some(job);
            self.voice_read_id = read_id;
            cx.emit(ChatEvent::VoiceChanged);
            return;
        }
        self.begin_voice(job, read_id, None, window, cx);
    }

    fn begin_voice(
        &mut self,
        job: Job,
        read_id: Option<String>,
        waiting: Option<Turn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dictate = matches!(job, Job::Dictate);
        let live = matches!(job, Job::Conversation);
        let read_only = !matches!(job, Job::Conversation | Job::Dictate);
        let audio = match Audio::start(job, AppState::get(cx).settings.voice.clone()) {
            Ok(audio) => audio,
            Err(error) => {
                AppState::set_error(cx, Some(error.to_string()));
                cx.emit(ChatEvent::VoiceChanged);
                return;
            }
        };
        if !live {
            self.focus(window, cx);
        }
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
            live,
            reading_message: read_id,
            chat: self.host.chat(cx).map(|c| c.id.clone()),
            project: self.host.project(cx).map(|p| p.id.clone()),
            waiting,
            status: Phase::Starting,
            caption: String::new(),
            levels: [0.; 17],
            then: None,
            then_read_id: None,
            _task: task,
        });
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    pub(crate) fn download_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.voice_offer.take() else {
            return;
        };
        let read_id = self.voice_read_id.take();
        let live = matches!(job, Job::Conversation);
        self.begin_voice(Job::Install(missing_packs(&job)), None, None, window, cx);
        if let Some(session) = &mut self.voice {
            session.live = live;
            session.then = Some(job);
            session.then_read_id = read_id;
        }
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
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
                    let read_id = session.then_read_id.take();
                    drop(session);
                    self.begin_voice(job, read_id, None, window, cx);
                    return false;
                }
            }
            Err(error) => AppState::set_error(cx, Some(format!("Voice mode: {error:#}"))),
        }
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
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

pub(super) fn missing_size(job: &Job) -> u32 {
    use models::Pack;
    missing_packs(job)
        .into_iter()
        .map(|pack| match pack {
            Pack::Voices => 320,
            Pack::Recognition => 310,
        })
        .sum()
}

impl Session {
    fn active(&self, composer: &Composer, window: &Window, cx: &App) -> bool {
        let host = &composer.host;
        let same_place = !host.folder_missing(cx)
            && !host.answering(cx)
            && self.chat.as_deref() == host.chat(cx).map(|c| c.id.as_str())
            && self.project.as_deref() == host.project(cx).map(|p| p.id.as_str())
            && host.chat(cx).is_none_or(|c| c.ask().is_none());
        if self.live {
            return same_place;
        }
        if self.reading_message.is_some() {
            return self.chat.as_deref() == host.chat(cx).map(|c| c.id.as_str());
        }
        if self.dictate {
            return window.is_window_active()
                && composer
                    .editor
                    .read(cx)
                    .focus_handle(cx)
                    .is_rendered(window)
                && same_place;
        }
        let editor = composer.editor.read(cx);
        window.is_window_active()
            && editor.focus_handle(cx).is_rendered(window)
            && editor.content.is_empty()
            && composer.attachments.is_empty()
            && same_place
            && !host.has_queued(cx)
            && host
                .chat(cx)
                .is_none_or(|c| self.waiting.is_some() || !c.is_replying())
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
            match turn.reply(chat, self.live)? {
                ReplyState::Pending => {}
                ReplyState::Active(reply) => {
                    let done = reply.status == MessageStatus::Complete;
                    if let Some(chunk) = turn.advance(&reply.text, done) {
                        self.audio.replies.send(Some(chunk))?;
                    }
                    if done {
                        self.audio.replies.send(None)?;
                        self.waiting = None;
                    }
                }
                ReplyState::Ended => {
                    let _ = self.audio.replies.send(None);
                    self.waiting = None;
                }
            }
        }
        let mut changed_ui = false;
        let result = loop {
            let event = match self.audio.events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => break Ok(true),
                Err(TryRecvError::Disconnected) => break Ok(false),
            };
            match event {
                Event::Status(label) => {
                    self.status(label, String::new());
                    changed_ui = true;
                }
                Event::Caption(text) => {
                    self.caption = text;
                    changed_ui = true;
                }
                Event::Speaking(text) => {
                    self.status(Phase::Speaking, text);
                    changed_ui = true;
                }
                Event::Error(message) => break Err(anyhow::anyhow!("{message}")),
                Event::Level(level) => {
                    self.levels.rotate_left(1);
                    if let Some(latest) = self.levels.last_mut() {
                        *latest = level;
                    }
                    if !self.live {
                        cx.notify();
                    }
                }
                Event::Transcript(text) if self.dictate => {
                    composer.editor.update(cx, |field, cx| {
                        let end = field.content.len();
                        let insert = if field.content.is_empty()
                            || field.content.ends_with(char::is_whitespace)
                        {
                            text
                        } else {
                            format!(" {text}")
                        };
                        field.replace(end..end, &insert, window, cx);
                    });
                    composer.focus(window, cx);
                    changed_ui = true;
                    break Ok(false);
                }
                Event::Transcript(text) => {
                    let turn = Turn::new(composer.host.chat(cx), &text);
                    composer.dispatch(text.clone(), false, window, cx);
                    let Some(chat) = composer.host.chat(cx) else {
                        changed_ui = true;
                        break Ok(false);
                    };
                    self.chat = Some(chat.id.clone());
                    self.waiting = Some(turn);
                    self.status(Phase::Waiting, text);
                    changed_ui = true;
                    break Ok(true);
                }
            }
        };
        if changed_ui {
            cx.notify();
            cx.emit(ChatEvent::VoiceChanged);
        }
        result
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

    fn reply<'a>(&self, chat: &'a Chat, live: bool) -> anyhow::Result<ReplyState<'a>> {
        if let Some(i) = chat.messages.iter().rposition(|m| m.role == Role::User)
            && Some(&chat.messages[i].id) != self.previous.as_ref()
        {
            anyhow::ensure!(
                chat.messages[i].text.trim() == self.text,
                "Chat changed during voice input"
            );
            if let Some(reply) = chat.messages.get(i + 1) {
                if reply.role == Role::Assistant
                    && matches!(
                        reply.status,
                        MessageStatus::Streaming | MessageStatus::Complete
                    )
                {
                    return Ok(ReplyState::Active(reply));
                }
                if live {
                    return Ok(ReplyState::Ended);
                }
                anyhow::bail!("Reply stopped");
            }
        }
        anyhow::ensure!(
            self.sent.elapsed() < Duration::from_secs(30),
            "Message was not acknowledged"
        );
        Ok(ReplyState::Pending)
    }
}
