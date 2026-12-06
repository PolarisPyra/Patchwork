//! Reading a shell command line the way a rule names it: its program and subcommand, past assignments and wrappers.

// Rust guideline compliant 2026-10-09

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

/// Variables that change only how a program reports, never what it runs, so setting one before a
/// command leaves a rule for the command answering for it.
const HARMLESS_VARIABLES: [&str; 14] = [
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
const WRAPPERS: [&str; 33] = [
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
fn own_words(program: &str, rest: &[String]) -> usize {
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
fn git_without_options(words: &[String]) -> Option<Vec<String>> {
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

/// `split_command`, with the files the line writes by `>` and `>>` apart, rather than counting
/// against it: an Edit rule, not a command rule, answers for them.
pub(super) fn split_writes(line: &str) -> (Vec<Vec<String>>, bool, Vec<String>) {
    split_writes_depth(line, 0)
}

fn extract_balanced_parens(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> (String, bool) {
    let mut inner = String::new();
    let mut depth: usize = 1;
    let mut in_single = false;
    let mut in_ansi_single = false;
    let mut in_double = false;
    while let Some(c) = chars.next() {
        if in_ansi_single {
            if c == '\\' {
                inner.push(c);
                if let Some(next) = chars.next() {
                    inner.push(next);
                }
                continue;
            }
            if c == '\'' {
                in_ansi_single = false;
            }
            inner.push(c);
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            inner.push(c);
            continue;
        }
        if in_double {
            if c == '\\' {
                inner.push(c);
                if let Some(next) = chars.next() {
                    inner.push(next);
                }
                continue;
            }
            if c == '"' {
                in_double = false;
            }
            inner.push(c);
            continue;
        }
        match c {
            '\\' => {
                inner.push(c);
                if let Some(next) = chars.next() {
                    inner.push(next);
                }
            }
            '$' if chars.peek() == Some(&'\'') => {
                in_ansi_single = true;
                inner.push(c);
                if let Some(q) = chars.next() {
                    inner.push(q);
                }
            }
            '\'' => {
                in_single = true;
                inner.push(c);
            }
            '"' => {
                in_double = true;
                inner.push(c);
            }
            '(' => {
                depth += 1;
                inner.push(c);
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return (inner, true);
                }
                inner.push(c);
            }
            _ => inner.push(c),
        }
    }
    (inner, false)
}

fn extract_backtick(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> (String, bool) {
    let mut inner = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    if !matches!(next, '`' | '\\' | '$' | '"') {
                        inner.push('\\');
                    }
                    inner.push(next);
                }
            }
            '`' => return (inner, true),
            _ => inner.push(c),
        }
    }
    (inner, false)
}

fn clean_redirect_target(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let unquoted = if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        let inner = &raw[1..raw.len() - 1];
        if inner.contains('\'') {
            return None;
        }
        inner
    } else if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        if inner.contains(['"', '$', '`', '\\']) {
            return None;
        }
        inner
    } else {
        if raw.contains(['\'', '"', '$', '`', '*', '?', '[', '{', '(', '\\']) {
            return None;
        }
        raw
    };
    if unquoted.is_empty() {
        return None;
    }
    let tilde_ok = match unquoted.strip_prefix("~/") {
        Some(rest) => !rest.contains('~'),
        None => !unquoted.contains('~'),
    };
    tilde_ok.then(|| unquoted.to_string())
}

