//! The commands that plainly write nothing, which run whoever is working in the folder.

const SHELL: [char; 11] = ['>', '<', '|', '&', ';', '$', '`', '(', ')', '\n', '\r'];

const READERS: [&str; 8] = ["cat", "grep", "head", "ls", "pwd", "stat", "tail", "wc"];

const GIT_READERS: [&str; 4] = ["diff", "log", "show", "status"];

fn is_git_write_option(word: &str) -> bool {
    let flag = word.split_once('=').map_or(word, |(flag, _)| flag);
    (flag.len() >= 5 && "--output".starts_with(flag)) || matches!(flag, "--ext-diff" | "--textconv")
}

pub(crate) fn only_reads(command: &str) -> bool {
    let command = command.trim();
    if command.contains(SHELL) {
        return false;
    }
    let mut words = command.split_whitespace();
    match words.next() {
        Some("git") => {
            words.next().is_some_and(|word| GIT_READERS.contains(&word))
                && !words.any(is_git_write_option)
        }
        Some(program) => READERS.contains(&program),
        None => true,
    }
}
