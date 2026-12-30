//! What a turn holds, derived from its message. Plain functions of the message, so every view
//! folds and words a turn alike.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use patchwork_domain::chats::{Message, MessageStatus, Part, StepStatus, ToolCall};

use crate::text::full_elapsed;
use crate::icons::IconName;

/// A call or a block of reasoning: the smallest thing a row shows.
#[derive(Debug)]
pub enum Entry<'a> {
    Thinking {
        text: &'a str,
        ended: bool,
        index: usize,
    },
    Tool(&'a ToolCall),
}

/// Where a compaction is: running, done, or stopped before it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Compaction {
    Compacting,
    Compacted,
    Stopped,
}

/// One line of a turn, in the order it happened.
#[derive(Debug)]
pub enum Step<'a> {
    Text(&'a str),
    Work(Vec<Entry<'a>>),
    Agents(Vec<&'a ToolCall>),
    Plan(&'a str),
    Approvals(Vec<&'a str>),
    /// A compaction, and where it stands.
    Compaction(Compaction),
    /// A Patchwork tool a chat-app agent ran, drawn as a pill so its history reads at a glance.
    Note(&'a ToolCall),
    /// A Patchwork tool whose result is a card: a file, an image, findings, a schedule.
    Card(&'a ToolCall),
    /// What the agent told the person with its message tool while it worked, drawn as the
    /// reply's text. Unlike [`Step::Text`] it stays shown when a reply a steer cut short folds.
    Said(&'a str),
}

/// The prefix of the tools Patchwork's own MCP server gives an agent.
pub const PATCHWORK_TOOL: &str = "mcp__patchwork__";

/// The Patchwork tool a call ran, without its server's prefix, whichever agent ran it.
///
/// Claude Code names it `mcp__patchwork__name`, Codex `MCP` with the summary
/// `patchwork.name`, and OpenCode `patchwork_name`.
#[must_use]
pub fn patchwork_tool(tool: &ToolCall) -> Option<&str> {
    if let Some(name) = tool.name.strip_prefix(PATCHWORK_TOOL) {
        return Some(name);
    }
    if tool.name == "MCP" {
        return tool.summary.strip_prefix("patchwork.");
    }
    tool.name.strip_prefix("patchwork_")
}

/// Whether `tool` came from an external MCP server call (as opposed to local shell or file tools).
fn is_mcp_call(tool: &ToolCall) -> bool {
    tool.name == "MCP" || tool.name.starts_with("mcp__")
}

/// Whether a call's result is drawn as a card: a Patchwork tool that shows one, or an MCP app's
/// view.
fn shows_card(tool: &ToolCall) -> bool {
    let output = tool.output.as_deref();
    patchwork_tool(tool).is_some_and(patchwork_domain::chats::shows_card)
        || patchwork_domain::chats::is_message_call(&tool.name, &tool.summary)
        // The API provider runs Patchwork's tools itself, by their bare names, and agents can
        // invoke any workspace tool through `call_patchwork_tool`.
        || ((patchwork_domain::chats::shows_card(&tool.name)
            || tool.name == "call_patchwork_tool"
            || patchwork_tool(tool) == Some("call_patchwork_tool"))
            && output.is_some_and(|o| patchwork_domain::chats::ToolCard::parse(o).is_some()))
        || (is_mcp_call(tool)
            && output.is_some_and(|o| patchwork_domain::chats::app_view(o).is_some()))
}

/// Whether `call` is a message to the person still on its way, its words not yet known.
fn is_unsaid_message(call: &ToolCall) -> bool {
    patchwork_domain::chats::is_message_call(&call.name, &call.summary)
        && matches!(call.status, StepStatus::Running | StepStatus::Pending)
}

/// Calls that keep a plan the composer already shows, so the turn does not repeat it.
const HIDDEN_TOOLS: [&str; 6] = [
    "TodoWrite",
    "TaskCreate",
    "TaskUpdate",
    "TaskList",
    "TaskGet",
    "update_steps",
];

/// The most parts whose calls are each looked up from the end of the reply's list.
const FEW_PARTS: usize = 32;

/// How a chat's replies are cut into steps, which depends on the chat and its agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepView {
    /// Each Patchwork tool is a [`Step::Note`] of its own, as a chat app's dispatcher shows them.
    pub notes: bool,
    /// Each thought is a [`Step::Text`] between the calls, for an agent that talks in its
    /// thoughts rather than in text.
    pub thoughts: bool,
}

/// The reply's parts as steps. A reply saved before parts were kept shows its calls, then its text.
#[must_use]
pub fn steps_of(message: &Message, view: StepView) -> Vec<Step<'_>> {
    StepPlan::after(None, message, view)
        .steps(message)
        .unwrap_or_default()
}

/// Where each step of a reply is in its message, so one step is read again without the rest.
#[derive(Debug)]
pub struct StepPlan {
    steps: Vec<StepAt>,
    view: StepView,
    shape: Shape,
    /// What was read from each of the message's calls, in the message's order.
    calls: Vec<CallRead>,
    /// The calls that are subagents, whether they are drawn or not.
    subagents: Vec<usize>,
    /// What was read from each of the message's parts, in the message's order.
    parts: Vec<PartRead>,
}

/// What reading a call's whole output told, kept so a long reply is not read again for each
/// change to its last lines.
#[derive(Debug)]
struct CallRead {
    /// The call that was read. A call that changes is another allocation.
    of: Weak<ToolCall>,
    shown: CallShown,
    url: OnceCell<Option<String>>,
}

impl CallRead {
    fn new(call: &Arc<ToolCall>, view: StepView) -> Self {
        Self {
            of: Arc::downgrade(call),
            shown: CallShown::of(call, view),
            url: OnceCell::new(),
        }
    }

    fn is_of(&self, call: &Arc<ToolCall>) -> bool {
        std::ptr::eq(self.of.as_ptr(), Arc::as_ptr(call))
    }
}

/// What a call is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CallShown {
    Nothing,
    Card,
    Note,
    /// A subagent, which is its own card, however many of them ran in a row.
    Agent,
    Work,
}

impl CallShown {
    fn of(tool: &ToolCall, view: StepView) -> Self {
        if tool.parent.is_some() || HIDDEN_TOOLS.contains(&tool.name.as_str()) {
            Self::Nothing
        } else if shows_card(tool) {
            Self::Card
        } else if view.notes && patchwork_tool(tool).is_some() {
            Self::Note
        } else if tool.subagent.is_some() {
            Self::Agent
        } else {
            Self::Work
        }
    }
}

/// A part that was read into the steps, and where they stood before it, so reading can go back
/// to it and on from there.
#[derive(Debug)]
struct PartRead {
    /// The part that was read. A part that changes is another allocation.
    of: Weak<Part>,
    /// How many steps there were.
    steps: usize,
    /// How many entries the last of them held.
    entries: usize,
    found: Found,
}

/// What a part names in its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// The part names nothing.
    Whole,
    Call(usize),
    /// A call or approval that is not in the message, or not yet.
    Missing,
}

#[derive(Debug)]
enum StepAt {
    Text(usize),
    /// A thought shown as text.
    Thought(usize),
    WholeText,
    Work(Vec<EntryAt>),
    Agents(Vec<usize>),
    Plan(usize),
    Approvals(Vec<usize>),
    Compaction(usize),
    Note(usize),
    Card(usize),
}

#[derive(Clone, Copy, Debug)]
enum EntryAt {
    Thinking(usize),
    Tool(usize),
}

/// What a plan was made from, which a change to its steps also changes.
///
/// The words of a text are not part of it, only whether it has any: a text that grows stays the
/// same step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    parts: usize,
    tools: usize,
    approvals: usize,
    has_text: bool,
    has_last: bool,
}

fn shape_of(message: &Message) -> Shape {
    let has_last = match message.parts.last() {
        Some(Part::Text { text } | Part::Thinking { text, .. } | Part::Plan { text }) => {
            !text.trim().is_empty()
        }
        _ => false,
    };
    Shape {
        parts: message.parts.len(),
        tools: message.tools.len(),
        approvals: message.approvals.len(),
        has_text: !message.text.trim().is_empty(),
        has_last,
    }
}

impl StepPlan {
    /// The steps of `message` as `steps_of` reads them. `previous`, the message's plan before it
    /// changed, saves reading again the calls that did not and the parts before the first change.
    #[must_use]
    pub fn after(previous: Option<Self>, message: &Message, view: StepView) -> Self {
        let mut plan = match previous {
            Some(plan) if plan.fits(message, view) && plan.is_current(message) => return plan,
            Some(plan) if plan.view == view => plan,
            _ => Self {
                steps: Vec::new(),
                view,
                shape: shape_of(message),
                calls: Vec::new(),
                subagents: Vec::new(),
                parts: Vec::new(),
            },
        };
        let from = plan.unchanged_parts(message).min(plan.read_calls(message));
        plan.go_back_to(from);
        plan.read_parts(message);
        plan.shape = shape_of(message);
        plan
    }

    /// Reads the calls of `message` that changed, and returns the first part that shows one of
    /// them as something else than before.
    fn read_calls(&mut self, message: &Message) -> usize {
        // A call that went takes its place in the list from those after it.
        let mut from = if message.tools.len() < self.calls.len() {
            0
        } else {
            usize::MAX
        };
        self.calls.truncate(message.tools.len());
        self.subagents.retain(|&i| i < message.tools.len());
        for (i, call) in message.tools.iter().enumerate() {
            if self.calls.get(i).is_some_and(|read| read.is_of(call)) {
                continue;
            }
            match (self.subagents.binary_search(&i), call.subagent.is_some()) {
                (Err(at), true) => self.subagents.insert(at, i),
                (Ok(at), false) => {
                    self.subagents.remove(at);
                }
                _ => {}
            }
            let Some(read) = self.calls.get_mut(i) else {
                self.calls.push(CallRead::new(call, self.view));
                continue;
            };
            let before = read.shown;
            *read = CallRead::new(call, self.view);
            if read.shown != before {
                let shown = self.parts.iter().position(|p| p.found == Found::Call(i));
                from = from.min(shown.unwrap_or(0));
            }
        }
        from
    }

    /// How many of the message's first parts are the ones the steps were made from.
    fn unchanged_parts(&self, message: &Message) -> usize {
        if message.approvals.len() < self.shape.approvals {
            return 0;
        }
        self.parts
            .iter()
            .zip(message.parts.shared())
            .take_while(|(read, part)| {
                read.found != Found::Missing && std::ptr::eq(read.of.as_ptr(), Arc::as_ptr(part))
            })
            .count()
    }

    /// Takes the steps back to where they stood before part `from` was read.
    fn go_back_to(&mut self, from: usize) {
        if from == 0 {
            self.steps.clear();
            self.parts.clear();
        } else if let Some(read) = self.parts.get(from) {
            self.steps.truncate(read.steps);
            match self.steps.last_mut() {
                Some(StepAt::Work(entries)) => entries.truncate(read.entries),
                Some(StepAt::Agents(held) | StepAt::Approvals(held)) => held.truncate(read.entries),
                _ => {}
            }
            self.parts.truncate(from);
        }
    }

    /// Reads the parts of `message` after those already read.
    fn read_parts(&mut self, message: &Message) {
        if message.parts.is_empty() {
            for i in 0..message.tools.len() {
                self.push_call(i);
            }
            if !message.text.trim().is_empty() {
                self.steps.push(StepAt::WholeText);
            }
            return;
        }
        let ahead = message.parts.len() - self.parts.len();
        // By id, as a long reply read from its start has thousands of calls to look up.
        let mut by_id = HashMap::new();
        if ahead > FEW_PARTS {
            for (i, call) in message.tools.iter().enumerate() {
                by_id.entry(call.id.as_str()).or_insert(i);
            }
        }
        self.parts.reserve(ahead);
        for index in self.parts.len()..message.parts.len() {
            let part = &message.parts.shared()[index];
            let steps = self.steps.len();
            let entries = match self.steps.last() {
                Some(StepAt::Work(entries)) => entries.len(),
                Some(StepAt::Agents(held) | StepAt::Approvals(held)) => held.len(),
                _ => 0,
            };
            let found = match &**part {
                Part::Tool { id } => {
                    let call = if ahead > FEW_PARTS {
                        by_id.get(id.as_str()).copied()
                    } else {
                        // The parts still to read name the last calls.
                        message.tools.iter().rposition(|call| call.id == *id)
                    };
                    match call {
                        Some(i) => {
                            self.push_call(i);
                            Found::Call(i)
                        }
                        None => Found::Missing,
                    }
                }
                Part::Approval { id } => match message.approvals.iter().position(|a| a.id == *id) {
                    Some(at) => {
                        match self.steps.last_mut() {
                            Some(StepAt::Approvals(ids)) => ids.push(at),
                            _ => self.steps.push(StepAt::Approvals(vec![at])),
                        }
                        Found::Whole
                    }
                    None => Found::Missing,
                },
                part => {
                    self.push_words(index, part);
                    Found::Whole
                }
            };
            self.parts.push(PartRead {
                of: Arc::downgrade(part),
                steps,
                entries,
                found,
            });
        }
    }

    /// Adds call `i` to the steps, as what it is drawn as.
    fn push_call(&mut self, i: usize) {
        match self.calls[i].shown {
            CallShown::Nothing => {}
            CallShown::Card => self.steps.push(StepAt::Card(i)),
            CallShown::Note => self.steps.push(StepAt::Note(i)),
            CallShown::Agent => match self.steps.last_mut() {
                Some(StepAt::Agents(tools)) => tools.push(i),
                _ => self.steps.push(StepAt::Agents(vec![i])),
            },
            CallShown::Work => self.push_entry(EntryAt::Tool(i)),
        }
    }

    fn push_entry(&mut self, entry: EntryAt) {
        match self.steps.last_mut() {
            Some(StepAt::Work(entries)) => entries.push(entry),
            _ => self.steps.push(StepAt::Work(vec![entry])),
        }
    }

    /// Adds `part`, the message's part `index`, which names nothing else in the message.
    fn push_words(&mut self, index: usize, part: &Part) {
        match part {
            Part::Text { text } if !text.trim().is_empty() => self.steps.push(StepAt::Text(index)),
            Part::Thinking { text, .. } if !text.trim().is_empty() => {
                if self.view.thoughts {
                    self.steps.push(StepAt::Thought(index));
                } else {
                    self.push_entry(EntryAt::Thinking(index));
                }
            }
            Part::Plan { .. } => self.steps.push(StepAt::Plan(index)),
            Part::Compaction { .. } => self.steps.push(StepAt::Compaction(index)),
            Part::Text { .. }
            | Part::Thinking { .. }
            | Part::Tool { .. }
            | Part::Approval { .. } => {}
        }
    }

    /// Whether the plan still reads `message` with `view` as it was made.
    #[must_use]
    pub fn fits(&self, message: &Message, view: StepView) -> bool {
        self.view == view && self.shape == shape_of(message)
    }

    /// Whether every call of `message` is still the one the plan was made from.
    #[must_use]
    pub fn is_current(&self, message: &Message) -> bool {
        self.calls.len() == message.tools.len()
            && self
                .calls
                .iter()
                .zip(&message.tools)
                .all(|(read, call)| read.is_of(call))
    }

    /// How many steps there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.steps.len()
    }

    /// The first entry of step `i` of `message` and how many it holds, when it is a group of
    /// calls. A long group is not read whole for them, as [`Self::step`] reads it.
    #[must_use]
    pub fn group<'a>(&self, message: &'a Message, i: usize) -> Option<(Entry<'a>, usize)> {
        let StepAt::Work(entries) = self.steps.get(i)? else {
            return None;
        };
        Some((entry_at(message, *entries.first()?)?, entries.len()))
    }

    /// The calls of `message` that are subagents, in its order.
    pub fn subagents<'a>(&self, message: &'a Message) -> impl Iterator<Item = &'a ToolCall> {
        self.subagents
            .iter()
            .filter_map(|&i| message.tools.get(i).map(|call| &**call))
    }

    /// The part of the message whose text step `i` is, when it is one.
    #[must_use]
    pub fn text_part(&self, i: usize) -> Option<usize> {
        match self.steps.get(i)? {
            StepAt::Text(part) | StepAt::Thought(part) => Some(*part),
            _ => None,
        }
    }

    /// The address of the last dev server a command in step `i` of `message` started, as
    /// `local_url` reads it.
    #[must_use]
    pub fn url_in_step(&self, message: &Message, i: usize) -> Option<String> {
        let StepAt::Work(entries) = self.steps.get(i)? else {
            return None;
        };
        entries.iter().rev().find_map(|entry| match *entry {
            EntryAt::Tool(i) => self.url_of(message, i),
            EntryAt::Thinking(_) => None,
        })
    }

    /// The address of the last dev server a command anywhere in `message` started.
    #[must_use]
    pub fn last_url(&self, message: &Message) -> Option<String> {
        (0..message.tools.len())
            .rev()
            .find_map(|i| self.url_of(message, i))
    }

    fn url_of(&self, message: &Message, i: usize) -> Option<String> {
        let call = message.tools.get(i)?;
        match self.calls.get(i).filter(|read| read.is_of(call)) {
            Some(read) => read.url.get_or_init(|| local_url(call)).clone(),
            None => local_url(call),
        }
    }

    /// Every step of `message`, or None when the plan no longer fits it.
    #[must_use]
    pub fn steps<'a>(&self, message: &'a Message) -> Option<Vec<Step<'a>>> {
        self.steps.iter().map(|at| step_at(message, at)).collect()
    }

    /// Step `i` of `message`, or None when there is none or the plan no longer fits it.
    #[must_use]
    pub fn step<'a>(&self, message: &'a Message, i: usize) -> Option<Step<'a>> {
        step_at(message, self.steps.get(i)?)
    }

    /// Whether `message` folds, how many steps it hides, and how many actions those hold, without
    /// materializing [`Step`] vectors. Returns `None` when the plan no longer fits `message`.
    #[must_use]
    pub fn fold_layout(&self, message: &Message, streaming: bool) -> Option<FoldLayout> {
        let cancelled = matches!(
            message.status,
            MessageStatus::Cancelled | MessageStatus::Interrupted
        );
        let folds =
            !streaming && message.status != MessageStatus::Error && (cancelled || message.cut_off);
        if !message.cut_off {
            return Some(FoldLayout {
                folds,
                hidden: 0,
                actions: 0,
            });
        }
        if !self.steps.iter().all(|at| step_at_valid(message, at)) {
            return None;
        }
        Some(FoldLayout {
            folds,
            hidden: self.steps.len(),
            actions: self.steps.iter().map(size_of_at).sum(),
        })
    }

    /// Whether step `i` shows under a closed fold hiding `hidden` leading steps, without
    /// materializing [`Step`] vectors.
    #[must_use]
    pub fn step_shown(&self, message: &Message, i: usize, hidden: usize) -> bool {
        let Some(at) = self.steps.get(i) else {
            return false;
        };
        if i >= hidden {
            return step_at_valid(message, at);
        }
        match at {
            StepAt::Compaction(_) | StepAt::Note(_) | StepAt::Card(_) => step_at_valid(message, at),
            StepAt::Agents(tools) => {
                tools.iter().all(|&idx| idx < message.tools.len())
                    && tools.iter().any(|&idx| is_running(&message.tools[idx]))
            }
            StepAt::Approvals(ids) => {
                ids.iter().all(|&idx| idx < message.approvals.len())
                    && ids
                        .iter()
                        .any(|&idx| !message.approvals[idx].questions.is_empty())
            }
            StepAt::Text(_)
            | StepAt::Thought(_)
            | StepAt::WholeText
            | StepAt::Work(_)
            | StepAt::Plan(_) => false,
        }
    }
}