fn split_writes_depth(line: &str, depth: u8) -> (Vec<Vec<String>>, bool, Vec<String>) {
    if depth > 8 {
        return (Vec::new(), false, Vec::new());
    }
    let mut writes: Vec<String> = Vec::new();
    let mut segments: Vec<Vec<String>> = Vec::new();
    let mut extra_out: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut safe = true;
    let mut chars = line.chars().peekable();
    let end_word = |word: &mut String, in_word: &mut bool, words: &mut Vec<String>| {
        if *in_word {
            words.push(std::mem::take(word));
            *in_word = false;
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '#' if !in_word => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            '\'' => {
                in_word = true;
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == '\'' {
                        closed = true;
                        break;
                    }
                    word.push(c);
                }
                safe &= closed;
            }
            '"' => {
                in_word = true;
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' if chars.peek() == Some(&'\n') => {
                            chars.next();
                        }
                        '\\' => word.extend(chars.next()),
                        '`' => {
                            safe = false;
                            let (inner, ok) = extract_backtick(&mut chars);
                            safe &= ok;
                            let (sub, _, sub_writes) = split_writes_depth(&inner, depth + 1);
                            extra_out.extend(sub);
                            writes.extend(sub_writes);
                            word.push('`');
                        }
                        '$' if chars.peek() == Some(&'(') => {
                            chars.next();
                            safe = false;
                            let (inner, ok) = extract_balanced_parens(&mut chars);
                            safe &= ok;
                            let (sub, _, sub_writes) = split_writes_depth(&inner, depth + 1);
                            extra_out.extend(sub);
                            writes.extend(sub_writes);
                            word.push_str("$(");
                        }
                        _ => word.push(c),
                    }
                }
                safe &= closed;
            }
            '\\' if chars.peek() == Some(&'\n') => {
                chars.next();
            }
            '\\' => {
                in_word = true;
                word.extend(chars.next());
            }
            '`' | '(' | ')' => {
                safe = false;
                end_word(&mut word, &mut in_word, &mut words);
                segments.push(std::mem::take(&mut words));
            }
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                safe = false;
                in_word = true;
                word.push_str("$'");
                let mut closed = false;
                while let Some(c) = chars.next() {
                    match c {
                        '\'' => {
                            word.push(c);
                            closed = true;
                            break;
                        }
                        '\\' => {
                            word.push(c);
                            word.extend(chars.next());
                        }
                        _ => word.push(c),
                    }
                }
                safe &= closed;
            }
            '$' if chars.peek() == Some(&'(') => {
                safe = false;
                in_word = true;
                word.push(c);
            }
            '>' | '<' => {
                if chars.peek() == Some(&'(') {
                    chars.next();
                    safe = false;
                    end_word(&mut word, &mut in_word, &mut words);
                    let (inner, ok) = extract_balanced_parens(&mut chars);
                    safe &= ok;
                    let (sub, _, sub_writes) = split_writes_depth(&inner, depth + 1);
                    extra_out.extend(sub);
                    writes.extend(sub_writes);
                    continue;
                }
                if in_word && word.chars().all(|c| c.is_ascii_digit()) {
                    word.clear();
                    in_word = false;
                }
                end_word(&mut word, &mut in_word, &mut words);
                if c == '<' {
                    safe = false;
                    continue;
                }
                if matches!(chars.peek(), Some('>' | '|')) {
                    chars.next();
                }
                if chars.peek() == Some(&'&') {
                    chars.next();
                    if chars.peek() == Some(&'-') {
                        chars.next();
                        continue;
                    }
                    if chars.peek().is_some_and(char::is_ascii_digit) {
                        while chars.peek().is_some_and(char::is_ascii_digit) {
                            chars.next();
                        }
                        continue;
                    }
                }
                while chars.peek().is_some_and(|c| *c == ' ' || *c == '\t') {
                    chars.next();
                }
                let mut file = String::new();
                let mut quote: Option<char> = None;
                while let Some(&c) = chars.peek() {
                    if let Some(q) = quote {
                        file.push(c);
                        chars.next();
                        if c == q {
                            quote = None;
                        }
                        continue;
                    }
                    if c.is_whitespace() || matches!(c, ';' | '&' | '|') {
                        break;
                    }
                    if matches!(c, '\'' | '"') && file.is_empty() {
                        quote = Some(c);
                    }
                    file.push(c);
                    chars.next();
                }
                if quote.is_some() || file.is_empty() {
                    safe = false;
                } else if file != "/dev/null" {
                    if let Some(cleaned) = clean_redirect_target(&file) {
                        if cleaned != "/dev/null" {
                            writes.push(cleaned);
                        }
                    } else {
                        safe = false;
                    }
                }
            }
            ';' | '&' | '|' | '\n' => {
                end_word(&mut word, &mut in_word, &mut words);
                if matches!(c, '&' | '|') && chars.peek() == Some(&c) {
                    chars.next();
                }
                segments.push(std::mem::take(&mut words));
            }
            c if c.is_whitespace() => end_word(&mut word, &mut in_word, &mut words),
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    end_word(&mut word, &mut in_word, &mut words);
    segments.push(words);

    let mut out = Vec::new();
    for words in &segments {
        safe &= add_command_depth(words, &mut out, &mut writes, depth);
    }
    out.extend(extra_out);
    (out, safe, writes)
}

