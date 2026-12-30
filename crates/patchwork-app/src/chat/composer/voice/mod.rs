mod aliases;
pub(crate) mod chime;
pub(crate) mod engine;
pub(crate) mod models;
mod view;

pub(crate) use view::{level_meter, spoken_text};

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use gpui::{App, AppContext as _, Context, Focusable as _, Task, Window};
use patchwork_ui::editor::{InputEvent, TextArea};
use patchwork_client::AppState;
use patchwork_client::local::core::Core;
use patchwork_client::local::core::settings::{VoiceCadence, VoiceEngine, VoiceGender};
use patchwork_domain::chats::{Chat, MessageStatus, Role};
use crate::chat::host::ChatEvent;
use super::Composer;
use engine::{Audio, Event, Job, Phase, SpokenChunk};
use patchwork_ui::chat::turn_contents::{Action, action_of, is_running};
use unicode_segmentation::UnicodeSegmentation as _;

struct Turn {
    previous: Option<String>,
    text: String,
    sent: Instant,
    spoken: String,
    observed: usize,
}

/// How long a word takes to come up to full color once it is said.
const WORD_FADE: Duration = Duration::from_millis(150);

/// The words read in a voice preview.
pub(crate) const SAMPLE: &str = "Hi, this is Patchwork. What would you like to work on today?";

/// The voice genders the pickers offer.
pub(crate) const GENDERS: [(VoiceGender, &str); 3] = [
    (VoiceGender::All, "All"),
    (VoiceGender::Female, "Female"),
    (VoiceGender::Male, "Male"),
];

/// The voice cadences the pickers offer.
pub(crate) const CADENCES: [(VoiceCadence, &str); 3] = [
    (VoiceCadence::Natural, "Natural"),
    (VoiceCadence::Calm, "Calm"),
    (VoiceCadence::Crisp, "Crisp"),
];

/// The reply being read aloud, as the words queued to be said, and how far they have been said.
struct Said {
    message: String,
    text: String,
    phrase: Range<usize>,
    at: usize,
    /// Words said within the last `WORD_FADE`, with when they were said.
    fading: Vec<(Range<usize>, Instant)>,
}

/// The words of a reply being read aloud, or cut short, and how far they were said.
pub(crate) struct Spoken<'a> {
    /// The words queued to be said.
    pub(crate) text: &'a str,
    /// How many bytes of `text` have been said.
    pub(crate) at: usize,
    /// Words still coming up to full color, each with how far along it is, from 0 to 1.
    pub(crate) fading: Vec<(Range<usize>, f32)>,
}

impl Said {
    fn new(message: &str) -> Self {
        Self {
            message: message.to_owned(),
            text: String::new(),
            phrase: 0..0,
            at: 0,
            fading: Vec::new(),
        }
    }

    /// Lights the words up to `at`, fading them in from now.
    fn light(&mut self, at: usize) -> bool {
        if at <= self.at {
            return false;
        }
        let now = Instant::now();
        self.fading.retain(|(_, since)| now - *since < WORD_FADE);
        self.fading.push((self.at..at, now));
        self.at = at;
        true
    }

    /// The words of a reply that stopped before it was all said; None when it was said through.
    fn cut_short(self) -> Option<(String, String, usize)> {
        let rest = self.text.get(self.at..)?;
        let unsaid = rest.chars().any(char::is_alphanumeric);
        unsaid.then_some((self.message, self.text, self.at))
    }

    /// Moves on to `line`, the next phrase played; false when it is not in the queued words.
    fn begin(&mut self, line: &str) -> bool {
        let from = self.phrase.end.min(self.text.len());
        let Some(found) = self.text[from..].find(line) else {
            return false;
        };
        let start = from + found;
        self.phrase = start..start + line.len();
        let first = self.word_end(0.);
        self.at = self.at.max(start);
        self.light(first);
        true
    }

    /// Follows playback `through` the current phrase (0 to 1); true when another word was reached.
    fn reach(&mut self, through: f32) -> bool {
        let at = self.word_end(through);
        self.light(at)
    }

