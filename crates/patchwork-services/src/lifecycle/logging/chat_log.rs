//! Each chat's own log, `chat-<chat id>.log` in the launch's folder, beside its other logs:
//! what the agent was sent and did, each reply's end, and the agent's own traffic, at the level
//! set for Chats in Settings → General → Logs.
//!
//! Only a chat with a problem gets its file. Its lines are held in memory, the newest
//! `HELD_BYTES`, until it logs a warning or an error, and from then on are written as they come.
//! Its Open logs writes the file too, with the chat's report at the top (see `report`), so one
//! file per chat holds all there is to send. A file past `MAX_BYTES` drops its oldest lines, and
//! a chat used over several launches has a file in each.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::Duration;

use crate::platform::files::paths::home_dir;
use crate::platform::{Error, now_ms};

use patchwork_domain::logging::LogLevel;
use super::files::{CHAT_PREFIX, sessions};
use super::format::render;
use super::{Data, LaunchLog, Record, Source};

/// A chat's file past this drops its oldest log lines, down to half.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// How much is held of a chat without a problem: its newest lines.
const HELD_BYTES: usize = 256 * 1024;

/// How much is held of all chats without a problem; past it, the chats logged to least lately
/// let go of theirs, so a long session that used many chats keeps only the recent ones' lines.
const HELD_TOTAL: usize = 2 * 1024 * 1024;

/// Open chat files past this many are closed least-recently-used first, so a long session holds
/// few files open without thrashing active chats.
const MAX_OPEN: usize = 32;

/// Maximum per-chat log files created automatically in a single launch session.
const MAX_FILES: usize = 128;

/// Maximum messages buffered for the chat log writer before new records are dropped.
const QUEUE_CAP: usize = 4096;

/// How long Open logs waits for the writer.
const REPORT_WAIT: Duration = Duration::from_secs(5);

/// The line in a chat's file between its report and its log.
pub(super) const LOG_START: &str = "== Chat log ==";

/// The chats' logs. A record about a chat in the agent log reaches here too, at this log's level.
pub static CHAT_LOG: ChatLog = ChatLog::new();

#[derive(Debug)]
pub struct ChatLog {
    writer: OnceLock<SyncSender<Message>>,
    dir: OnceLock<PathBuf>,
    level: AtomicU8,
    dropped: AtomicU64,
}

enum Message {
    Record(Record),
    /// Writes the chat's file with `report` at the top, and answers with its path.
    Report {
        chat: String,
        report: String,
        done: Sender<Result<PathBuf, Error>>,
    },
    /// Lets go of what is held for a chat that was deleted or archived.
    Forget(String),
}

impl LaunchLog for ChatLog {
    fn init(&self, session: &Path) {
        let (tx, rx) = mpsc::sync_channel::<Message>(QUEUE_CAP);
        if self.writer.set(tx).is_err() {
            return;
        }
        let _ = self.dir.set(session.to_path_buf());
        let mut writer = Writer {
            dir: session.to_path_buf(),
            home: home_dir()
                .map(|home| home.display().to_string())
                .filter(|home| home.len() > 1),
            chats: HashMap::new(),
            held: 0,
            tick: 0,
            files_created: 0,
        };
        std::thread::spawn(move || {
            while let Ok(message) = rx.recv() {
                writer.handle(message);
                while let Ok(message) = rx.try_recv() {
                    writer.handle(message);
                }
                writer.flush();
            }
        });
    }

    fn set_level(&self, level: LogLevel) {
        self.level.store(level as u8, Ordering::Relaxed);
    }
}

impl ChatLog {
    const fn new() -> Self {
        Self {
            writer: OnceLock::new(),
            dir: OnceLock::new(),
            level: AtomicU8::new(LogLevel::Off as u8),
            dropped: AtomicU64::new(0),
        }
    }

    /// How many log records were dropped because the writer queue was full.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Whether a record at `level` is written.
    pub fn logs(&self, level: LogLevel) -> bool {
        level != LogLevel::Off && level as u8 <= self.level.load(Ordering::Relaxed)
    }