fn flag_value<'a>(words: &'a [String], short: &str, long: &str) -> Option<&'a str> {
    let short_ch = short.strip_prefix('-').and_then(|s| s.chars().next());
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        if w == short || w == long {
            return words.get(i + 1).map(String::as_str);
        }
        if let Some(rest) = w.strip_prefix(long).and_then(|r| r.strip_prefix('=')) {
            return Some(rest);
        }
        if let Some(ch) = short_ch
            && w.starts_with('-')
            && !w.starts_with("--")
            && w.len() > 2
            && let Some(pos) = w[1..].find(ch)
        {
            let after = &w[1 + pos + ch.len_utf8()..];
            if after.is_empty() {
                return words.get(i + 1).map(String::as_str);
            }
            return Some(after);
        }
        i += 1;
    }
    None
}

fn add_command_depth(
    words: &[String],
    out: &mut Vec<Vec<String>>,
    writes: &mut Vec<String>,
    depth: u8,
) -> bool {
    if depth > 8 {
        return false;
    }
    let reserved = words.iter().take_while(|w| is_reserved(w)).count();
    if words[..reserved]
        .last()
        .is_some_and(|w| matches!(w.as_str(), "for" | "select" | "case"))
    {
        return true;
    }
    let words = &words[reserved..];
    let assignments = words.iter().take_while(|w| is_assignment(w)).count();
    let mut safe = words[..assignments].iter().all(|w| {
        w.split_once('=')
            .is_some_and(|(name, _)| HARMLESS_VARIABLES.contains(&name))
    });
    let words = &words[assignments..];
    let Some(raw_program) = words.first() else {
        return safe;
    };
    if raw_program.contains(['$', '`', '*', '?', '[', '{', '\n']) {
        safe = false;
    }
    let program = raw_program.rsplit('/').next().unwrap_or_default();
    if matches!(
        program,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash" | "fish"
    ) {
        let flag = words[1..]
            .iter()
            .position(|w| w.starts_with('-') && !w.starts_with("--") && w.contains('c'));
        if let Some((at, script)) = flag.and_then(|at| Some((at, words.get(at + 2)?))) {
            if !words[1..=at].iter().all(|w| w.starts_with('-')) {
                out.push(words.to_vec());
            }
            let (inner, inner_safe, inner_writes) = split_writes_depth(script, depth + 1);
            out.extend(inner);
            writes.extend(inner_writes);
            return safe && inner_safe;
        }
    }
    out.push(words.to_vec());
    if WRAPPERS.contains(&program) {
        let mut own = own_words(program, &words[1..]);
        match program {
            "eval" => {
                safe = false;
                if 1 + own < words.len() {
                    let joined = words[1 + own..].join(" ");
                    let (inner, _, inner_writes) = split_writes_depth(&joined, depth + 1);
                    out.extend(inner);
                    writes.extend(inner_writes);
                }
            }
            "env" => {
                if let Some(split_str) = flag_value(&words[1..=own], "-S", "--split-string") {
                    safe = false;
                    let (inner, _, inner_writes) = split_writes_depth(split_str, depth + 1);
                    out.extend(inner);
                    writes.extend(inner_writes);
                }
                safe &= add_command_depth(&words[1 + own..], out, writes, depth + 1);
            }
            "flock" | "su" | "script" => {
                if let Some(script) = flag_value(&words[1..=own], "-c", "--command") {
                    safe = false;
                    let (inner, _, inner_writes) = split_writes_depth(script, depth + 1);
                    out.extend(inner);
                    writes.extend(inner_writes);
                }
                if program == "flock" && own + 1 < words.len() {
                    own += 1;
                }
                if 1 + own < words.len() {
                    safe &= add_command_depth(&words[1 + own..], out, writes, depth + 1);
                }
            }
            "ssh" => {
                safe = false;
                if own + 1 < words.len() {
                    own += 1;
                }
                if 1 + own < words.len() {
                    let joined = words[1 + own..].join(" ");
                    let (inner, _, inner_writes) = split_writes_depth(&joined, depth + 1);
                    out.extend(inner);
                    writes.extend(inner_writes);
                }
            }
            "chroot" => {
                if own + 1 < words.len() {
                    own += 1;
                }
                if 1 + own < words.len() {
                    safe &= add_command_depth(&words[1 + own..], out, writes, depth + 1);
                }
            }
            _ => {
                safe &= add_command_depth(&words[1 + own..], out, writes, depth + 1);
            }
        }
    }
    if program == "git"
        && let Some(plain) = git_without_options(words)
    {
        out.push(plain);
    }
    if program == "find" {
        for (at, word) in words.iter().enumerate() {
            if matches!(word.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
                let run: Vec<String> = words[at + 1..]
                    .iter()
                    .take_while(|w| !matches!(w.as_str(), ";" | "+"))
                    .cloned()
                    .collect();
                safe &= add_command_depth(&run, out, writes, depth + 1);
            }
        }
    }
    safe
}