fn step_at_valid(message: &Message, at: &StepAt) -> bool {
    match at {
        StepAt::Text(index) => matches!(message.parts.get(*index), Some(Part::Text { .. })),
        StepAt::Thought(index) => matches!(message.parts.get(*index), Some(Part::Thinking { .. })),
        StepAt::WholeText => true,
        StepAt::Work(entries) => entries.iter().all(|entry| match *entry {
            EntryAt::Thinking(index) => {
                matches!(message.parts.get(index), Some(Part::Thinking { .. }))
            }
            EntryAt::Tool(i) => i < message.tools.len(),
        }),
        StepAt::Agents(tools) => tools.iter().all(|&i| i < message.tools.len()),
        StepAt::Plan(index) => matches!(message.parts.get(*index), Some(Part::Plan { .. })),
        StepAt::Approvals(ids) => ids.iter().all(|&i| i < message.approvals.len()),
        StepAt::Compaction(index) => {
            matches!(message.parts.get(*index), Some(Part::Compaction { .. }))
        }
        StepAt::Note(i) | StepAt::Card(i) => *i < message.tools.len(),
    }
}

fn size_of_at(at: &StepAt) -> usize {
    match at {
        StepAt::Work(entries) => entries.len(),
        StepAt::Agents(tools) => tools.len(),
        StepAt::Approvals(ids) => ids.len(),
        StepAt::Text(_) | StepAt::Thought(_) | StepAt::WholeText | StepAt::Plan(_) => 1,
        StepAt::Compaction(_) | StepAt::Note(_) | StepAt::Card(_) => 0,
    }
}

