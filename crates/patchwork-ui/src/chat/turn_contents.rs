//! What a turn holds, derived from its message. Plain functions of the message, so every view
//! folds and words a turn alike.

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

/// Whether a call's result is drawn as a card: a Patchwork tool that shows one, an MCP app's
/// view, or OpenCode's code (`Execute`) when what it returned is a Patchwork tool's card.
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
        || output.is_some_and(|o| patchwork_domain::chats::app_view(o).is_some())
        || (tool.name == "Execute"
            && output.is_some_and(|o| patchwork_domain::chats::ToolCard::parse(o).is_some()))
}

/// Whether `call` is a message to the person still on its way, its words not yet known.
fn is_unsaid_message(call: &ToolCall) -> bool {
    patchwork_domain::chats::is_message_call(&call.name, &call.summary)
        && matches!(call.status, StepStatus::Running | StepStatus::Pending)
}

/// Calls that keep a plan the composer already shows, so the turn does not repeat it.
const HIDDEN_TOOLS: [&str; 5] = [
    "TodoWrite",
    "TaskCreate",
    "TaskUpdate",
    "TaskList",
    "TaskGet",
];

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
    StepPlan::of(message, view)
        .steps(message)
        .unwrap_or_default()
}

/// Where each step of a reply is in its message, so one step is read again without the rest.
#[derive(Debug)]
pub struct StepPlan {
    steps: Vec<StepAt>,
    view: StepView,
    shape: [usize; 5],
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
fn shape_of(message: &Message) -> [usize; 5] {
    let last = match message.parts.last() {
        Some(Part::Text { text } | Part::Thinking { text, .. } | Part::Plan { text }) => text.len(),
        _ => 0,
    };
    [
        message.parts.len(),
        message.tools.len(),
        message.approvals.len(),
        message.text.len(),
        last,
    ]
}

impl StepPlan {
    /// The steps of `message` as `steps_of` reads them.
    #[must_use]
    pub fn of(message: &Message, view: StepView) -> Self {
        let notes = view.notes;
        // By id, as a long turn has hundreds of calls to look up.
        let mut tools = std::collections::HashMap::new();
        for (i, t) in message.tools.iter().enumerate() {
            if t.parent.is_none() && !HIDDEN_TOOLS.contains(&t.name.as_str()) {
                tools.entry(t.id.as_str()).or_insert(i);
            }
        }
        let mut steps: Vec<StepAt> = Vec::new();
        let push = |steps: &mut Vec<StepAt>, entry: EntryAt| {
            if let EntryAt::Tool(i) = entry {
                let tool = &message.tools[i];
                if shows_card(tool) {
                    steps.push(StepAt::Card(i));
                    return;
                }
                if notes && patchwork_tool(tool).is_some() {
                    steps.push(StepAt::Note(i));
                    return;
                }
                // A subagent is its own card, however many of them ran in a row.
                if tool.subagent.is_some() {
                    match steps.last_mut() {
                        Some(StepAt::Agents(tools)) => tools.push(i),
                        _ => steps.push(StepAt::Agents(vec![i])),
                    }
                    return;
                }
            }
            match steps.last_mut() {
                Some(StepAt::Work(entries)) => entries.push(entry),
                _ => steps.push(StepAt::Work(vec![entry])),
            }
        };
        if message.parts.is_empty() {
            for t in &message.tools {
                if let Some(&i) = tools.get(t.id.as_str()) {
                    push(&mut steps, EntryAt::Tool(i));
                }
            }
            if !message.text.trim().is_empty() {
                steps.push(StepAt::WholeText);
            }
        } else {
            for (index, part) in message.parts.iter().enumerate() {
                let entry = match part {
                    Part::Text { text } => {
                        if !text.trim().is_empty() {
                            steps.push(StepAt::Text(index));
                        }
                        continue;
                    }
                    Part::Plan { .. } => {
                        steps.push(StepAt::Plan(index));
                        continue;
                    }
                    Part::Compaction { .. } => {
                        steps.push(StepAt::Compaction(index));
                        continue;
                    }
                    Part::Approval { id } => {
                        let Some(at) = message.approvals.iter().position(|a| &a.id == id) else {
                            continue;
                        };
                        match steps.last_mut() {
                            Some(StepAt::Approvals(ids)) => ids.push(at),
                            _ => steps.push(StepAt::Approvals(vec![at])),
                        }
                        continue;
                    }
                    Part::Thinking { text, .. } => {
                        if text.trim().is_empty() {
                            continue;
                        }
                        if view.thoughts {
                            steps.push(StepAt::Thought(index));
                            continue;
                        }
                        EntryAt::Thinking(index)
                    }
                    Part::Tool { id } => match tools.get(id.as_str()) {
                        Some(&i) => EntryAt::Tool(i),
                        None => continue,
                    },
                };
                push(&mut steps, entry);
            }
        }
        Self {
            steps,
            view,
            shape: shape_of(message),
        }
    }

    /// Whether the plan still reads `message` with `view` as it was made.
    #[must_use]
    pub fn fits(&self, message: &Message, view: StepView) -> bool {
        self.view == view && self.shape == shape_of(message)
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

fn step_at<'a>(message: &'a Message, at: &StepAt) -> Option<Step<'a>> {
    let tool = |i: usize| message.tools.get(i).map(|tool| &**tool);
    Some(match at {
        StepAt::Text(index) => match message.parts.get(*index)? {
            Part::Text { text } => {
                let last_text = message
                    .parts
                    .iter()
                    .rposition(|part| matches!(part, Part::Text { .. }));
                Step::Text(display_text(
                    text,
                    message.status,
                    last_text == Some(*index),
                ))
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
                .map(|entry| match *entry {
                    EntryAt::Thinking(index) => match message.parts.get(index)? {
                        Part::Thinking { text, ended_at, .. } => Some(Entry::Thinking {
                            text,
                            ended: ended_at.is_some(),
                            index,
                        }),
                        _ => None,
                    },
                    EntryAt::Tool(i) => tool(i).map(Entry::Tool),
                })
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
