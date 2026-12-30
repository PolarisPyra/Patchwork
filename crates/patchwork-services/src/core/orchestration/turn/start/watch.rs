//! Watching a started agent: telling the chat when it goes quiet, and noticing when it exits.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::{Duration, Instant};

use super::running::Pending;
use crate::core::Core;
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::orchestration::turn::process::{
    IDLE_LIMIT, QUIET_AFTER, STALL_LIMIT, WATCH_EVERY, terminate,
};
use crate::core::provider::AgentKind;
use crate::core::system::Locked;
use crate::core::system::now_ms;
use crate::core::system::processes::{running, scope};

/// A tick gap wider than this indicates system sleep, thread suspension, or a clock jump.
const SLEEP_JUMP: Duration = Duration::from_secs(60);

/// Wall-clock drift ahead of the monotonic clock that indicates suspend on platforms where
/// `Instant` pauses during sleep (Linux `CLOCK_MONOTONIC`, macOS `CLOCK_UPTIME_RAW`).
const SLEEP_DRIFT_MS: u64 = 15_000;

/// What `watch` checks one agent process by.
pub(super) struct Watched {
    pub(super) core: Arc<Core>,
    pub(super) chat_id: String,
    pub(super) pid: u32,
    pub(super) scope: Option<String>,
    pub(super) exited: Arc<AtomicBool>,
    pub(super) idle: Arc<AtomicBool>,
    pub(super) alone: Arc<AtomicBool>,
    pub(super) pending: Pending,
    pub(super) last_output: Arc<AtomicU64>,
    pub(super) agent: AgentKind,
    pub(super) calls_open: Arc<AtomicBool>,
    pub(super) stalled: Arc<AtomicBool>,
}

/// Awake silence counters maintained across `watch` ticks so sleep and wall-clock jumps never
/// trigger immediate quiet warnings or stall kills on wake.
struct AwakeClock {
    last_tick_wall: u64,
    last_tick_mono: Instant,
    seen_output: u64,
    quiet_ms: u64,
    quiet_anchor_wall: u64,
    stall_ms: u64,
    stall_anchor_wall: u64,
}

impl AwakeClock {
    fn new(now: u64, last_output: u64) -> Self {
        Self {
            last_tick_wall: now,
            last_tick_mono: Instant::now(),
            seen_output: last_output,
            quiet_ms: 0,
            quiet_anchor_wall: now,
            stall_ms: 0,
            stall_anchor_wall: now,
        }
    }

    fn reset_all(&mut self, now: u64, last_output: u64) {
        self.seen_output = last_output;
        self.quiet_ms = 0;
        self.quiet_anchor_wall = now;
        self.stall_ms = 0;
        self.stall_anchor_wall = now;
    }

    /// Advances the tick clock and returns whether a sleep or large clock jump was detected.
    fn tick(&mut self) -> (u64, bool, u64) {
        let now = now_ms();
        let mono = Instant::now();
        let wall_delta = now.saturating_sub(self.last_tick_wall);
        let mono_delta = mono.saturating_duration_since(self.last_tick_mono);
        self.last_tick_wall = now;
        self.last_tick_mono = mono;
        let jump_ms = u64::try_from(SLEEP_JUMP.as_millis()).unwrap_or(60_000);
        let mono_ms = u64::try_from(mono_delta.as_millis()).unwrap_or(u64::MAX);
        let slept = wall_delta > jump_ms
            || mono_delta > SLEEP_JUMP
            || wall_delta.saturating_sub(mono_ms) > SLEEP_DRIFT_MS;
        (now, slept, wall_delta)
    }
}

