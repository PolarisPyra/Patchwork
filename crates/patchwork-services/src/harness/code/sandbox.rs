//! The sandbox a script of code mode runs in.
//!
//! A `QuickJS` runtime on a thread of its own, with no files, network, or processes. Its one way out is the host function, whose every call is sent
//! to the agent and waits for the answer, so the agent approves and runs each tool call itself.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, CaughtError, Context, Function, Promise, Runtime, Value};

/// How long a script may run its own code, not counting time spent waiting on tool calls.
pub const SCRIPT_TIME: Duration = Duration::from_secs(60);

/// Memory a script's runtime may hold.
const MEMORY_LIMIT: usize = 128 * 1024 * 1024;

/// Stack a script's runtime may use, and the thread it runs on.
const STACK_LIMIT: usize = 1024 * 1024;
const THREAD_STACK: usize = 8 * 1024 * 1024;

/// What a script asks of the agent, or how it ended.
#[derive(Debug)]
pub enum Message {
    /// A call of the host function: what it asks, with its payload as JSON. The answer is the
    /// value as JSON, or an error the script sees thrown.
    Host {
        op: String,
        payload: String,
        reply: Sender<Result<String, String>>,
    },
    Done(Outcome),
}

/// How a script ended.
#[derive(Debug)]
pub struct Outcome {
    /// What it returned, as JSON, with None for undefined; or why it failed.
    pub result: Result<Option<String>, String>,
    /// What it wrote with `console`.
    pub logs: Vec<String>,
    /// It was cut short: cancelled, or out of time.
    pub interrupted: Option<Interruption>,
}

/// Why a script was cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    Cancelled,
    OutOfTime,
}

/// A running script.
#[derive(Debug)]
pub struct Script {
    pub messages: Receiver<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Script {
    /// Waits for the script's thread to end.
    pub fn join(mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts `source`, an expression that evaluates to a promise, after `prelude` set up its
/// globals. `cancel` cuts the script short at its next instruction.
///
/// # Errors
///
/// Returns an error when the thread cannot be started.
pub fn start(
    prelude: String,
    source: String,
    time: Duration,
    cancel: Arc<AtomicBool>,
) -> Result<Script, String> {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("code-mode".into())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            let outcome = run(&prelude, &source, time, &cancel, &tx);
            let _ = tx.send(Message::Done(outcome));
        })
        .map_err(|e| format!("Could not start the sandbox: {e}"))?;
    Ok(Script {
        messages: rx,
        thread: Some(thread),
    })
}

/// The time a script spends on its own code, which stops while it waits on the host.
struct Clock {
    started: Instant,
    waiting: Cell<Duration>,
}

impl Clock {
    fn running(&self) -> Duration {
        self.started.elapsed().saturating_sub(self.waiting.get())
    }
}

fn run(
    prelude: &str,
    source: &str,
    time: Duration,
    cancel: &Arc<AtomicBool>,
    tx: &Sender<Message>,
) -> Outcome {
    let logs = Rc::new(std::cell::RefCell::new(Vec::new()));
    let interrupted = Rc::new(Cell::new(None));
    let result = evaluate(prelude, source, time, cancel, tx, &logs, &interrupted);
    let logs = logs.take();
    Outcome {
        result,
        logs,
        interrupted: interrupted.get(),
    }
}

fn evaluate(
    prelude: &str,
    source: &str,
    time: Duration,
    cancel: &Arc<AtomicBool>,
    tx: &Sender<Message>,
    logs: &Rc<std::cell::RefCell<Vec<String>>>,
    interrupted: &Rc<Cell<Option<Interruption>>>,
) -> Result<Option<String>, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(MEMORY_LIMIT);
    runtime.set_max_stack_size(STACK_LIMIT);
    let clock = Rc::new(Clock {
        started: Instant::now(),
        waiting: Cell::new(Duration::ZERO),
    });
    let handler = {
        let clock = Rc::clone(&clock);
        let cancel = Arc::clone(cancel);
        let interrupted = Rc::clone(interrupted);
        Box::new(move || {
            let why = if cancel.load(Ordering::SeqCst) {
                Some(Interruption::Cancelled)
            } else if clock.running() > time {
                Some(Interruption::OutOfTime)
            } else {
                None
            };
            if why.is_some() && interrupted.get().is_none() {
                interrupted.set(why);
            }
            why.is_some()
        })
    };
    runtime.set_interrupt_handler(Some(handler));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    context.with(|ctx| {
        let host = {
            let tx = tx.clone();
            let logs = Rc::clone(logs);
            let clock = Rc::clone(&clock);
            Function::new(ctx.clone(), move |op: String, payload: String| {
                if op == "log" {
                    let line = serde_json::from_str::<String>(&payload).unwrap_or(payload);
                    logs.borrow_mut().push(line);
                    return envelope(Ok("null".into()));
                }
                let waited = Instant::now();
                let (reply, answer) = mpsc::channel();
                let sent = tx.send(Message::Host { op, payload, reply }).is_ok();
                let result = if sent {
                    answer
                        .recv()
                        .unwrap_or_else(|_| Err("The turn ended before the call finished".into()))
                } else {
                    Err("The turn ended before the call finished".into())
                };
                clock.waiting.set(clock.waiting.get() + waited.elapsed());
                envelope(result)
            })
        }
        .map_err(|e| e.to_string())?;
        ctx.globals()
            .set("__host", host)
            .map_err(|e| e.to_string())?;
        ctx.eval::<(), _>(prelude)
            .catch(&ctx)
            .map_err(|e| format!("The sandbox failed to start: {}", caught(e)))?;
        let value: Value = ctx.eval(source).catch(&ctx).map_err(caught)?;
        let value = match value.as_promise().cloned() {
            Some(promise) => finish(&promise).catch(&ctx).map_err(caught)?,
            None => value,
        };
        if value.is_undefined() {
            return Ok(None);
        }
        ctx.json_stringify(value)
            .catch(&ctx)
            .map_err(caught)
            .and_then(|json| match json {
                Some(json) => json.to_string().map(Some).map_err(|e| e.to_string()),
                None => Ok(None),
            })
    })
}