/// The flags that hand each interpreter its code on the command line, by the interpreter's name
/// without a version: `python3.12 -c`, `node --eval`. The shells are here with none: `sh -c` is
/// read as the commands it runs, and what is left is a shell fed its script on its input.
const INTERPRETERS: [(&str, &[&str]); 22] = [
    ("python", &["-c"]),
    ("pypy", &["-c"]),
    ("perl", &["-e", "-E"]),
    ("ruby", &["-e"]),
    ("node", &["-e", "--eval", "-p", "--print"]),
    ("nodejs", &["-e", "--eval", "-p", "--print"]),
    ("bun", &["-e", "--eval", "-p", "--print"]),
    ("deno", &["eval"]),
    ("php", &["-r"]),
    ("lua", &["-e"]),
    ("Rscript", &["-e"]),
    ("osascript", &["-e"]),
    ("pwsh", &["-c", "-Command", "-command", "-EncodedCommand"]),
    (
        "powershell",
        &["-c", "-Command", "-command", "-EncodedCommand"],
    ),
    ("sh", &[]),
    ("bash", &[]),
    ("zsh", &[]),
    ("dash", &[]),
    ("ksh", &[]),
    ("mksh", &[]),
    ("ash", &[]),
    ("fish", &[]),
];

/// The code a command hands an interpreter, which runs it in place of a program a rule could
/// name: what follows `python -c` or `node -e`, or all of `line` when the code comes on the
/// interpreter's input, from a here-document or a pipe. None for a command that is no
/// interpreter, or that runs a script file, whose contents no rule reads either way.
pub(super) fn handed_code(words: &[String], line: &str) -> Option<String> {
    let program = words.first()?.rsplit('/').next().unwrap_or_default();
    let name = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let arguments = &words[1..];
    if matches!(name, "awk" | "gawk" | "mawk" | "nawk") {
        if arguments.iter().any(|w| w == "-f" || w == "--file") {
            return None;
        }
        if let Some(code) = flag_value(arguments, "-e", "--source") {
            return Some(code.to_string());
        }
        let mut i = 0;
        while i < arguments.len() {
            let w = arguments[i].as_str();
            if matches!(w, "-F" | "-v" | "--field-separator" | "--assign") {
                i += 2;
                continue;
            }
            if w.starts_with('-') {
                i += 1;
                continue;
            }
            return Some(w.to_string());
        }
        return None;
    }
    if name == "sed" {
        if arguments.iter().any(|w| w == "-f" || w == "--file") {
            return None;
        }
        if let Some(code) = flag_value(arguments, "-e", "--expression") {
            return Some(code.to_string());
        }
        let prog = arguments.iter().find(|w| !w.starts_with('-'))?;
        return Some(prog.clone());
    }
    let (_, flags) = INTERPRETERS.iter().find(|(known, _)| *known == name)?;
    for (at, word) in arguments.iter().enumerate() {
        if flags.contains(&word.as_str()) {
            return Some(arguments[at + 1..].join(" "));
        }
        if word.starts_with('-')
            && !word.starts_with("--")
            && word.len() > 2
            && let Some(pos_len) = flags.iter().find_map(|f| {
                if f.len() == 2 && f.starts_with('-') {
                    let ch = f.chars().nth(1)?;
                    word[1..].find(ch).map(|p| (p, ch.len_utf8()))
                } else {
                    None
                }
            })
        {
            let inline = &word[1 + pos_len.0 + pos_len.1..];
            let tail = arguments[at + 1..].join(" ");
            if inline.is_empty() {
                return Some(tail);
            }
            if tail.is_empty() {
                return Some(inline.to_string());
            }
            return Some(format!("{inline} {tail}"));
        }
        if let Some((flag, code)) = word.split_once('=')
            && flags.contains(&flag)
        {
            return Some(code.to_string());
        }
    }
    let script = arguments
        .iter()
        .find(|word| !word.starts_with('-') || *word == "-");
    script
        .is_none_or(|word| word == "-")
        .then(|| line.to_string())
}