fn display_text(text: &str, status: MessageStatus, last_text: bool) -> &str {
    let text = text.trim();
    if status != MessageStatus::Complete || !last_text {
        return text;
    }
    let (before, last) = text.rsplit_once('\n').unwrap_or(("", text));
    if last
        .trim()
        .trim_matches(['*', '_', '`'])
        .trim()
        .eq_ignore_ascii_case("GOAL MET")
    {
        before.trim_end()
    } else {
        text
    }
}

fn entry_at(message: &Message, at: EntryAt) -> Option<Entry<'_>> {
    match at {
        EntryAt::Thinking(index) => match message.parts.get(index)? {
            Part::Thinking { text, ended_at, .. } => Some(Entry::Thinking {
                text,
                ended: ended_at.is_some(),
                index,
            }),
            _ => None,
        },
        EntryAt::Tool(i) => message.tools.get(i).map(|tool| Entry::Tool(tool)),
    }
}

fn step_at<'a>(message: &'a Message, at: &StepAt) -> Option<Step<'a>> {
    let tool = |i: usize| message.tools.get(i).map(|tool| &**tool);
    Some(match at {
        StepAt::Text(index) => match message.parts.get(*index)? {
            Part::Text { text } => {
                // Only a finished reply's last text is read apart, so only one looks for it.
                let last_text = message.status == MessageStatus::Complete
                    && message
                        .parts
                        .iter()
                        .rposition(|part| matches!(part, Part::Text { .. }))
                        == Some(*index);
                Step::Text(display_text(text, message.status, last_text))
            }
            _ => return None,
        },
        StepAt::Thought(index) => match message.parts.get(*index)? {
            Part::Thinking { text, .. } => Step::Text(text.trim()),
            _ => return None,
        },
        StepAt::WholeText => Step::Text(display_text(&message.text, message.status, true)),
        StepAt::Work(entries) => Step::Work(
            entries
                .iter()
                .map(|entry| entry_at(message, *entry))
                .collect::<Option<_>>()?,
        ),
        StepAt::Agents(tools) => {
            Step::Agents(tools.iter().map(|&i| tool(i)).collect::<Option<_>>()?)
        }
        StepAt::Plan(index) => match message.parts.get(*index)? {
            Part::Plan { text } => Step::Plan(text),
            _ => return None,
        },
        StepAt::Approvals(ids) => Step::Approvals(
            ids.iter()
                .map(|&i| message.approvals.get(i).map(|a| a.id.as_str()))
                .collect::<Option<_>>()?,
        ),
        StepAt::Compaction(index) => match message.parts.get(*index)? {
            Part::Compaction { done, .. } => {
                // The agent went on past it, so it finished even if it never said so.
                let state = if *done || index + 1 < message.parts.len() {
                    Compaction::Compacted
                } else {
                    match message.status {
                        MessageStatus::Streaming => Compaction::Compacting,
                        MessageStatus::Complete => Compaction::Compacted,
                        MessageStatus::Error
                        | MessageStatus::Cancelled
                        | MessageStatus::Interrupted => Compaction::Stopped,
                    }
                };
                Step::Compaction(state)
            }
            _ => return None,
        },
        StepAt::Note(i) => Step::Note(tool(*i)?),
        // What the agent told the person with its message tool reads as the reply's own text.
        // Until its words arrive it shows nothing rather than a row; a call that failed without
        // any shows its card, which says why.
        StepAt::Card(i) => {
            let call = tool(*i)?;
            match call.said() {
                Some(said) => Step::Said(said),
                None if is_unsaid_message(call) => Step::Said(""),
                None => Step::Card(call),
            }
        }
    })
}