/// Watches one agent process until it ends. It retires the agent once it has been idle for
/// `IDLE_LIMIT` with no shell commands of its own still running; tells the user when a reply has
/// said nothing for `QUIET_AFTER`; stops an Antigravity reply that has said nothing for
/// `STALL_LIMIT` with nothing running; and ends the turn of an agent that exited while something it
/// started still holds its output open. A reply runs as long as it needs.
pub(super) fn watch(w: &Watched) {
    let step_ms = u64::try_from(WATCH_EVERY.as_millis()).unwrap_or(15_000);
    let mut clock = AwakeClock::new(now_ms(), w.last_output.load(Ordering::Relaxed));
    loop {
        std::thread::sleep(WATCH_EVERY);
        let (now, slept, wall_delta) = clock.tick();
        if w.exited.load(Ordering::SeqCst) {
            return;
        }
        if agent_exited(w.pid) {
            // The reader waits for the output to close, which a process the agent left behind
            // can hold open; stopping what is left closes it, and the turn ends with the exit.
            log::warn!(pid = w.pid; "agent exited with its output still open; stopping what it left");
            running::signal_process_group(w.pid, running::SIGKILL);
            if let Some(unit) = &w.scope {
                scope::stop(unit);
            }
            return;
        }
        if !w.idle.load(Ordering::SeqCst) {
            if slept {
                // Give active turns a full post-wake grace window instead of killing them on
                // wall-clock elapsed time spent suspended.
                log::info!(
                    pid = w.pid,
                    wall_delta_ms = wall_delta;
                    "watch detected system sleep or clock jump; resetting active turn grace window"
                );
                let _ = w.last_output.fetch_max(now, Ordering::Relaxed);
                clock.reset_all(now, w.last_output.load(Ordering::Relaxed));
                continue;
            }
            let current_output = w.last_output.load(Ordering::Relaxed);
            if current_output == clock.seen_output {
                let has_pending = !w.pending.locked().is_empty();
                if has_pending {
                    clock.quiet_ms = 0;
                    clock.quiet_anchor_wall = now;
                    clock.stall_ms = 0;
                    clock.stall_anchor_wall = now;
                } else {
                    clock.quiet_ms = clock.quiet_ms.saturating_add(step_ms);
                    if w.calls_open.load(Ordering::Relaxed) {
                        clock.stall_ms = 0;
                        clock.stall_anchor_wall = now;
                    } else {
                        clock.stall_ms = clock.stall_ms.saturating_add(step_ms);
                    }
                }
            } else {
                clock.reset_all(now, current_output);
            }
            tell_quiet(w, &clock, now);
            if stalled(w, &clock, now) {
                log::warn!(pid = w.pid; "Antigravity said nothing for the stall limit; stopping it");
                w.stalled.store(true, Ordering::SeqCst);
                terminate(w.pid, Arc::clone(&w.exited));
                if let Some(unit) = &w.scope {
                    scope::stop(unit);
                }
                return;
            }
            continue;
        }
        clock.reset_all(now, w.last_output.load(Ordering::Relaxed));
        // Antigravity at work by itself is not idle, though no message waits on it.
        if w.alone.load(Ordering::SeqCst) {
            continue;
        }
        // Idle time counts from the last reply, as idle compaction counts it. A light chat holds
        // its last message and every one with live tasks, so the chat is read as it is held.
        let retire = w.core.store.with_chats(|chats| {
            chats.iter().find(|t| t.id == w.chat_id).is_some_and(|t| {
                let finished = t.messages.last().and_then(|m| m.finished_at).unwrap_or(0);
                let idle_ms = u64::try_from(IDLE_LIMIT.as_millis()).unwrap_or(u64::MAX);
                now_ms().saturating_sub(finished) >= idle_ms
                    && t.messages
                        .iter()
                        .all(|m| m.background.iter().all(|task| !task.status.is_live()))
            })
        });
        if retire {
            w.core.runner.retire_idle(&w.chat_id);
            return;
        }
    }
}

/// Tells the user the reply under way has said nothing for `QUIET_AFTER`, unless it waits on
/// them to answer an approval.
fn tell_quiet(w: &Watched, clock: &AwakeClock, now: u64) {
    let quiet_ms = u64::try_from(QUIET_AFTER.as_millis()).unwrap_or(u64::MAX);
    if clock.quiet_ms < quiet_ms || !w.pending.locked().is_empty() {
        return;
    }
    let Some((message_id, created_at)) = w
        .core
        .store
        .with_chat_as_held(&w.chat_id, |chat| {
            chat.live_reply()
                .map(|reply| (reply.id.clone(), reply.created_at))
        })
        .flatten()
    else {
        return;
    };
    // A reply that started after the quiet counter began has been quiet only since it started.
    if created_at > clock.quiet_anchor_wall && now.saturating_sub(created_at) < quiet_ms {
        return;
    }
    let since = w
        .last_output
        .load(Ordering::Relaxed)
        .max(created_at)
        .max(clock.quiet_anchor_wall);
    w.core.emit(ChatEventEnvelope {
        chat_id: w.chat_id.clone(),
        event: ChatEvent::Quiet { message_id, since },
    });
}

/// Whether the Antigravity reply under way has said nothing for `STALL_LIMIT` while nothing
/// it waits on runs: no call, no task in the background, and no approval for the user.
fn stalled(w: &Watched, clock: &AwakeClock, now: u64) -> bool {
    let stall_ms = u64::try_from(STALL_LIMIT.as_millis()).unwrap_or(u64::MAX);
    if w.agent != AgentKind::Antigravity
        || clock.stall_ms < stall_ms
        || w.calls_open.load(Ordering::Relaxed)
        || !w.pending.locked().is_empty()
    {
        return false;
    }
    w.core
        .store
        .with_chat_as_held(&w.chat_id, |chat| {
            let reply = chat.live_reply();
            reply.is_some_and(|reply| {
                reply.created_at <= clock.stall_anchor_wall
                    || now.saturating_sub(reply.created_at) >= stall_ms
            }) && chat
                .messages
                .iter()
                .all(|m| m.background.iter().all(|task| !task.status.is_live()))
        })
        .unwrap_or(false)
}

/// Whether the agent `pid` has exited and waits to be reaped.
#[cfg(target_os = "linux")]
fn agent_exited(pid: u32) -> bool {
    // The state follows the command name in parentheses, which may itself hold any character.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
    })
}

/// Whether the agent `pid` has exited and waits to be reaped, as Patchwork holds its process
/// until it reaps it.
#[cfg(windows)]
fn agent_exited(pid: u32) -> bool {
    running::exited(pid)
}

/// Whether the agent `pid` has exited and waits to be reaped; only Linux and Windows are checked.
#[cfg(not(any(target_os = "linux", windows)))]
fn agent_exited(_pid: u32) -> bool {
    false
}
