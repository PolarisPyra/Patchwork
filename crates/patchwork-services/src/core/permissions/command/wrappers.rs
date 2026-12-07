/// Variables that change only how a program reports, never what it runs, so setting one before a
/// command leaves a rule for the command answering for it.
pub(super) const HARMLESS_VARIABLES: [&str; 14] = [
    "RUST_LOG",
    "RUST_BACKTRACE",
    "CARGO_TERM_COLOR",
    "NO_COLOR",
    "FORCE_COLOR",
    "CLICOLOR",
    "TERM",
    "COLUMNS",
    "LANG",
    "LC_ALL",
    "TZ",
    "CI",
    "NODE_ENV",
    "DEBUG",
];

/// Programs that run the command named after them, so a rule for that command covers them too.
pub(super) const WRAPPERS: [&str; 33] = [
    "env",
    "command",
    "builtin",
    "exec",
    "eval",
    "nohup",
    "nice",
    "xargs",
    "sudo",
    "doas",
    "timeout",
    "setsid",
    "stdbuf",
    "ionice",
    "chrt",
    "taskset",
    "flock",
    "watch",
    "unbuffer",
    "busybox",
    "pkexec",
    "su",
    "run0",
    "chroot",
    "nsenter",
    "unshare",
    "systemd-run",
    "script",
    "parallel",
    "ssh",
    "strace",
    "ltrace",
    "time",
];

/// Whether a word after a wrapper is one of its own settings and not the command it runs: a
/// flag, or a number, duration, range or mask such as `5`, `2.5s`, `0-3` and `0x3`.
fn is_setting(word: &str) -> bool {
    let value = word.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(word);
    word.starts_with('-')
        || (value.starts_with(|c: char| c.is_ascii_digit())
            && value
                .chars()
                .all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ',' | '-' | ':' | 'x')))
}

/// The flags of a wrapper that are followed by a value of their own, which is then not the command
/// it runs: `sudo -u bob rm`, `env -u HOME rm`, `timeout -s KILL 5 rm`, `xargs -I {} rm {}`.
const VALUE_FLAGS: [(&str, &[&str]); 20] = [
    (
        "sudo",
        &[
            "-u",
            "-g",
            "-h",
            "-p",
            "-C",
            "-D",
            "-R",
            "-T",
            "-U",
            "-r",
            "-t",
            "--user",
            "--group",
            "--host",
            "--prompt",
            "--chdir",
            "--chroot",
            "--role",
            "--type",
            "--other-user",
            "--close-from",
            "--command-timeout",
        ],
    ),
    ("doas", &["-u", "-C"]),
    (
        "env",
        &["-u", "-C", "-S", "--unset", "--chdir", "--split-string"],
    ),
    ("timeout", &["-s", "-k", "--signal", "--kill-after"]),
    (
        "xargs",
        &[
            "-I",
            "-d",
            "-a",
            "-E",
            "-n",
            "-P",
            "-L",
            "-s",
            "--delimiter",
            "--arg-file",
            "--max-args",
            "--max-procs",
            "--max-lines",
            "--max-chars",
        ],
    ),
    ("stdbuf", &["-i", "-o", "-e"]),
    ("exec", &["-a"]),
    (
        "flock",
        &[
            "-w",
            "-E",
            "-c",
            "--timeout",
            "--conflict-exit-code",
            "--command",
        ],
    ),
    ("pkexec", &["--user"]),
    (
        "su",
        &[
            "-u",
            "-s",
            "-g",
            "-G",
            "-c",
            "--shell",
            "--group",
            "--supp-group",
            "--command",
        ],
    ),
    (
        "run0",
        &[
            "-u",
            "--user",
            "-g",
            "--group",
            "--unit",
            "--description",
            "--slice",
            "--chdir",
            "--setenv",
            "--background",
        ],
    ),
    ("chroot", &["--userspec", "--groups"]),
    (
        "nsenter",
        &["-t", "--target", "-S", "--setuid", "-G", "--setgid"],
    ),
    ("time", &["-o", "--output", "-f", "--format"]),
    (
        "unshare",
        &[
            "-R",
            "--root",
            "-w",
            "--wd",
            "-S",
            "-G",
            "--map-user",
            "--map-group",
        ],
    ),
    (
        "systemd-run",
        &[
            "-u",
            "--unit",
            "-p",
            "--property",
            "-d",
            "--description",
            "--slice",
            "--uid",
            "--gid",
            "--working-directory",
            "-E",
            "--setenv",
        ],
    ),
    (
        "script",
        &[
            "-c",
            "--command",
            "-t",
            "--timing",
            "-T",
            "--log-timing",
            "-I",
            "--log-in",
            "-O",
            "--log-out",
            "-B",
            "--log-io",
        ],
    ),
    (
        "ssh",
        &[
            "-i", "-l", "-p", "-o", "-F", "-J", "-L", "-R", "-D", "-W", "-c", "-b", "-E", "-S",
            "-w",
        ],
    ),
    (
        "strace",
        &[
            "-e", "-o", "-p", "-P", "-s", "-u", "-E", "-S", "-O", "-a", "-I",
        ],
    ),
    (
        "ltrace",
        &["-e", "-o", "-p", "-s", "-u", "-x", "-l", "-F", "-S"],
    ),
];

/// How many of the words after the wrapper `program` are its own settings and their values.
pub(super) fn own_words(program: &str, rest: &[String]) -> usize {
    let valued = VALUE_FLAGS
        .iter()
        .find(|(wrapper, _)| *wrapper == program)
        .map_or(&[][..], |(_, flags)| *flags);
    let takes_value = |word: &str| {
        if valued.contains(&word) {
            return true;
        }
        if word.len() <= 2 || word.starts_with("--") || !word.starts_with('-') {
            return false;
        }
        let body = &word[1..];
        if !body.chars().all(char::is_alphanumeric) {
            return false;
        }
        let Some(last) = body.chars().last() else {
            return false;
        };
        let prefix = &body[..body.len() - last.len_utf8()];
        let is_short_valued = |ch: char| {
            valued
                .iter()
                .any(|flag| flag.len() == 2 && flag.starts_with('-') && flag.ends_with(ch))
        };
        is_short_valued(last) && !prefix.chars().any(is_short_valued)
    };
    let mut own = 0;
    while let Some(word) = rest.get(own).filter(|word| is_setting(word)) {
        own += 1;
        if takes_value(word) && own < rest.len() {
            own += 1;
        }
    }
    own
}

/// The options git takes before its subcommand that are followed by a value of their own.
const GIT_VALUE_OPTIONS: [&str; 7] = [
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--config-env",
    "--super-prefix",
];

/// `git` and its subcommand without the options written between them, so a rule for `git push`
/// covers `git -C . push`. None when there are no such options.
pub(super) fn git_without_options(words: &[String]) -> Option<Vec<String>> {
    let mut at = 1;
    while let Some(word) = words.get(at).filter(|word| word.starts_with('-')) {
        at += if GIT_VALUE_OPTIONS.contains(&word.as_str()) {
            2
        } else {
            1
        };
    }
    (at > 1 && at < words.len()).then(|| {
        let mut plain = vec![words[0].clone()];
        plain.extend_from_slice(&words[at..]);
        plain
    })
}
