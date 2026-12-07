use super::expand::add_command_depth;

/// `split_command`, with the files the line writes by `>` and `>>` apart, rather than counting
/// against it: an Edit rule, not a command rule, answers for them.
pub(in super::super) fn split_writes(line: &str) -> (Vec<Vec<String>>, bool, Vec<String>) {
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

pub(super) fn split_writes_depth(line: &str, depth: u8) -> (Vec<Vec<String>>, bool, Vec<String>) {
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
