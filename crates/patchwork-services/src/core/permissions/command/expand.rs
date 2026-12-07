use super::split::split_writes_depth;
use super::wrappers::{HARMLESS_VARIABLES, WRAPPERS, git_without_options, own_words};
use super::{is_assignment, is_reserved};

pub(super) fn flag_value<'a>(words: &'a [String], short: &str, long: &str) -> Option<&'a str> {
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

pub(super) fn add_command_depth(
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