/// Whether the work this entry stands for is still going.
#[must_use]
pub fn entry_active(entry: &Entry) -> bool {
    match entry {
        Entry::Thinking { ended, .. } => !ended,
        Entry::Tool(tool) => is_running(tool),
    }
}

/// A stable identity for a row, so its details stay open as the reply grows.
#[must_use]
pub fn work_key(message: &Message, entry: &Entry) -> String {
    match entry {
        Entry::Thinking { index, .. } => format!("{}:t{index}", message.id),
        Entry::Tool(tool) => tool.id.clone(),
    }
}

/// "1 step", "7 steps".
#[must_use]
pub fn count_of(n: usize) -> String {
    if n == 1 {
        "1 step".into()
    } else {
        format!("{n} steps")
    }
}

/// How many actions a step holds, which is what a fold's count reads out.
fn size_of(step: &Step) -> usize {
    match step {
        Step::Work(entries) => entries.len(),
        Step::Agents(tools) => tools.len(),
        Step::Approvals(ids) => ids.len(),
        Step::Text(_) | Step::Plan(_) => 1,
        Step::Compaction(_) | Step::Note(_) | Step::Card(_) | Step::Said(_) => 0,
    }
}

/// Whether a settled turn folds, how many steps it hides, and how many actions those hold.
#[derive(Debug)]
pub struct FoldLayout {
    pub folds: bool,
    pub hidden: usize,
    pub actions: usize,
}