    /// Logs `data` at `level` to the log of `source`'s chat; nothing without one.
    pub fn write(&self, level: LogLevel, event: &'static str, source: &Source, data: Data) {
        if source.chat.is_none() || !self.logs(level) {
            return;
        }
        if let Some(tx) = self.writer.get()
            && matches!(
                tx.try_send(Message::Record(Record {
                    at: now_ms(),
                    level,
                    file: "",
                    event,
                    source: source.clone(),
                    data,
                })),
                Err(TrySendError::Full(_))
            )
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Logs a plain message about `chat`.
    pub fn text(&self, level: LogLevel, chat: &str, event: &'static str, text: String) {
        if !self.logs(level) {
            return;
        }
        let source = Source {
            chat: Some(chat.into()),
            ..Source::default()
        };
        self.write(level, event, &source, Data::Text(text));
    }

    /// Lets go of the lines held for `chat` and closes its file, for a chat that was deleted or
    /// archived. Should it log again, it starts afresh.
    pub fn forget(&self, chat: &str) {
        if let Some(tx) = self.writer.get() {
            let _ = tx.send(Message::Forget(chat.into()));
        }
    }

    /// Writes `chat`'s file in this launch's folder with `report` at the top, followed by
    /// `LOG_START` and the chat's log, and returns its path.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat log writer is not started, has stopped, or cannot write the
    /// report file.
    pub fn report(&self, chat: &str, report: String) -> Result<PathBuf, Error> {
        let tx = self.writer.get().ok_or("There are no logs yet")?;
        let (done, answer) = mpsc::channel();
        tx.send(Message::Report {
            chat: chat.into(),
            report,
            done,
        })
        .map_err(|_discarded| "The chat log has stopped".to_string())?;
        answer
            .recv_timeout(REPORT_WAIT)
            .map_err(|_discarded| "The chat log did not answer".to_string())?
    }

    /// `chat`'s files in the kept launches before this one, oldest first.
    #[must_use]
    pub fn earlier(&self, chat: &str) -> Vec<PathBuf> {
        let Some(dir) = self.dir.get() else {
            return Vec::new();
        };
        let Some(root) = dir.parent() else {
            return Vec::new();
        };
        sessions(root)
            .iter()
            .filter(|session| *session != dir)
            .map(|session| log_path(session, chat))
            .filter(|path| path.is_file())
            .collect()
    }
}

/// The log in a chat's file: what follows its report, or all of it without one.
#[must_use]
pub fn log_part(text: &str) -> &str {
    split(text).1
}

/// A chat's file as its report up to and with the `LOG_START` line, if it has one, and its log.
fn split(text: &str) -> (Option<&str>, &str) {
    let marker = format!("\n{LOG_START}\n");
    match text.find(&marker) {
        Some(i) => {
            let (head, log) = text.split_at(i + marker.len());
            (Some(head), log)
        }
        None => (None, text),
    }
}

fn log_path(dir: &Path, chat: &str) -> PathBuf {
    dir.join(format!("{CHAT_PREFIX}{chat}.log"))
}

/// Ids are made by Patchwork, but a name that could leave the folder is never written.
fn valid(chat: &str) -> bool {
    !chat.is_empty() && !chat.contains(['/', '\\', '.'])
}

/// The writer thread's chats, owned by it alone.
struct Writer {
    dir: PathBuf,
    /// The home folder, written as `~` so a chat's file names no user.
    home: Option<String>,
    chats: HashMap<String, Chat>,
    /// The bytes held across `chats`.
    held: usize,
    /// Counts records, so each chat knows when it last logged.
    tick: u64,
    /// Number of `chat-*.log` files created automatically in this launch session.
    files_created: usize,
}

impl Writer {
    fn handle(&mut self, message: Message) {
        match message {
            Message::Record(record) => self.record(record),
            Message::Report { chat, report, done } => {
                let _ = done.send(self.report(&chat, &report));
            }
            Message::Forget(chat) => {
                let Some(chat) = self.chats.remove(&chat) else {
                    return;
                };
                self.held -= chat.held_bytes;
                if let Some(mut file) = chat.file {
                    file.close();
                }
            }
        }
    }

    fn record(&mut self, record: Record) {
        let Some(chat) = record.source.chat.clone() else {
            return;
        };
        if !valid(&chat) {
            return;
        }
        let problem = matches!(record.level, LogLevel::Error | LogLevel::Warning);
        let Some(mut line) = render(record) else {
            return;
        };
        if let Some(home) = &self.home {
            line = line.replace(home.as_str(), "~");
        }
        let path = log_path(&self.dir, &chat);
        self.tick += 1;
        let chat = self.chats.entry(chat).or_default();
        chat.last = self.tick;
        let before = chat.held_bytes;
        chat.push(line);
        if problem && (chat.file.is_some() || self.files_created < MAX_FILES) {
            if chat.file.is_none() {
                self.files_created += 1;
            }
            chat.keep(&path);
        }
        self.held = self.held - before + chat.held_bytes;
        self.trim_held();
    }