    /// The end of the word playback is in, `through` the current phrase.
    fn word_end(&self, through: f32) -> usize {
        let Some(line) = self.text.get(self.phrase.clone()) else {
            return self.at;
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a byte offset into one short phrase, from a fraction clamped to 0..=1"
        )]
        let target = (line.len() as f32 * through.clamp(0., 1.)) as usize;
        line.split_word_bound_indices()
            .map(|(i, word)| i + word.len())
            .find(|&end| end > target)
            .map_or(self.phrase.end, |end| self.phrase.start + end)
    }
}

/// The dictation arrow's menu: whether it is open, and the language list beside it.
#[derive(Default)]
pub(super) struct DictationMenu {
    open: bool,
    languages: Option<LanguagePicker>,
}

/// The open language list: its search field, the row the arrow keys are on, and its scroll.
struct LanguagePicker {
    search: gpui::Entity<TextArea>,
    highlight: usize,
    scroll: gpui::ScrollHandle,
    _edits: gpui::Subscription,
    _keys: gpui::Subscription,
}

enum ReplyState<'a> {
    Pending,
    Active(&'a patchwork_domain::chats::Message),
    Ended,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "what kind of session it is and the state of its microphone are separate facts"
)]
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
    said: Option<Said>,
    /// The microphones that can be picked during a call, found once it starts.
    inputs: Vec<String>,
    /// Whether the call's microphone listens only while it is held down.
    hold: bool,
    /// Whether the user has the microphone to talk, in a call that holds to record.
    talking: bool,
    /// When the microphone was last pressed, until it is let go.
    pressed: Option<Instant>,
    /// Whether the call has made its starting sound, and so makes one when it ends.
    greeted: bool,
    /// Whether the microphone has given only silence for a while.
    silent: bool,
    /// Whether replies are spoken, or only written, for the rest of the call.
    speak_replies: bool,
    /// What the agent was last said to be doing in this turn, its wording, and when, before replying.
    doing: Option<(Action, &'static str, Instant)>,
    /// Counter used to rotate natural phrasing for status asides.
    doing_step: usize,
    /// Set for active live voice calls so dropping the session clears Core's voice-call prompt state.
    live_core: Option<Arc<Core>>,
    _task: Task<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(core) = &self.live_core {
            core.clear_voice_call();
        }
    }
}

/// How long the microphone has to be held before letting go sends the turn; a shorter tap
/// leaves it on until it is tapped again.
const HOLD: Duration = Duration::from_millis(200);
/// How long the agent works on a turn before the call says what it is doing.
const NARRATE_AFTER: Duration = Duration::from_secs(2);
/// The least time between two remarks on what the agent is doing.
const NARRATE_EVERY: Duration = Duration::from_secs(6);

/// What a call says the agent is doing while it works before replying.
fn doing(action: Action, step: usize) -> &'static str {
    let variants: &[&str] = match action {
        Action::Read => &[
            "Checking the files",
            "Looking at the code",
            "Reading through the files",
        ],
        Action::Search => &[
            "Searching the codebase",
            "Looking through the repo",
            "Tracking that down",
        ],
        Action::Command => &[
            "Running that now",
            "Running a quick command",
            "Checking the output",
        ],
        Action::Edit => &[
            "Making those edits",
            "Updating the files",
            "Applying the changes",
        ],
        Action::Web => &["Checking online", "Looking that up"],
        Action::Agent => &["Checking with a helper", "Handing part of this off"],
        Action::Skill => &["Loading a skill", "Pulling in a skill"],
        Action::Other => &["Working on it", "Still on it", "One moment"],
    };
    variants[step % variants.len()]
}