/// Whether a settled reply folds, which only one a steer cut short does, whole.
///
/// A reply's words are never folded away: each text stays in the chat between the groups of work
/// around it, and each group folds on its own. A stopped reply keeps a head line that says so.
pub fn fold_layout_of(message: &Message, steps: &[Step], streaming: bool) -> FoldLayout {
    let hidden = if message.cut_off { steps.len() } else { 0 };
    let cancelled = matches!(
        message.status,
        MessageStatus::Cancelled | MessageStatus::Interrupted
    );
    let folds =
        !streaming && message.status != MessageStatus::Error && (cancelled || message.cut_off);
    FoldLayout {
        folds,
        hidden,
        actions: steps[..hidden].iter().map(size_of).sum(),
    }
}

/// The head line of a settled turn, and what opening it would do.
#[derive(Debug)]
pub struct FoldSummary {
    pub label: String,
    pub action: Option<String>,
}

/// A turn under a second has no duration worth reading, so it says "Worked".
pub fn fold_head_of(message: &Message, actions: usize, open: bool) -> FoldSummary {
    let action = match (actions, open) {
        (0, _) => None,
        (_, true) => Some("Hide steps".into()),
        (n, false) => Some(count_of(n)),
    };
    if message.cut_off {
        return FoldSummary {
            label: "Superseded attempt".into(),
            action,
        };
    }
    let live: Vec<_> = message
        .background
        .iter()
        .filter(|t| t.status.is_live())
        .collect();
    if !live.is_empty() {
        let agents = live
            .iter()
            .all(|t| t.kind == "agent" || t.kind == "local_agent");
        let noun = if agents {
            "subagent"
        } else {
            "background task"
        };
        let plural = if live.len() == 1 { "" } else { "s" };
        return FoldSummary {
            label: format!("Waiting for {} {noun}{plural}", live.len()),
            action,
        };
    }
    let duration = message
        .finished_at
        .map(|end| end.saturating_sub(message.created_at))
        .filter(|took| *took >= 1000)
        .map(full_elapsed);
    let label = match (message.status, duration) {
        (MessageStatus::Cancelled, Some(d)) => format!("You stopped after {d}"),
        (MessageStatus::Cancelled, None) => "You stopped the response".into(),
        (MessageStatus::Interrupted, Some(d)) => format!("Interrupted after {d}"),
        (MessageStatus::Interrupted, None) => "Interrupted when Patchwork closed".into(),
        (_, Some(d)) => format!("Worked for {d}"),
        (_, None) => "Worked".into(),
    };
    FoldSummary { label, action }
}

