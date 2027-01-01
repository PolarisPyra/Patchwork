//! The commands a message can be that the app reads itself: `/compact` and `/goal`.

/// What `/goal` accepts on DeepSeek's API, shown when the command is incomplete or no goal is set,
/// as the DeepSeek harness command prints it.
pub const GOAL_USAGE: &str = "Usage: /goal [<objective>|clear|edit <objective>|pause|resume]";

/// `/goal`, alone or with arguments, which runs as a turn of its own.
#[must_use]
pub fn is_goal_command(text: &str) -> bool {
    text.trim_start()
        .strip_prefix("/goal")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// `/compact`, alone or with instructions for the summary.
#[must_use]
pub fn is_compact_command(text: &str) -> bool {
    text.trim_start()
        .strip_prefix("/compact")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// What a `/goal` message asks: `/goal` alone shows the goal; `clear` (or one of Claude's aliases
/// for it), `pause`, and `resume` act on it; anything else is a new objective.
#[derive(Debug)]
pub enum GoalCommand<'a> {
    Show,
    Clear,
    Pause,
    Resume,
    Set(&'a str),
}

/// The words after `/goal`, or None when `text` is no `/goal` message.
#[must_use]
pub fn goal_argument(text: &str) -> Option<&str> {
    is_goal_command(text).then(|| text.trim()["/goal".len()..].trim())
}

/// What the `/goal` message `text` asks, or None when it is none.
#[must_use]
pub fn goal_command(text: &str) -> Option<GoalCommand<'_>> {
    let arg = goal_argument(text)?;
    Some(match arg.to_lowercase().as_str() {
        "" => GoalCommand::Show,
        "clear" | "stop" | "off" | "reset" | "none" | "cancel" => GoalCommand::Clear,
        "pause" => GoalCommand::Pause,
        "resume" => GoalCommand::Resume,
        _ => GoalCommand::Set(arg),
    })
}

/// What a `/goal` message asks on DeepSeek's API models, whose goal command follows the DeepSeek
/// harness `/goal`.
///
/// It adds `edit <objective>`, which changes the current objective without changing its phase,
/// and `edit` alone, which is refused.
#[derive(Debug)]
pub enum DeepSeekGoalCommand<'a> {
    Show,
    Clear,
    Pause,
    Resume,
    /// `/goal edit <objective>`: the current objective changes to `<objective>`.
    Edit(&'a str),
    /// `/goal edit` with no replacement objective.
    InvalidEdit,
    Set(&'a str),
}

/// What the `/goal` message `text` asks on DeepSeek's API models, or None when it is none.
///
/// The grammar follows the DeepSeek harness `/goal` command: `clear`, `pause`, `resume`, and `edit`
/// count as control words only when they fill the input, and `edit` takes its replacement objective
/// inline after whitespace. Every other non-empty argument is an objective, so
/// `/goal pause after verification` sets that literal objective.
#[must_use]
pub fn deepseek_goal_command(text: &str) -> Option<DeepSeekGoalCommand<'_>> {
    let arg = goal_argument(text)?;
    Some(match arg.to_lowercase().as_str() {
        "" => DeepSeekGoalCommand::Show,
        "clear" | "stop" | "off" | "reset" | "none" | "cancel" => DeepSeekGoalCommand::Clear,
        "pause" => DeepSeekGoalCommand::Pause,
        "resume" => DeepSeekGoalCommand::Resume,
        "edit" => DeepSeekGoalCommand::InvalidEdit,
        _ => match edit_objective(arg) {
            Some(objective) => DeepSeekGoalCommand::Edit(objective),
            None => DeepSeekGoalCommand::Set(arg),
        },
    })
}

/// The replacement objective of `/goal edit <objective>`: `arg` starts with `edit` in any case and
/// the whitespace that follows it, and the objective is the trimmed rest. None for any other text.
fn edit_objective(arg: &str) -> Option<&str> {
    let head = arg.as_bytes().get(..4)?;
    if !head.eq_ignore_ascii_case(b"edit") {
        return None;
    }
    let rest = arg.get(4..)?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim())
        .filter(|objective| !objective.is_empty())
}