/// Runs the job queue until `promise` settles. A promise still pending once no job is left waits
/// on nothing that can ever come, as one awaiting a timer would.
fn finish<'js>(promise: &Promise<'js>) -> rquickjs::Result<Value<'js>> {
    match promise.finish::<Value<'js>>() {
        Err(rquickjs::Error::WouldBlock) => Err(rquickjs::Exception::throw_message(
            promise.ctx(),
            "The script waited on a promise that nothing will ever settle; the sandbox has no timers or events",
        )),
        other => other,
    }
}

/// What the host function answers: the value as JSON, or the error to throw.
fn envelope(result: Result<String, String>) -> String {
    match result {
        Ok(value) => format!("{{\"value\":{value}}}"),
        Err(error) => serde_json::json!({"error": error}).to_string(),
    }
}

/// An error thrown in the script, as the model reads it.
fn caught(error: CaughtError<'_>) -> String {
    match error {
        CaughtError::Exception(exception) => {
            let message = exception.message().unwrap_or_default();
            match exception.stack().filter(|s| !s.trim().is_empty()) {
                Some(stack) => format!("{message}\n{}", stack.trim_end()),
                None => message,
            }
        }
        CaughtError::Value(value) => value
            .as_string()
            .and_then(|s| s.to_string().ok())
            .unwrap_or_else(|| format!("{value:?}")),
        CaughtError::Error(error) => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(prelude: &str, source: &str, time: Duration) -> (Outcome, Vec<(String, String)>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let running = start(prelude.into(), source.into(), time, cancel).expect("sandbox starts");
        let mut asked = Vec::new();
        let outcome = loop {
            match running.messages.recv().expect("the script reports") {
                Message::Host { op, payload, reply } => {
                    let answer = if op == "fail" {
                        Err("no such thing".into())
                    } else {
                        Ok(payload.clone())
                    };
                    asked.push((op, payload));
                    let _ = reply.send(answer);
                }
                Message::Done(outcome) => break outcome,
            }
        };
        running.join();
        (outcome, asked)
    }

    const PRELUDE: &str = "globalThis.call = (op, p) => { const r = JSON.parse(__host(op, JSON.stringify(p))); if ('error' in r) throw new Error(r.error); return r.value; };";

    #[test]
    fn returns_what_the_script_returns() {
        let (outcome, _) = script(PRELUDE, "(async () => ({a: 1 + 1}))()", SCRIPT_TIME);
        assert_eq!(outcome.result, Ok(Some("{\"a\":2}".into())));
    }

    #[test]
    fn host_calls_round_trip_and_errors_throw() {
        let source = "(async () => { const x = call('echo', {n: 3}); try { call('fail', 1); } catch (e) { return [x.n, e.message]; } })()";
        let (outcome, asked) = script(PRELUDE, source, SCRIPT_TIME);
        assert_eq!(outcome.result, Ok(Some("[3,\"no such thing\"]".into())));
        assert_eq!(asked[0], ("echo".into(), "{\"n\":3}".into()));
    }

    #[test]
    fn a_runaway_loop_runs_out_of_time() {
        let (outcome, _) = script(
            PRELUDE,
            "(async () => { for (;;) {} })()",
            Duration::from_millis(200),
        );
        outcome.result.unwrap_err();
        assert_eq!(outcome.interrupted, Some(Interruption::OutOfTime));
    }

    #[test]
    fn the_sandbox_has_no_way_out() {
        let source =
            "(async () => [typeof require, typeof process, typeof fetch, typeof std, typeof os])()";
        let (outcome, _) = script(PRELUDE, source, SCRIPT_TIME);
        assert_eq!(
            outcome.result,
            Ok(Some(
                "[\"undefined\",\"undefined\",\"undefined\",\"undefined\",\"undefined\"]".into()
            ))
        );
    }

    #[test]
    fn logs_are_kept() {
        let prelude = "globalThis.log = (s) => __host('log', JSON.stringify(s));";
        let (outcome, _) = script(prelude, "(async () => { log('hi'); })()", SCRIPT_TIME);
        assert_eq!(outcome.logs, vec!["hi".to_string()]);
        assert_eq!(outcome.result, Ok(None));
    }

    #[test]
    fn a_promise_nothing_settles_fails() {
        let (outcome, _) = script(
            PRELUDE,
            "(async () => { await new Promise(() => {}); })()",
            SCRIPT_TIME,
        );
        assert!(
            outcome
                .result
                .is_err_and(|e| e.contains("nothing will ever settle"))
        );
    }
}