/// Which steps a turn shows.
///
/// A closed fold keeps the steps after it, subagents still working, questions the agent asked,
/// compactions, Patchwork tool notes and cards, and what the agent told the person with its
/// message tool.
#[must_use]
pub fn shown(message: &Message, step: &Step, i: usize, hidden: usize) -> bool {
    i >= hidden
        || matches!(
            step,
            Step::Compaction(_) | Step::Note(_) | Step::Card(_) | Step::Said(_)
        )
        || matches!(step, Step::Agents(tools) if tools.iter().any(|t| is_running(t)))
        || matches!(step, Step::Approvals(ids) if ids.iter().any(|id| message
            .approvals
            .iter()
            .any(|a| a.id == *id && !a.questions.is_empty())))
}

/// The kinds of work a call can be, which decide both its icon and its wording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Edit,
    Command,
    Read,
    Search,
    Web,
    Agent,
    Skill,
    Other,
}

impl Action {
    /// The glyph a row shows for it.
    #[must_use]
    pub fn icon(self) -> IconName {
        match self {
            Action::Edit => IconName::NotePencil,
            Action::Command => IconName::Terminal,
            Action::Read => IconName::Eye,
            Action::Search => IconName::MagnifyingGlass,
            Action::Web => IconName::Globe,
            Action::Agent => IconName::Robot,
            Action::Skill => IconName::Books,
            Action::Other => IconName::Wrench,
        }
    }
}

/// The action a call does, across Claude Code, Codex, OpenCode and Antigravity.
#[must_use]
pub fn action_of(tool: &ToolCall) -> Action {
    if tool.subagent.is_some() {
        return Action::Agent;
    }
    action_named(&tool.name, &tool.summary)
}