/// What code names when it runs a command, in the languages of `INTERPRETERS`: Python's
/// `os.system` and `subprocess`, Node's `child_process` and `exec`, Perl's and Ruby's `system`
/// and backticks, a shell by its name. Code that names one can run any program.
const RUNS_COMMANDS: [&str; 16] = [
    "system",
    "subprocess",
    "popen",
    "Popen",
    "exec",
    "execSync",
    "execFile",
    "spawn",
    "spawnSync",
    "child_process",
    "Command",
    "eval",
    "sh",
    "bash",
    "zsh",
    "shell",
];

/// Whether `text` has `word` as a whole word: `rm` in `os.system('rm -rf x')`, not in `os.remove`.
fn mentions(text: &str, word: &str) -> bool {
    let part_of_word = |c: char| c.is_alphanumeric() || c == '_';
    !word.is_empty()
        && text.match_indices(word).any(|(at, found)| {
            !text[..at].chars().next_back().is_some_and(part_of_word)
                && !text[at + found.len()..]
                    .chars()
                    .next()
                    .is_some_and(part_of_word)
        })
}

/// Whether code handed to an interpreter may run `program`: it names it, or it names a way of
/// running commands, by which it could run anything. Code that builds a name piece by piece is
/// not seen through; a rule reads what is written.
pub(super) fn may_run(code: &str, program: &str) -> bool {
    mentions(code, program)
        || code.contains('`')
        || RUNS_COMMANDS.iter().any(|way| mentions(code, way))
}

/// Whether an argument makes a command that reads by its name run a program or write a file:
/// `rg --pre`, `git diff --output`, `tree -o`. A rule that allows the command does not allow that.
pub(super) fn does_more(program: &str, arguments: &[String]) -> bool {
    let program = program.rsplit('/').next().unwrap_or(program);
    arguments.iter().any(|word| {
        let flag = word.split_once('=').map_or(word.as_str(), |(flag, _)| flag);
        match program {
            "rg" => matches!(flag, "--pre" | "--hostname-bin"),
            "git" => {
                (flag.len() >= 5 && "--output".starts_with(flag))
                    || matches!(flag, "--ext-diff" | "--textconv" | "-c" | "--config-env")
                    || (word.starts_with("-c") && word.len() > 2 && !word.starts_with("--"))
            }
            "tree" => flag == "-o",
            _ => false,
        }
    })
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}
