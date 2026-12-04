//! Tells when an agent is stuck in a loop of tool calls, such as a model calling one tool again
//! and again and getting the same answer, so the turn can be stopped before it burns through
//! tokens. Agents have their own guards for this, but not every model or plugin trips them.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use crate::core::chats::ToolCall;

/// How many times in a row the same call may repeat before the turn is stopped.
pub(in crate::core::orchestration) const LOOP_LIMIT: usize = 8;

/// The calls of one turn, and how the latest ones repeat.
#[derive(Default)]
pub(in crate::core::orchestration) struct Repeats {
    /// Calls under way: their tool's name, that name with what the call was given, whether a
    /// file changed while it ran, and the model request that made it.
    calls: HashMap<String, (String, String, bool, Option<String>)>,
    /// What the latest finished call came to and the request that made it, and how many in a row
    /// came to the same.
    last: Option<(String, Option<String>)>,
    count: usize,
    /// A file changed since the latest finished call. Providers report it as the call starts or
    /// just after it ends, so it is taken up by the next call that finishes.
    changed: bool,
}

impl Repeats {
    /// A call changed a file. Edits to one file all look alike, the same path and the same
    /// "updated" answer, yet each is progress. Every call under way is marked, since a batch of
    /// edits made at once all start before the first one finishes.
    pub(in crate::core::orchestration) fn changed_file(&mut self) {
        self.changed = true;
        self.calls.values_mut().for_each(|call| call.2 = true);
    }

    /// Codex reports a call when it starts and again when it completes; the first counts.
    pub(in crate::core::orchestration) fn started(&mut self, tool: &ToolCall) {
        let call = format!("{}\0{}", tool.name, tool.summary);
        self.calls
            .entry(tool.id.clone())
            .or_insert_with(|| (tool.name.clone(), call, false, None));
    }

    /// The model request `request_id` made the calls under way that no request has claimed yet.
    pub(in crate::core::orchestration) fn requested(&mut self, request_id: &str) {
        self.calls
            .values_mut()
            .filter(|call| call.3.is_none())
            .for_each(|call| call.3 = Some(request_id.to_owned()));
    }

    /// Records a finished call. Returns its tool's name once the agent has made the same call
    /// with the same result, or had the same call fail whatever the error said, `LOOP_LIMIT`
    /// times in a row. Different calls that fail, such as searches that find nothing, do not
    /// count as a loop, and neither does a call that succeeded after a file changed. Repeats
    /// from one model request, such as a script polling until something is ready, are one
    /// decision of the model and count once.
    pub(in crate::core::orchestration) fn finished(
        &mut self,
        id: &str,
        failed: bool,
        output: Option<&str>,
    ) -> Option<String> {
        let (name, call, changed_while_running, request) = self.calls.remove(id)?;
        let changed = std::mem::take(&mut self.changed) || changed_while_running;
        if changed && !failed {
            self.last = None;
            self.count = 0;
            return None;
        }
        let outcome = if failed {
            format!("{call}\0failed")
        } else {
            format!("{call}\0{}", output.unwrap_or_default())
        };
        match &mut self.last {
            Some((last, last_request)) if *last == outcome => {
                if request.is_some() && *last_request == request {
                    return None;
                }
                *last_request = request;
                self.count += 1;
            }
            _ => {
                self.last = Some((outcome, request));
                self.count = 1;
            }
        }
        (self.count == LOOP_LIMIT).then_some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::chats::StepStatus;

    fn call(id: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: "Bash".into(),
            summary: "gh run view 1".into(),
            status: StepStatus::Running,
            subagent: None,
            parent: None,
            started_at: None,
            ended_at: None,
            output: None,
            child_chat_id: None,
            lines: None,
            title: None,
            kind: None,
        }
    }

    fn run(repeats: &mut Repeats, id: &str, request: Option<&str>) -> Option<String> {
        repeats.started(&call(id));
        if let Some(request) = request {
            repeats.requested(request);
        }
        repeats.finished(id, false, Some("queued"))
    }

    #[test]
    fn same_call_from_new_requests_is_a_loop() {
        let mut repeats = Repeats::default();
        let stops: Vec<_> = (0..LOOP_LIMIT)
            .map(|i| run(&mut repeats, &format!("c{i}"), Some(&format!("r{i}"))))
            .collect();
        assert!(stops[..LOOP_LIMIT - 1].iter().all(Option::is_none));
        assert_eq!(stops[LOOP_LIMIT - 1].as_deref(), Some("Bash"));
    }

    #[test]
    fn same_call_from_one_request_is_not_a_loop() {
        let mut repeats = Repeats::default();
        for i in 0..LOOP_LIMIT * 3 {
            assert_eq!(run(&mut repeats, &format!("c{i}"), Some("r")), None);
        }
    }

    #[test]
    fn calls_without_a_request_still_count() {
        let mut repeats = Repeats::default();
        let stops: Vec<_> = (0..LOOP_LIMIT)
            .map(|i| run(&mut repeats, &format!("c{i}"), None))
            .collect();
        assert_eq!(stops[LOOP_LIMIT - 1].as_deref(), Some("Bash"));
    }
}