/// The action a call named `name` with summary `summary` does, for a call known only by those.
#[must_use]
pub fn action_named(name: &str, summary: &str) -> Action {
    let action = match name {
        "Bash" | "BashOutput" | "Shell" | "shell" | "run_command" | "execute_command"
        | "exec_command" | "execute" => Action::Command,
        "Read" | "NotebookRead" | "view_file" => Action::Read,
        "Edit"
        | "Write"
        | "MultiEdit"
        | "NotebookEdit"
        | "write_to_file"
        | "replace_file_content"
        | "multi_replace_file_content" => Action::Edit,
        "Grep" | "Glob" | "LS" | "grep_search" | "find_by_name" | "list_dir" => Action::Search,
        "WebSearch" | "WebFetch" | "search_web" | "read_url_content" => Action::Web,
        "Skill" => Action::Skill,
        _ => Action::Other,
    };
    // Agents without a skill tool load a skill by reading its SKILL.md.
    let skill_file = summary == "SKILL.md" || summary.ends_with("/SKILL.md");
    if action == Action::Read && skill_file {
        Action::Skill
    } else {
        action
    }
}

#[must_use]
pub fn is_running(tool: &ToolCall) -> bool {
    matches!(tool.status, StepStatus::Running | StepStatus::Pending)
}

fn created(tool: &ToolCall) -> bool {
    tool.name == "Write"
        && tool
            .output
            .as_deref()
            .is_some_and(|o| o.starts_with("File created successfully"))
}