    /// Lets go of the lines held by the chats logged to least lately until all fit `HELD_TOTAL`.
    fn trim_held(&mut self) {
        while self.held > HELD_TOTAL {
            let Some(oldest) = self
                .chats
                .iter()
                .filter(|(_, chat)| chat.held_bytes > 0)
                .min_by_key(|(_, chat)| chat.last)
                .map(|(id, _)| id.clone())
            else {
                return;
            };
            if let Some(chat) = self.chats.get_mut(&oldest) {
                self.held -= chat.held_bytes;
                chat.held = VecDeque::new();
                chat.held_bytes = 0;
                if chat.file.is_none() {
                    self.chats.remove(&oldest);
                }
            }
        }
    }

    fn report(&mut self, chat: &str, report: &str) -> Result<PathBuf, Error> {
        if !valid(chat) {
            return Err(format!("Not a chat: {chat}").into());
        }
        let path = log_path(&self.dir, chat);
        let chat = self.chats.entry(chat.to_string()).or_default();
        self.held -= chat.held_bytes;
        chat.keep(&path)
            .rewrite(Some(report), MAX_BYTES)
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        Ok(path)
    }

    /// Writes out what is buffered, and closes only the least-recently-used open files past
    /// `MAX_OPEN` so active chats stay open.
    fn flush(&mut self) {
        let mut open: Vec<(String, u64)> = self
            .chats
            .iter()
            .filter_map(|(id, chat)| {
                chat.file
                    .as_ref()
                    .filter(|file| file.out.is_some())
                    .map(|_| (id.clone(), chat.last))
            })
            .collect();
        if open.len() > MAX_OPEN {
            open.sort_by_key(|(_, last)| *last);
            let to_close = open.len() - MAX_OPEN;
            for (id, _) in open.into_iter().take(to_close) {
                if let Some(file) = self.chats.get_mut(&id).and_then(|chat| chat.file.as_mut()) {
                    file.close();
                }
            }
        }
        for chat in self.chats.values_mut() {
            if let Some(file) = chat.file.as_mut()
                && file.out.is_some()
            {
                file.flush();
            }
        }
    }
}

/// A chat as the writer has it: its newest lines while it has had no problem, then its file.
#[derive(Default)]
struct Chat {
    held: VecDeque<String>,
    held_bytes: usize,
    /// The writer's tick when the chat last logged.
    last: u64,
    file: Option<ChatFile>,
}

impl Chat {
    fn push(&mut self, line: String) {
        if let Some(file) = &mut self.file {
            file.append(&line);
            return;
        }
        self.held_bytes += line.len() + 1;
        self.held.push_back(line);
        while self.held_bytes > HELD_BYTES {
            let Some(old) = self.held.pop_front() else {
                break;
            };
            self.held_bytes -= old.len() + 1;
        }
    }

    /// The chat's file, which from now on takes its lines, starting with those held so far.
    fn keep(&mut self, path: &Path) -> &mut ChatFile {
        let file = self.file.get_or_insert_with(|| ChatFile::new(path));
        for line in std::mem::take(&mut self.held) {
            file.append(&line);
        }
        self.held_bytes = 0;
        file
    }
}

/// A chat's file. Failures to append are ignored: the log is only for debugging.
struct ChatFile {
    path: PathBuf,
    out: Option<BufWriter<File>>,
    size: u64,
}

impl ChatFile {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            out: None,
            size: 0,
        }
    }

    fn append(&mut self, line: &str) {
        if self.out.is_none() {
            self.open();
        }
        if self.size > MAX_BYTES {
            let _ = self.rewrite(None, MAX_BYTES / 2);
        }
        let Some(out) = self.out.as_mut() else { return };
        if writeln!(out, "{line}").is_ok() {
            self.size += line.len() as u64 + 1;
        }
    }

    fn open(&mut self) {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path);
        self.out = file.ok().map(BufWriter::new);
        self.size = std::fs::metadata(&self.path).map_or(0, |m| m.len());
    }

    fn flush(&mut self) {
        if let Some(out) = self.out.as_mut() {
            let _ = out.flush();
        }
    }

    fn close(&mut self) {
        self.flush();
        self.out = None;
    }

    /// Writes the file again as `report` (or the report it has) and the `LOG_START` line, then
    /// the newest lines of its log that fit in `keep` bytes.
    fn rewrite(&mut self, report: Option<&str>, keep: u64) -> std::io::Result<()> {
        self.close();
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let (head, log) = split(&text);
        let head = match report {
            Some(report) => format!("{}\n{LOG_START}\n", report.trim_end()),
            None => head.unwrap_or_default().to_string(),
        };
        let cut = log
            .len()
            .saturating_sub(usize::try_from(keep).unwrap_or(usize::MAX));
        let log = match cut {
            0 => log,
            // From the first line that starts after the cut.
            _ => log.as_bytes()[cut..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or("", |i| &log[cut + i + 1..]),
        };
        std::fs::write(&self.path, format!("{head}{log}"))?;
        self.open();
        Ok(())
    }
}