impl Session {
    /// Gives the user the microphone, speaking over or stopping the agent if it has the turn.
    fn start_talking(&mut self, cx: &mut Context<Composer>) {
        self.talking = true;
        match self.status {
            Phase::Speaking | Phase::Synthesizing => self.audio.skip.store(true, Ordering::Relaxed),
            Phase::Waiting => cx.emit(ChatEvent::Stop),
            _ => {}
        }
        self.audio.holding.store(true, Ordering::Relaxed);
        self.audio.muted.store(false, Ordering::Relaxed);
        if self.status == Phase::Muted {
            self.status = Phase::Listening;
        }
    }

    /// Takes the microphone back, which sends what the user said.
    fn stop_talking(&mut self) {
        self.talking = false;
        self.audio.holding.store(false, Ordering::Relaxed);
        self.audio.muted.store(true, Ordering::Relaxed);
        self.audio
            .live_level
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
    }

    /// Whether this call listens only while the microphone is held, and whether it is now.
    pub(in crate::chat::composer) fn holds_to_record(&self) -> (bool, bool) {
        (self.hold, self.talking)
    }

    /// Whether this is a live conversation, rather than dictation or a reply read aloud.
    pub(in crate::chat::composer) fn is_live(&self) -> bool {
        self.live
    }

    /// Whether replies are spoken in this call, rather than only written.
    pub(in crate::chat::composer) fn speaks_replies(&self) -> bool {
        self.speak_replies
    }

    /// Lets go of the reply being waited on, so nothing more of it is spoken.
    fn drop_turn(&mut self) {
        if self.waiting.take().is_some() {
            let _ = self.audio.replies.send(None);
        }
        self.doing = None;
    }

    /// Waits on the reply to `text`, a message typed and sent during the call.
    fn typed(&mut self, turn: Turn, chat: Option<String>, text: String) {
        self.drop_turn();
        if matches!(self.status, Phase::Speaking | Phase::Synthesizing) {
            self.audio.skip.store(true, Ordering::Relaxed);
        }
        self.audio.typed.store(true, Ordering::Relaxed);
        self.chat = chat;
        self.waiting = Some(turn);
        self.silent = false;
        self.status(Phase::Waiting, text);
    }

    /// Says what the agent is doing, when it has worked a while on `reply` without a word.
    fn narrate(&mut self, reply: &patchwork_domain::chats::Message) -> anyhow::Result<()> {
        let Some(turn) = &self.waiting else {
            return Ok(());
        };
        if !turn.spoken.is_empty() || turn.sent.elapsed() < NARRATE_AFTER {
            return Ok(());
        }
        let Some(action) = reply
            .tools
            .iter()
            .rev()
            .find(|t| is_running(t))
            .map(|t| action_of(t))
        else {
            return Ok(());
        };
        let fresh = self
            .doing
            .is_none_or(|(last, _, at)| last != action && at.elapsed() >= NARRATE_EVERY);
        if !fresh {
            return Ok(());
        }
        let line = doing(action, self.doing_step);
        self.doing_step = self.doing_step.wrapping_add(1);
        self.doing = Some((action, line, Instant::now()));
        if self.speak_replies && matches!(self.status, Phase::Waiting | Phase::Synthesizing) {
            self.audio
                .replies
                .send(Some(SpokenChunk::aside(format!("{line}."))))?;
        }
        Ok(())
    }

