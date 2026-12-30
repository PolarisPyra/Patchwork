//! The debug log: what is recorded, for which agent, and writing it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{LazyLock, OnceLock};

use regex::{Regex, RegexBuilder};

use crate::platform::now_ms;
use crate::providers::core::AgentKind;

use super::CHAT_LOG;
use patchwork_domain::logging::{LogLevel, LoggingSettings};
use super::files::LogFile;
use super::format::render;

/// The agent logs, `agent-<agent>.log`, with `agents.log` for records from no agent. A record
/// about a chat goes to its chat log too.
pub static AGENT_LOG: DebugLog = DebugLog::new("agents.log");

/// The window's errors and warnings, `window.log`.
pub static WINDOW_LOG: DebugLog = DebugLog::new("window.log");

/// `imports.log`: where each scan looked, what it found, what it skipped and why, and what an
/// import added. Written with `import::ilog!`.
pub static IMPORT_LOG: DebugLog = DebugLog::new("imports.log");

/// `themes.log`: each color scheme, animated background and background picture
/// added, written by a chat, reset or deleted, and each file that cannot be read or written.
pub static THEME_LOG: DebugLog = DebugLog::new("themes.log");

pub static GIT_LOG: DebugLog = DebugLog::new("git.log");

/// How much `main.log` records. The desktop shell's logger checks it for every message, since
/// the logger sets the `log` crate's own maximum when it starts.
static APP_LEVEL: AtomicU8 = AtomicU8::new(LogLevel::Info as u8);

/// Follows the setting for `main.log`.
pub(super) fn set_app_level(level: LogLevel) {
    APP_LEVEL.store(level as u8, Ordering::Relaxed);
    log::set_max_level(match level {
        LogLevel::Off => log::LevelFilter::Off,
        LogLevel::Error => log::LevelFilter::Error,
        LogLevel::Warning => log::LevelFilter::Warn,
        LogLevel::Info => log::LevelFilter::Info,
        LogLevel::Debug => log::LevelFilter::Debug,
        LogLevel::Trace => log::LevelFilter::Trace,
    });
}

/// Whether `main.log` records a message at `level`.
pub(super) fn app_logs(level: log::Level) -> bool {
    let level = match level {
        log::Level::Error => LogLevel::Error,
        log::Level::Warn => LogLevel::Warning,
        log::Level::Info => LogLevel::Info,
        log::Level::Debug => LogLevel::Debug,
        log::Level::Trace => LogLevel::Trace,
    };
    level as u8 <= APP_LEVEL.load(Ordering::Relaxed)
}

/// Maximum log records buffered per writer thread before new records are dropped instead of
/// growing memory unboundedly.
const QUEUE_CAP: usize = 4096;

#[derive(Debug)]
pub struct DebugLog {
    writer: OnceLock<SyncSender<Record>>,
    level: AtomicU8,
    dropped: AtomicU64,
    /// The log's file in the launch's folder, for records from no agent.
    file: &'static str,
}

/// What a record carries, made into text on the writer thread.
#[derive(Debug, Clone)]
pub enum Data {
    /// A line an agent sent or printed, in full.
    Line(String),
    /// A line an agent sent or printed, as an outline unless it reports an error.
    Outline(String),
    Text(String),
}

pub(super) struct Record {
    pub(super) at: u64,
    pub(super) level: LogLevel,
    pub(super) file: &'static str,
    pub(super) event: &'static str,
    pub(super) source: Source,
    pub(super) data: Data,
}

/// Where a record comes from: the agent, its process, and the chat and reply it works on.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub agent: Option<AgentKind>,
    pub pid: Option<u32>,
    pub chat: Option<String>,
    pub message: Option<String>,
}

impl Source {
    pub fn agent(agent: AgentKind, pid: u32, chat: &str, message: Option<&str>) -> Self {
        Self {
            agent: Some(agent),
            pid: Some(pid),
            chat: Some(chat.into()),
            message: message.map(String::from),
        }
    }
}

/// Each agent's log in the launch's folder.
fn agent_file(agent: AgentKind) -> &'static str {
    static FILES: OnceLock<HashMap<AgentKind, &'static str>> = OnceLock::new();
    FILES.get_or_init(|| {
        AgentKind::ALL
            .into_iter()
            .map(|kind| {
                let file = format!("agent-{}.log", kind.identity().id);
                (kind, &*Box::leak(file.into_boxed_str()))
            })
            .collect()
    })[&agent]
}

impl LaunchLog for DebugLog {
    fn init(&self, session: &Path) {
        let (tx, rx) = mpsc::sync_channel::<Record>(QUEUE_CAP);
        if self.writer.set(tx).is_err() {
            return;
        }
        let dir = session.to_path_buf();
        std::thread::spawn(move || {
            let mut files: HashMap<&'static str, LogFile> = HashMap::new();
            // Waits for a record, writes it and every one queued behind it, then flushes.
            while let Ok(record) = rx.recv() {
                write_record(&dir, &mut files, record);
                while let Ok(record) = rx.try_recv() {
                    write_record(&dir, &mut files, record);
                }
                files.values_mut().for_each(LogFile::flush);
            }
        });
    }

    fn set_level(&self, level: LogLevel) {
        self.level.store(level as u8, Ordering::Relaxed);
    }
}

impl DebugLog {
    const fn new(file: &'static str) -> Self {
        Self {
            writer: OnceLock::new(),
            level: AtomicU8::new(LogLevel::Off as u8),
            dropped: AtomicU64::new(0),
            file,
        }
    }

    /// How many records were dropped because the writer queue was full.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Whether a record at `level` is written.
    pub fn logs(&self, level: LogLevel) -> bool {
        level != LogLevel::Off && level as u8 <= self.level.load(Ordering::Relaxed)
    }

