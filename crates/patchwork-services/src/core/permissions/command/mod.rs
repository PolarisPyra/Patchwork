//! Reading a shell command line the way a rule names it: its program and subcommand, past assignments and wrappers.
mod code;
mod expand;
mod split;
mod wrappers;

pub(super) use code::{does_more, handed_code, may_run};
pub(super) use split::split_writes;

/// Programs whose first argument names what they do, so a rule names both.
const SUBCOMMANDS: [&str; 16] = [
    "git",
    "cargo",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "uv",
    "go",
    "docker",
    "kubectl",
    "gh",
    "pip",
    "rustup",
    "systemctl",
    "brew",
    "pacman",
];

/// The leading words a rule for `words` names: the program, and its subcommand for the programs
/// that have one.
pub(super) fn command_prefix(words: &[String]) -> String {
    let Some(program) = words.first() else {
        return String::new();
    };
    let program = program.rsplit('/').next().unwrap_or(program);
    match words.get(1) {
        Some(sub)
            if SUBCOMMANDS.contains(&program)
                && sub
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':')
                && !sub.starts_with('-') =>
        {
            format!("{program} {sub}")
        }
        _ => program.into(),
    }
}

/// Words the shell reads before a command without their being one: `{ rm x; }`, `then rm x`,
/// `done`.
const RESERVED: [&str; 17] = [
    "{", "}", "!", "if", "then", "elif", "else", "fi", "while", "until", "for", "select", "do",
    "done", "case", "esac", "function",
];

/// Whether the shell reads `word` before a command without its being one.
fn is_reserved(word: &str) -> bool {
    RESERVED.contains(&word)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}