    /// What the agent is doing, while the call waits on its reply and has said so.
    pub(in crate::chat::composer) fn doing(&self) -> Option<&'static str> {
        self.doing
            .filter(|_| self.waiting.is_some())
            .map(|(_, line, _)| line)
    }

    /// Whether the microphone has given only silence for a while.
    pub(in crate::chat::composer) fn is_silent(&self) -> bool {
        self.silent
    }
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

    /// What a live conversation is doing, while one runs or waits on its download.
    /// The words of message `id` queued to be read aloud, and how many bytes of them have been
    /// said, while it is being read.
    ///
    /// A reply cut short by the user keeps its unsaid words, so they stay dim afterwards.
    pub(crate) fn spoken(&self, id: &str) -> Option<Spoken<'_>> {
        let live = self
            .voice
            .as_ref()
            .and_then(|v| v.said.as_ref())
            .filter(|said| said.message == id);
        if let Some(said) = live {
            let now = Instant::now();
            let fading = said
                .fading
                .iter()
                .filter_map(|(words, since)| {
                    let along = (now - *since).as_secs_f32() / WORD_FADE.as_secs_f32();
                    (along < 1.).then(|| (words.clone(), along))
                })
                .collect();
            return Some(Spoken {
                text: &said.text,
                at: said.at,
                fading,
            });
        }
        self.voice_cut.peek(id).map(|(text, at)| Spoken {
            text,
            at: *at,
            fading: Vec::new(),
        })
    }

    /// Keeps the unsaid words of `said` dim when it stopped before it was all said.
    fn keep_cut(&mut self, said: Option<Said>) {
        if let Some((id, text, at)) = said.and_then(Said::cut_short) {
            self.voice_cut.put(id, (text, at));
        }
    }

    /// The message being read aloud, while one is.
    pub(crate) fn spoken_message(&self) -> Option<&str> {
        self.voice
            .as_ref()
            .and_then(|v| v.said.as_ref())
            .map(|said| said.message.as_str())
    }

    /// Opens or closes the dictation arrow's menu; closing it closes its language list too.
    pub(super) fn show_dictation_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.dictation_menu.open = open;
        if !open {
            self.dictation_menu.languages = None;
        }
        cx.notify();
    }

    /// Opens the language list beside the dictation menu with its search field focused, or
    /// closes it.
    pub(super) fn show_languages(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open {
            self.dictation_menu.languages = None;
            cx.notify();
            return;
        }
        if self.dictation_menu.languages.is_some() {
            return;
        }
        let search = cx.new(|cx| TextArea::input(cx).placeholder("Search languages"));
        let edits = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(picker) = this.dictation_menu.languages.as_mut()
            {
                picker.highlight = 0;
                picker.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        // The field's own keys would move its caret or close the popover; while it has focus,
        // the arrows walk the list, Enter picks, and Escape clears the search, then closes.
        let field = search.focus_handle(cx);
        let composer = cx.entity().downgrade();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if event.keystroke.modifiers.modified()
                || !matches!(key, "up" | "down" | "enter" | "escape")
                || !field.is_focused(window)
            {
                return;
            }
            cx.stop_propagation();
            let key = key.to_owned();
            _ = composer.update(cx, |c, cx| c.language_key(&key, window, cx));
        });
        let chosen = AppState::get(cx).settings.voice.dictation_language.clone();
        let highlight = view::LANGUAGES
            .iter()
            .position(|(code, _)| *code == chosen)
            .unwrap_or_default();
        let scroll = gpui::ScrollHandle::new();
        scroll.scroll_to_item(highlight);
        // The popover focuses itself once this frame is drawn; the field takes focus after it.
        let field = search.clone();
        window.defer(cx, move |window, cx| {
            field.update(cx, |s, cx| s.focus(window, cx));
        });
        self.dictation_menu.languages = Some(LanguagePicker {
            search,
            highlight,
            scroll,
            _edits: edits,
            _keys: keys,
        });
        cx.notify();
    }

    /// Acts on a key pressed in the language search field.
    fn language_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.dictation_menu.languages.as_mut() else {
            return;
        };
        let query = picker.search.read(cx).value();
        let found = view::matching_languages(query);
        match key {
            "up" => picker.highlight = picker.highlight.saturating_sub(1),
            "down" => picker.highlight = (picker.highlight + 1).min(found.len().saturating_sub(1)),
            "enter" => {
                if let Some(&(code, _)) = found.get(picker.highlight) {
                    self.choose_language(code, cx);
                }
                return;
            }
            _ if query.is_empty() => {
                self.show_languages(false, window, cx);
                return;
            }
            _ => {
                picker
                    .search
                    .update(cx, |s, cx| s.set_value("", window, cx));
                picker.highlight = 0;
            }
        }
        picker.scroll.scroll_to_item(picker.highlight);
        cx.notify();
    }

    /// Dictates in `language` from now on and closes the dictation menu.
    pub(super) fn choose_language(&mut self, language: &str, cx: &mut Context<Self>) {
        self.pick_dictation_language(language, cx);
        self.show_dictation_menu(false, cx);
    }

    /// Keeps `language`, a code from the dictation menu's list, as the language to dictate in.
    pub(crate) fn pick_dictation_language(&mut self, language: &str, cx: &mut Context<Self>) {
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        if let Err(error) =
            core.update_settings(|s| language.clone_into(&mut s.voice.dictation_language))
        {
            AppState::set_error(cx, Some(error.to_string()));
        }
        cx.notify();
    }

    /// Listens on `name` for the rest of the call, or the system default when `None`, and keeps
    /// it as the microphone picked in Settings > Voice.
    pub(crate) fn pick_microphone(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if let Some(session) = &self.voice {
            session.audio.mic.pick(name.clone());
        }
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        if let Err(error) = core.update_settings(|s| s.voice.microphone = name) {
            AppState::set_error(cx, Some(error.to_string()));
        }
        AppState::update(cx, AppState::reload_settings);
        cx.notify();
    }

    /// Presses the call's microphone, in a call that holds to record: a press gives the user the
    /// microphone, or takes it back when a tap left it on.
    pub(crate) fn press_live_mic(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.voice.as_mut().filter(|v| v.live && v.hold) else {
            return;
        };
        if session.talking {
            session.stop_talking();
        } else {
            session.start_talking(cx);
            session.pressed = Some(Instant::now());
        }
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    /// Lets go of the call's microphone: after a hold this sends the turn, after a tap the
    /// microphone stays on.
    pub(crate) fn release_live_mic(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.voice.as_mut().filter(|v| v.live && v.hold) else {
            return;
        };
        let held = session.pressed.take().is_some_and(|at| at.elapsed() > HOLD);
        if held && session.talking {
            session.stop_talking();
            cx.notify();
            cx.emit(ChatEvent::VoiceChanged);
        }
    }

    /// Turns holding the microphone to talk on or off, for this call and the ones after it.
    pub(crate) fn toggle_hold_to_record(&mut self, cx: &mut Context<Self>) {
        let hold = !AppState::get(cx).settings.voice.hold_to_record;
        let core = std::sync::Arc::clone(AppState::get(cx).core());
        if let Err(error) = core.update_settings(|s| s.voice.hold_to_record = hold) {
            AppState::set_error(cx, Some(error.to_string()));
        }
        AppState::update(cx, AppState::reload_settings);
        if let Some(session) = self.voice.as_mut().filter(|v| v.live) {
            session.hold = hold;
            session.talking = false;
            session.pressed = None;
            session.audio.holding.store(false, Ordering::Relaxed);
            session.audio.muted.store(hold, Ordering::Relaxed);
            if matches!(session.status, Phase::Listening | Phase::Muted) {
                session.status = if hold { Phase::Muted } else { Phase::Listening };
                session.caption.clear();
            }
        }
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    /// Speaks replies for the rest of the call, or only writes them, stopping one being spoken.
    pub(crate) fn toggle_spoken_replies(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.voice.as_mut().filter(|v| v.live) else {
            return;
        };
        session.speak_replies = !session.speak_replies;
        if !session.speak_replies && matches!(session.status, Phase::Speaking | Phase::Synthesizing)
        {
            session.audio.skip.store(true, Ordering::Relaxed);
        }
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    pub(super) fn send_with_voice(
        &mut self,
        text: String,
        queue: bool,
        working: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A message typed during a call is answered as if it were said.
        if self
            .voice
            .as_ref()
            .is_some_and(|v| v.live && v.then.is_none())
        {
            let turn = Turn::new(self.host.chat(cx), &text);
            self.dispatch(text.clone(), queue, window, cx);
            let chat = self.host.chat(cx).map(|c| c.id.clone());
            if let Some(session) = self.voice.as_mut()
                && !queue
            {
                if let Some(core) = &session.live_core {
                    core.set_voice_call(chat.clone());
                }
                session.typed(turn, chat, text);
            }
            cx.notify();
            cx.emit(ChatEvent::VoiceChanged);
            return;
        }
        let settings = &AppState::get(cx).settings;
        let read = settings.voice.enabled
            && settings.voice.read_typed_replies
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
        if !AppState::get(cx).settings.voice.enabled {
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
        if !AppState::get(cx).settings.voice.enabled {
            return;
        }
        self.voice = None;
        self.voice_offer = None;
        self.voice_read_id = None;
        self.start_voice_job(Job::Read(text), Some(id), window, cx);
    }

    pub(crate) fn end_voice(&mut self, cx: &mut Context<Self>) -> bool {
        let mut session = self.voice.take();
        let had = session.is_some();
        if session.as_ref().is_some_and(|s| s.live && s.greeted) {
            chime::Chime::End.play(&AppState::get(cx).settings.voice);
        }
        self.keep_cut(session.as_mut().and_then(|s| s.said.take()));
        let had = had | self.voice_offer.take().is_some() | self.voice_read_id.take().is_some();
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
        self.toggle_live_mic(cx);
    }

    /// Turns the call's microphone off or back on, leaving whatever the agent is saying alone.
    pub(crate) fn toggle_live_mic(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.voice else {
            return;
        };
        let next = !session.audio.muted.load(Ordering::Relaxed);
        session.audio.muted.store(next, Ordering::Relaxed);
        if matches!(session.status, Phase::Listening | Phase::Muted) {
            session.status = if next { Phase::Muted } else { Phase::Listening };
        }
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
        let voice = &AppState::get(cx).settings.voice;
        if !missing_packs(&job, voice.engine, &voice.dictation_language).is_empty() {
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
        // Drop any prior session before updating Core's live voice-call state.
        self.voice = None;
        let dictate = matches!(job, Job::Dictate(_));
        let live = matches!(job, Job::Conversation);
        let said = match (&job, &read_id) {
            (Job::Read(text), Some(id)) => Some(Said {
                text: engine::prose(text),
                ..Said::new(id)
            }),
            _ => None,
        };
        let read_only = !matches!(job, Job::Conversation | Job::Dictate(_));
        let hold = live && AppState::get(cx).settings.voice.hold_to_record;
        let audio = match Audio::start(job, AppState::get(cx).settings.voice.clone()) {
            Ok(audio) => audio,
            Err(error) => {
                AppState::set_error(cx, Some(error.to_string()));
                cx.emit(ChatEvent::VoiceChanged);
                return;
            }
        };
        let chat = self.host.chat(cx).map(|c| c.id.clone());
        let live_core = live.then(|| {
            let core = Arc::clone(AppState::get(cx).core());
            core.set_voice_call(chat.clone());
            core
        });
        // A call keeps the draft focused too, so a message can be typed instead of said.
        self.focus(window, cx);
        if live {
            self.refresh_voice_inputs(cx);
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
            chat,
            project: self.host.project(cx).map(|p| p.id.clone()),
            waiting,
            status: Phase::Starting,
            caption: String::new(),
            levels: [0.; 17],
            then: None,
            then_read_id: None,
            said,
            inputs: Vec::new(),
            hold,
            talking: false,
            pressed: None,
            greeted: false,
            silent: false,
            speak_replies: true,
            doing: None,
            doing_step: 0,
            live_core,
            _task: task,
        });
        cx.notify();
        cx.emit(ChatEvent::VoiceChanged);
    }

    /// Refreshes the list of available microphones on a background thread for an active call.
    pub(super) fn refresh_voice_inputs(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let inputs = cx
                .background_executor()
                .spawn(async { engine::devices().0 })
                .await;
            let _ = this.update(cx, |composer, cx| {
                if let Some(session) = &mut composer.voice
                    && session.inputs != inputs
                {
                    session.inputs = inputs;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn download_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.voice_offer.take() else {
            return;
        };
        let read_id = self.voice_read_id.take();
        let live = matches!(job, Job::Conversation);
        let voice = &AppState::get(cx).settings.voice;
        let packs = missing_packs(&job, voice.engine, &voice.dictation_language);
        self.begin_voice(Job::Install(packs), None, None, window, cx);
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
                if session.live && session.greeted {
                    // A question or approval from the agent pauses the call until it is answered.
                    let host = &self.host;
                    let asked =
                        host.answering(cx) || host.chat(cx).is_some_and(|c| c.ask().is_some());
                    let chime = if asked {
                        chime::Chime::Approval
                    } else {
                        chime::Chime::End
                    };
                    chime.play(&AppState::get(cx).settings.voice);
                }
                let voice = &AppState::get(cx).settings.voice;
                if let Some(job) = session.then.take()
                    && missing_packs(&job, voice.engine, &voice.dictation_language).is_empty()
                    && session.active(self, window, cx)
                {
                    let read_id = session.then_read_id.take();
                    drop(session);
                    self.begin_voice(job, read_id, None, window, cx);
                    return false;
                }
            }
            Err(error) => {
                if session.live {
                    chime::Chime::Lost.play(&AppState::get(cx).settings.voice);
                }
                AppState::set_error(cx, Some(format!("Voice mode: {error:#}")));
            }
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

pub(super) fn missing_packs(
    job: &Job,
    engine: VoiceEngine,
    dictation_language: &str,
) -> Vec<models::Pack> {
    let voice_pack = models::Pack::for_engine(engine);
    let live_asr_pack = if dictation_language == "en" {
        models::Pack::Recognition
    } else {
        models::Pack::Whisper
    };
    let needed: Vec<models::Pack> = match job {
        Job::Conversation => vec![voice_pack, live_asr_pack],
        Job::Read(_) | Job::Typed => vec![voice_pack],
        Job::Dictate(language) if language != "en" => vec![models::Pack::Whisper],
        Job::Test | Job::Dictate(_) => vec![models::Pack::Recognition],
        Job::Install(_) => Vec::new(),
    };
    needed
        .into_iter()
        .filter(|pack| !pack.installed())
        .collect()
}

pub(super) fn missing_size(job: &Job, engine: VoiceEngine, dictation_language: &str) -> u32 {
    missing_packs(job, engine, dictation_language)
        .into_iter()
        .map(models::Pack::download_mb)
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
        if self.chat.is_none()
            && self.waiting.is_some()
            && let Some(chat) = composer.host.chat(cx).map(|c| c.id.clone())
        {
            self.chat = Some(chat.clone());
            if let Some(core) = &self.live_core {
                core.set_voice_call(Some(chat));
            }
        }
        if self.then.is_none() && !self.active(composer, window, cx) {
            return Ok(false);
        }
        if let Some(turn) = &mut self.waiting {
            let Some(chat) = composer.host.chat(cx) else {
                return Ok(turn.sent.elapsed() < Duration::from_secs(30));
            };
            match turn.reply(chat, self.live)? {
                ReplyState::Pending => {}
                ReplyState::Active(reply) => {
                    let done = reply.status == MessageStatus::Complete;
                    let chunk = turn.advance(&reply.text, done);
                    if let Some(chunk) = chunk.filter(|_| self.speak_replies) {
                        let said = self.said.get_or_insert_with(|| Said::new(&reply.id));
                        if said.message != reply.id {
                            *said = Said::new(&reply.id);
                        }
                        said.text.push_str(&chunk);
                        self.audio.replies.send(Some(SpokenChunk::reply(chunk)))?;
                    }
                    if done {
                        self.audio.replies.send(None)?;
                        self.waiting = None;
                        self.doing = None;
                    } else if self.live {
                        self.narrate(reply)?;
                    }
                }
                ReplyState::Ended => self.drop_turn(),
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
                    if matches!(label, Phase::Listening | Phase::Muted) {
                        composer.keep_cut(self.said.take());
                        if self.live {
                            self.greeted = true;
                        }
                    }
                    if label != Phase::Listening {
                        self.silent = false;
                    }
                    self.status(label, String::new());
                    changed_ui = true;
                }
                Event::Notice(message) => {
                    patchwork_ui::push_toast(patchwork_ui::Toast::new(message), window, cx);
                    if self.live {
                        composer.refresh_voice_inputs(cx);
                    }
                }
                Event::Caption(text) => {
                    self.caption = text;
                    changed_ui = true;
                }
                Event::Speaking(text) => {
                    if let Some(said) = &mut self.said {
                        said.begin(&text);
                    }
                    self.status(Phase::Speaking, text);
                    changed_ui = true;
                }
                Event::Progress(through) => {
                    if self.said.as_mut().is_some_and(|said| said.reach(through)) {
                        changed_ui = true;
                    }
                }
                Event::Error(message) => break Err(anyhow::anyhow!("{message}")),
                Event::CutShort => self.drop_turn(),
                Event::Silent(silent) => {
                    self.silent = silent;
                    changed_ui = true;
                }
                Event::Level(level) => {
                    self.levels.rotate_left(1);
                    if let Some(latest) = self.levels.last_mut() {
                        *latest = level;
                    }
                    cx.notify();
                }
                Event::Transcript(raw) if self.dictate => {
                    let aliased = aliases::apply(
                        &raw,
                        &AppState::get(cx).settings.voice.dictation_aliases,
                        self.project.as_deref(),
                    );
                    composer.editor.update(cx, |field, cx| {
                        let end = field.content.len();
                        let prefix = if field.content.is_empty()
                            || field.content.ends_with(char::is_whitespace)
                        {
                            ""
                        } else {
                            " "
                        };
                        let raw_insert = format!("{prefix}{raw}");
                        field.replace(end..end, &raw_insert, window, cx);
                        if aliased != raw {
                            // Keep the raw transcript on the undo stack so one Undo reverts alias
                            // replacements without discarding what was spoken.
                            let aliased_insert = format!("{prefix}{aliased}");
                            field.replace(end..end + raw_insert.len(), &aliased_insert, window, cx);
                        }
                    });
                    composer.focus(window, cx);
                    changed_ui = true;
                    break Ok(false);
                }
                Event::Transcript(raw) => {
                    let text = aliases::apply(
                        &raw,
                        &AppState::get(cx).settings.voice.dictation_aliases,
                        self.project.as_deref(),
                    );
                    let turn = Turn::new(composer.host.chat(cx), &text);
                    composer.dispatch(text.clone(), false, window, cx);
                    self.chat = composer.host.chat(cx).map(|c| c.id.clone());
                    if let Some(core) = &self.live_core {
                        core.set_voice_call(self.chat.clone());
                    }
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
        let (remaining, offset) = if let Some(rest) = text.strip_prefix(&self.spoken) {
            (rest, self.spoken.len())
        } else if self.spoken.len() >= 2
            && text.len() >= self.spoken.len()
            && text.is_char_boundary(self.spoken.len())
        {
            let common = self
                .spoken
                .bytes()
                .zip(text.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            if common + 4 >= self.spoken.len() {
                (&text[self.spoken.len()..], self.spoken.len())
            } else {
                return None;
            }
        } else {
            return None;
        };
        let length = if done {
            remaining.len()
        } else {
            let paragraph_end = remaining.rfind("\n\n").map_or(0, |i| i + 2);
            let sentence_end = remaining
                .split_sentence_bound_indices()
                .last()
                .map_or(0, |(i, _)| i);
            let complete = paragraph_end.max(sentence_end);
            let pending = &remaining[complete..];
            if self.spoken.is_empty() && complete == 0 {
                engine::phrase_break(pending).unwrap_or_default()
            } else {
                complete + engine::long_phrase_break(pending).unwrap_or_default()
            }
        };
        let chunk = &remaining[..length];
        text[..offset + length].clone_into(&mut self.spoken);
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
