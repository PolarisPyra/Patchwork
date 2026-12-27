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

/// Every inline code option for `short`/`long`, preserving order and attached forms.
fn inline_codes<'a>(arguments: &'a [String], short: &str, long: &str) -> Vec<&'a str> {
    let long_eq = format!("{long}=");
    let mut codes = Vec::new();
    let mut i = 0;
    while i < arguments.len() {
        let word = arguments[i].as_str();
        if word == short || word == long {
            if let Some(code) = arguments.get(i + 1) {
                codes.push(code.as_str());
            }
            i += 2;
        } else if let Some(code) = word.strip_prefix(&long_eq) {
            codes.push(code);
            i += 1;
        } else if word.starts_with(short) && word.len() > short.len() {
            codes.push(&word[short.len()..]);
            i += 1;
        } else {
            i += 1;
        }
    }
    codes
}

/// The code a command hands an interpreter, which runs it in place of a program a rule could
/// name: what follows `python -c` or `node -e`, or all of `line` when the code comes on the
/// interpreter's input, from a here-document or a pipe. None for a command that is no
/// interpreter, or that runs a script file, whose contents no rule reads either way.
pub(in super::super) fn handed_code(words: &[String], line: &str) -> Option<String> {
    let program = words.first()?.rsplit('/').next().unwrap_or_default();
    let name = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let arguments = &words[1..];
    if matches!(name, "awk" | "gawk" | "mawk" | "nawk") {
        let inline = inline_codes(arguments, "-e", "--source");
        if !inline.is_empty() {
            return Some(inline.join("\n"));
        }
        if arguments.iter().any(|w| w == "-f" || w == "--file") {
            return None;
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
        let inline = inline_codes(arguments, "-e", "--expression");
        if !inline.is_empty() {
            return Some(inline.join("\n"));
        }
        if arguments.iter().any(|w| w == "-f" || w == "--file") {
            return None;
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
pub(in super::super) fn may_run(code: &str, program: &str) -> bool {
    mentions(code, program)
        || code.contains('`')
        || RUNS_COMMANDS.iter().any(|way| mentions(code, way))
}

/// Whether an argument makes a command that reads by its name run a program or write a file:
/// `rg --pre`, `git diff --output`, `tree -o`. A rule that allows the command does not allow that.
pub(in super::super) fn does_more(program: &str, arguments: &[String]) -> bool {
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
