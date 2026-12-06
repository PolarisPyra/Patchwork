//! The commands that plainly write nothing, which run whoever is working in the folder.

/// What a command must not hold to be read word by word: anything that runs a second command, or
/// sends output to a file.
const SHELL: [char; 11] = ['>', '<', '|', '&', ';', '$', '`', '(', ')', '\n', '\r'];

/// Programs that only read, whatever they are given.
const READERS: [&str; 8] = ["cat", "grep", "head", "ls", "pwd", "stat", "tail", "wc"];

/// Git's commands that only read, without the options in [`GIT_WRITES`].
const GIT_READERS: [&str; 4] = ["diff", "log", "show", "status"];

/// What makes git write a file or run a program.
const GIT_WRITES: [&str; 3] = ["--output", "--ext-diff", "--textconv"];

/// Whether `command` plainly writes nothing. Anything not known to only read counts as writing.
pub(crate) fn only_reads(command: &str) -> bool {
    let command = command.trim();
    if command.contains(SHELL) {
        return false;
    }
    let mut words = command.split_whitespace();
    match words.next() {
        Some("git") => {
            words.next().is_some_and(|word| GIT_READERS.contains(&word))
                && !words.any(|word| GIT_WRITES.iter().any(|option| word.starts_with(option)))
        }
        Some(program) => READERS.contains(&program),
        None => true,
    }
}