/// A row's label: what the call does while it runs, and what it did once done.
#[must_use]
pub fn tool_label(tool: &ToolCall) -> String {
    if action_of(tool) == Action::Agent {
        return tool
            .subagent
            .as_ref()
            .map(|s| {
                if s.description.is_empty() {
                    s.kind.clone()
                } else {
                    s.description.clone()
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| tool.name.clone());
    }
    label_named(&tool.name, &tool.summary, tool.status, created(tool))
}

/// The label of a call known only by its `name`, `summary` and `status`, worded as
/// [`tool_label`] words it; `created` says an edit made a new file.
#[must_use]
pub fn label_named(name: &str, summary: &str, status: StepStatus, created: bool) -> String {
    let running = matches!(status, StepStatus::Running | StepStatus::Pending);
    let verb = |doing: &str, done: &str| if running { doing } else { done }.to_string();
    match action_named(name, summary) {
        Action::Command => {
            if running {
                let word = summary.split_whitespace().next().unwrap_or("");
                let program = word.rsplit('/').next().filter(|w| !w.is_empty());
                format!("Running {}", program.unwrap_or("command"))
            } else if status == StepStatus::Error {
                if summary.is_empty() {
                    "Failed command".into()
                } else {
                    format!("Failed: {summary}")
                }
            } else if summary.is_empty() {
                "Ran command".into()
            } else {
                summary.into()
            }
        }
        Action::Read if summary.is_empty() => "Read file".into(),
        Action::Read => format!("{} {summary}", verb("Reading", "Read")),
        Action::Edit if summary.is_empty() => "Changed file".into(),
        Action::Edit => {
            let done = if created { "Created" } else { "Changed" };
            format!("{} {summary}", verb("Editing", done))
        }
        Action::Search if summary.is_empty() => "Searched files".into(),
        Action::Web if name == "WebFetch" => {
            format!("{} {summary}", verb("Fetching", "Fetched"))
        }
        Action::Web if summary.is_empty() => "Searched web".into(),
        Action::Search | Action::Web => format!("{} {summary}", verb("Searching", "Searched")),
        Action::Agent => name.to_string(),
        Action::Skill => {
            let skill = if name == "Skill" {
                summary
                    .strip_prefix("claude:")
                    .unwrap_or(summary)
                    .to_string()
            } else {
                let segments: Vec<&str> = summary.split('/').collect();
                segments
                    .len()
                    .checked_sub(2)
                    .and_then(|i| segments.get(i))
                    .map(std::string::ToString::to_string)
                    .unwrap_or_default()
            };
            if skill.is_empty() {
                verb("Loading skill", "Used skill")
            } else {
                format!("{} the {skill} skill", verb("Loading", "Used"))
            }
        }
        Action::Other => {
            let tool = if name.starts_with("mcp__") {
                name.rsplit("__").next().unwrap_or(name)
            } else if name == "MCP" {
                summary.rsplit('.').next().unwrap_or(summary)
            } else {
                name
            };
            format!("{} {tool}", verb("Using", "Used"))
        }
    }
}

/// A group of calls in a few words, by what they did in the order each kind first came:
/// "Read 3 files, ran 2 commands".
#[must_use]
pub fn work_summary(entries: &[Entry]) -> String {
    kinds_summary(entries.iter().map(|entry| match entry {
        Entry::Thinking { .. } => None,
        Entry::Tool(tool) => Some(action_of(tool)),
    }))
}

/// Steps in a few words, each an action or `None` for a thought, as [`work_summary`] words them.
#[must_use]
pub fn kinds_summary(steps: impl IntoIterator<Item = Option<Action>>) -> String {
    let mut kinds: Vec<(Option<Action>, usize)> = Vec::new();
    for kind in steps {
        match kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => kinds.push((kind, 1)),
        }
    }
    let summary = kinds
        .iter()
        .map(|&(kind, n)| {
            let (verb, noun) = match kind {
                None => return "thought".to_string(),
                Some(Action::Read) => ("read", "file"),
                Some(Action::Edit) => ("edited", "file"),
                Some(Action::Command) => ("ran", "command"),
                Some(Action::Search) => ("ran", "search"),
                Some(Action::Web) => ("ran", "web lookup"),
                Some(Action::Agent) => ("started", "subagent"),
                Some(Action::Skill) => ("used", "skill"),
                Some(Action::Other) => ("used", "tool"),
            };
            let plural = match (n, noun.ends_with("ch")) {
                (1, _) => String::new(),
                (_, true) => "es".into(),
                (_, false) => "s".into(),
            };
            format!("{verb} {n} {noun}{plural}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut chars = summary.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// A row's label.
#[must_use]
pub fn entry_label(entry: &Entry) -> String {
    match entry {
        Entry::Thinking { ended: false, .. } => "Thinking".into(),
        Entry::Thinking { .. } => "Thought".into(),
        Entry::Tool(tool) => tool_label(tool),
    }
}

/// What a row opens to show: a command and its output, or `whole`, the output read whole for
/// a call the chat holds only part of.
#[must_use]
pub fn details_of(tool: &ToolCall, whole: Option<&str>) -> String {
    let input = if action_of(tool) == Action::Command {
        format!("$ {}", tool.summary)
    } else {
        tool.summary.clone()
    };
    let output = whole.or(tool.output.as_deref()).map(str::to_owned);
    let joined = [Some(input), output]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    if joined.is_empty() {
        "No output".into()
    } else {
        joined
    }
}

/// The lines an edit added and removed; a `Write` that replaced a file shows none.
#[must_use]
pub fn lines_of(tool: &ToolCall) -> Option<(u32, u32)> {
    if tool.name == "Write" && !created(tool) {
        return None;
    }
    tool.lines.as_ref().map(|l| (l.added, l.removed))
}

/// What a command came to: the tests it ran, or else the exit code it failed with.
#[derive(Debug)]
pub enum CommandResult {
    Tests { passed: u64, failed: u64 },
    Exit(u64),
}

/// The number before " passed" or " failed" in a line, summed.
fn count_before(line: &str, word: &str) -> u64 {
    let mut total = 0;
    let mut rest = line;
    while let Some(at) = rest.find(word) {
        let digits: String = rest[..at]
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let after = rest[at + word.len()..].chars().next();
        if !digits.is_empty() && !after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            total += digits.parse::<u64>().unwrap_or(0);
        }
        rest = &rest[at + word.len()..];
    }
    total
}

pub fn command_result(tool: &ToolCall) -> Option<CommandResult> {
    let output = tool.output.as_deref().filter(|o| !o.is_empty())?;
    if action_of(tool) != Action::Command || is_running(tool) {
        return None;
    }
    let (mut passed, mut failed) = (0, 0);
    for line in output.lines() {
        if line.contains("Test Suites") || line.contains("Test Files") {
            continue;
        }
        passed += count_before(line, " passed");
        failed += count_before(line, " failed");
    }
    if passed + failed > 0 {
        return Some(CommandResult::Tests { passed, failed });
    }
    if tool.status != StepStatus::Error {
        return None;
    }
    let code: String = output
        .strip_prefix("Exit code ")?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    code.parse().ok().map(CommandResult::Exit)
}

/// The address of a local dev server a shell command started, as it printed it, such as
/// `http://localhost:5173/`; `None` for other commands and output that only mentions one.
///
/// Servers print their address on a line of its own or after a word such as "Local:"; an
/// address in quotes or after `=` is a value in code or a config file, which a command that
/// reads or searches files prints, and is not taken.
#[must_use]
pub fn local_url(tool: &ToolCall) -> Option<String> {
    const READERS: [&str; 14] = [
        "cat", "grep", "rg", "sed", "head", "tail", "less", "curl", "wget", "awk", "find", "git",
        "echo", "printf",
    ];
    if action_of(tool) != Action::Command || tool.status == StepStatus::Error {
        return None;
    }
    let output = tool.output.as_deref()?;
    let first = tool
        .summary
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .rsplit('/')
        .next()
        .unwrap_or_default();
    if READERS.contains(&first) {
        return None;
    }
    output.lines().find_map(url_on_line)
}

/// The local address with a port on `line`, unless it is quoted or assigned.
fn url_on_line(line: &str) -> Option<String> {
    for scheme in ["http://", "https://"] {
        let mut from = 0;
        while let Some(at) = line[from..].find(scheme).map(|i| i + from) {
            from = at + scheme.len();
            let before = line[..at].trim_end();
            // A Markdown link's target is text a command printed, not a server's address.
            if before.ends_with("](")
                || matches!(before.chars().last(), Some('"' | '\'' | '=' | '`'))
            {
                continue;
            }
            let url: String = line[at..]
                .chars()
                .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`' | ')' | ','))
                .collect();
            let url = url.trim_end_matches(['.', ';', ':']);
            let rest = &url[scheme.len()..];
            let host_port = rest.split('/').next().unwrap_or_default();
            let Some((host, port)) = host_port.rsplit_once(':') else {
                continue;
            };
            let local = matches!(
                host,
                "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]"
            );
            if local && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
                return Some(url.replacen("0.0.0.0", "localhost", 1).replacen(
                    "[::]",
                    "localhost",
                    1,
                ));
            }
        }
    }
    None
}

/// A reply that only says the goal was cleared reads as a notice, not a message.
#[must_use]
pub fn is_goal_cleared_reply(text: &str) -> bool {
    text.trim_start().starts_with("Goal cleared")
}