    /// Logs `data` at `level`, and to the log of the chat it is about, if any, at that log's own
    /// level. `event` names what happened, or is empty for a plain message.
    pub fn write(&self, level: LogLevel, event: &'static str, source: &Source, data: Data) {
        if source.chat.is_some() && CHAT_LOG.logs(level) {
            CHAT_LOG.write(level, event, source, data.clone());
        }
        self.send(level, event, source, data);
    }

    /// Logs the message `text` at `level`.
    pub fn text(&self, level: LogLevel, text: String) {
        self.send(level, "", &Source::default(), Data::Text(text));
    }

    /// Logs how `what` went, and hands `done` on: at Info when it worked, and at Error with the
    /// reason when it did not.
    ///
    /// # Errors
    ///
    /// Returns the error in `done`.
    pub fn outcome<T, E: std::fmt::Display>(&self, what: &str, done: Result<T, E>) -> Result<T, E> {
        match &done {
            Ok(_) => self.text(LogLevel::Info, what.to_string()),
            Err(e) => self.text(LogLevel::Error, format!("{what} failed: {e}")),
        }
        done
    }

    /// Logs `data` at `level` to this log alone.
    fn send(&self, level: LogLevel, event: &'static str, source: &Source, data: Data) {
        if !self.logs(level) {
            return;
        }
        if let Some(tx) = self.writer.get()
            && matches!(
                tx.try_send(Record {
                    at: now_ms(),
                    level,
                    file: source.agent.map_or(self.file, agent_file),
                    event,
                    source: source.clone(),
                    data,
                }),
                Err(TrySendError::Full(_))
            )
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Logs a line an agent sent or printed: in full at Trace, as an outline at Debug, and
    /// below that only when it may report an error. The chat's log takes it the same way at its
    /// own level. Copies the line only when it is logged.
    pub fn line(&self, event: &'static str, source: &Source, line: &str) {
        let mut error_hint = None;
        self.line_with(event, source, line, || {
            *error_hint.get_or_insert_with(|| may_report_error(line))
        });
    }

    /// Logs a line an agent sent or printed using an already-evaluated structural error check
    /// instead of scanning the raw line text.
    pub fn line_checked(&self, event: &'static str, source: &Source, line: &str, is_error: bool) {
        self.line_with(event, source, line, || is_error);
    }

    fn line_with(
        &self,
        event: &'static str,
        source: &Source,
        line: &str,
        mut has_error: impl FnMut() -> bool,
    ) {
        if let Some((level, data)) = line_record(|level| self.logs(level), line, &mut has_error) {
            self.send(level, event, source, data);
        }
        if source.chat.is_some()
            && let Some((level, data)) =
                line_record(|level| CHAT_LOG.logs(level), line, &mut has_error)
        {
            CHAT_LOG.write(level, event, source, data);
        }
    }
}

/// How a log at the levels `logs` accepts records an agent's line, if at all.
fn line_record(
    logs: impl Fn(LogLevel) -> bool,
    line: &str,
    has_error: &mut impl FnMut() -> bool,
) -> Option<(LogLevel, Data)> {
    if logs(LogLevel::Trace) {
        Some((LogLevel::Trace, Data::Line(line.into())))
    } else if logs(LogLevel::Debug) {
        Some((LogLevel::Debug, Data::Outline(line.into())))
    } else if logs(LogLevel::Error) && has_error() {
        Some((LogLevel::Error, Data::Outline(line.into())))
    } else {
        None
    }
}

fn contains_ascii_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

/// ASCII case-insensitive matcher for `"error"` or `"fail"`.
static ERROR_HINT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    RegexBuilder::new("error|fail")
        .case_insensitive(true)
        .unicode(false)
        .build()
        .ok()
});

/// A quick check before a line is sent to be logged at Error; the writer checks it properly.
#[must_use]
pub fn may_report_error(line: &str) -> bool {
    if let Some(re) = ERROR_HINT.as_ref() {
        return re.is_match(line);
    }
    let bytes = line.as_bytes();
    contains_ascii_ignore_case(bytes, b"error") || contains_ascii_ignore_case(bytes, b"fail")
}

fn write_record(dir: &Path, files: &mut HashMap<&'static str, LogFile>, record: Record) {
    let file = record.file;
    if let Some(line) = render(record) {
        files
            .entry(file)
            .or_insert_with(|| LogFile::new(dir.join(file)))
            .append(&line);
    }
}

/// A log written to the launch's folder at the level set for it in Settings → General → Logs.
pub(super) trait LaunchLog {
    /// Starts the log's writer thread in `session`, the launch's folder.
    fn init(&self, session: &Path);
    /// Follows the setting.
    fn set_level(&self, level: LogLevel);
}

/// Every log but `main.log`, which the desktop shell writes, with its level in `levels`. A new
/// log is a row here, its field in `LoggingSettings`, and its row in Settings → General → Logs.
fn launch_logs(levels: &LoggingSettings) -> [(&'static dyn LaunchLog, LogLevel); 6] {
    [
        (&AGENT_LOG, levels.agents),
        (&WINDOW_LOG, levels.window),
        (&IMPORT_LOG, levels.imports),
        (&THEME_LOG, levels.themes),
        (&GIT_LOG, levels.git),
        (&CHAT_LOG, levels.chats),
    ]
}

/// Starts every log in `session`, this launch's folder, at the levels set. Called once when the
/// server opens.
pub fn start(session: &Path, levels: &LoggingSettings) {
    for (log, _) in launch_logs(levels) {
        log.init(session);
    }
    follow(levels);
}

/// Sets how much each log records.
pub fn follow(levels: &LoggingSettings) {
    for (log, level) in launch_logs(levels) {
        log.set_level(level);
    }
    set_app_level(levels.app);
}
