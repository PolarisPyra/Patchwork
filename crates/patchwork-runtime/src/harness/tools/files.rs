//! The file tools: reading, writing and editing files, listing folders, and finding files and text.

use crate::harness::Error;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader, Chain, Cursor, ErrorKind, Read};
use std::path::{Path, PathBuf};
use super::shown;

/// Lines `read_file` returns when no limit is given.
pub(super) const READ_LINES: usize = 2000;

const MAX_LINE: usize = 2000;

/// Raw bytes buffered per displayed line in `read_file`, enough for `MAX_LINE` 4-byte UTF-8 chars.
const READ_LINE_BYTES: usize = MAX_LINE * 4 + 4;

/// Bytes sniffed from the start of a file to reject binary files before reading further.
const SNIFF_BYTES: usize = 8192;

/// Maximum bytes scanned past the returned slice in `read_file` to count remaining lines.
const MAX_LINE_COUNT_SCAN_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum bytes buffered for one line while streaming `grep`.
const MAX_GREP_LINE_BYTES: usize = 1024 * 1024;

const MAX_MATCHES: usize = 200;

enum OpenedText {
    Empty,
    Binary,
    Reader(BufReader<Chain<Cursor<Vec<u8>>, File>>),
}

fn open_text_file(path: &Path) -> std::io::Result<OpenedText> {
    let mut file = File::open(path)?;
    let mut sniff = vec![0u8; SNIFF_BYTES];
    let mut read = 0;
    while read < sniff.len() {
        match file.read(&mut sniff[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    if read == 0 {
        return Ok(OpenedText::Empty);
    }
    sniff.truncate(read);
    if sniff.contains(&0) {
        return Ok(OpenedText::Binary);
    }
    Ok(OpenedText::Reader(BufReader::new(
        Cursor::new(sniff).chain(file),
    )))
}

/// Reads one line into `buf`, storing at most `max_bytes` bytes (or 0 to skip without allocating)
/// and discarding any remainder up to `\n`. Matches `str::lines()` line-ending rules.
fn read_bounded_line(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<Option<u64>> {
    buf.clear();
    let mut total = 0u64;
    let mut saw_newline = false;
    let mut truncated = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            break;
        }
        let (chunk, found_lf) = match available.iter().position(|&b| b == b'\n') {
            Some(pos) => (&available[..=pos], true),
            None => (available, false),
        };
        let take_len = chunk.len();
        total += take_len as u64;
        if max_bytes > 0 && !truncated {
            let payload = if found_lf {
                &chunk[..take_len - 1]
            } else {
                chunk
            };
            let room = max_bytes.saturating_sub(buf.len());
            if payload.len() <= room {
                buf.extend_from_slice(payload);
            } else {
                buf.extend_from_slice(&payload[..room]);
                truncated = true;
            }
        }
        reader.consume(take_len);
        if found_lf {
            saw_newline = true;
            break;
        }
    }
    if total == 0 {
        return Ok(None);
    }
    if saw_newline && !truncated && buf.last() == Some(&b'\r') {
        buf.pop();
    }
    Ok(Some(total))
}

fn has_more_bytes(reader: &mut impl BufRead) -> bool {
    loop {
        match reader.fill_buf() {
            Ok(b) => return !b.is_empty(),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

pub(super) fn read_file(path: &Path, offset: usize, limit: usize) -> Result<String, Error> {
    if path.is_dir() {
        return Err(format!("{} is a directory; use list_dir", path.display()).into());
    }
    let mut reader = match open_text_file(path).map_err(|e| format!("{}: {e}", path.display()))? {
        OpenedText::Empty => return Ok("(empty file)".into()),
        OpenedText::Binary => return Err(format!("{} is a binary file", path.display()).into()),
        OpenedText::Reader(reader) => reader,
    };
    let start = offset - 1;
    let end = start.saturating_add(limit);
    let mut out = String::new();
    let mut buf = Vec::new();
    // Whole lines up to the longest result, so a long read ends on a line to read on from.
    let mut shown_end = start;
    let mut total = 0usize;
    let mut stopped = false;
    let mut post_scan_bytes = 0u64;
    let mut more_uncounted = false;

    loop {
        let collecting = !stopped && total >= start && total < end;
        let max_bytes = if collecting { READ_LINE_BYTES } else { 0 };
        let Some(consumed) = read_bounded_line(&mut reader, &mut buf, max_bytes)
            .map_err(|e| format!("{}: {e}", path.display()))?
        else {
            break;
        };
        let line_idx = total;
        total += 1;
        if collecting {
            let line: String = String::from_utf8_lossy(&buf)
                .chars()
                .take(MAX_LINE)
                .collect();
            let numbered = format!("{:>6}\t{line}\n", line_idx + 1);
            // Room is left for the note that follows.
            if out.len() + numbered.len() > super::MAX_RESULT - 100 && !out.is_empty() {
                stopped = true;
            } else {
                out.push_str(&numbered);
                shown_end = line_idx + 1;
            }
        } else if stopped || line_idx >= end {
            post_scan_bytes += consumed;
            if post_scan_bytes >= MAX_LINE_COUNT_SCAN_BYTES {
                if has_more_bytes(&mut reader) {
                    more_uncounted = true;
                }
                break;
            }
        }
    }

    if more_uncounted {
        let _ = write!(
            out,
            "\n(more than {total} lines in all; read on with offset {})",
            shown_end + 1
        );
    } else if shown_end < total {
        let _ = write!(
            out,
            "\n({total} lines in all; read on with offset {})",
            shown_end + 1
        );
    }
    Ok(out)
}

pub(super) fn write_file(path: &Path, content: &str, root: &Path) -> Result<String, Error> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let existed = path.exists();
    std::fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))?;
    let verb = if existed { "Wrote" } else { "Created" };
    Ok(format!(
        "{verb} {} ({} lines)",
        shown(path, root),
        content.lines().count()
    ))
}

pub(super) fn edit_file(
    path: &Path,
    old: &str,
    new: &str,
    all: bool,
    root: &Path,
) -> Result<String, Error> {
    if old == new {
        return Err("old_string and new_string are the same".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if old.is_empty() {
        if !text.is_empty() {
            return Err(
                "old_string is empty, but the file is not; give the text to replace".into(),
            );
        }
        std::fs::write(path, new).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(format!("Edited {}", shown(path, root)));
    }
    // A file with Windows line endings still matches text the model wrote with plain ones, and
    // keeps its line endings.
    let (old, new) = if !old.contains('\r') && text.contains("\r\n") && !text.contains(old) {
        (old.replace('\n', "\r\n"), new.replace('\n', "\r\n"))
    } else {
        (old.to_string(), new.to_string())
    };
    let (old, new) = (old.as_str(), new.as_str());
    let count = text.matches(old).count();
    let updated = match count {
        0 => {
            return Err(format!(
                "old_string was not found in {}. Read the file again and match it exactly",
                shown(path, root)
            )
            .into());
        }
        1 => text.replacen(old, new, 1),
        _ if all => text.replace(old, new),
        n => {
            return Err(format!(
                "old_string appears {n} times in {}; add surrounding lines to make it unique, or set replace_all",
                shown(path, root)
            ).into());
        }
    };
    std::fs::write(path, updated).map_err(|e| format!("{}: {e}", path.display()))?;
    let times = if count > 1 {
        format!(" ({count} places)")
    } else {
        String::new()
    };
    Ok(format!("Edited {}{times}", shown(path, root)))
}

pub(super) fn list_dir(path: &Path, root: &Path) -> Result<String, Error> {
    let mut entries: Vec<String> = std::fs::read_dir(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .flatten()
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                format!("{name}/")
            } else {
                name
            }
        })
        .collect();
    entries.sort();
    let total = entries.len();
    entries.truncate(500);
    let mut out = format!("{}:\n{}", shown(path, root), entries.join("\n"));
    if total > entries.len() {
        let _ = write!(out, "\n({total} entries in all)");
    }
    Ok(out)
}

/// Files under `dir`, honoring .gitignore and skipping `.git`.
fn walk(dir: &Path) -> impl Iterator<Item = PathBuf> {
    ignore::WalkBuilder::new(dir)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
}

pub(super) fn glob(pattern: &str, dir: &Path, root: &Path) -> Result<String, Error> {
    let matcher = globset::GlobBuilder::new(pattern)
        .literal_separator(pattern.contains('/'))
        .build()
        .map_err(|e| e.to_string())?
        .compile_matcher();
    let mut found: Vec<(PathBuf, std::time::SystemTime)> = walk(dir)
        .filter(|p| {
            let rel = p.strip_prefix(dir).unwrap_or(p);
            matcher.is_match(rel)
                || (!pattern.contains('/') && p.file_name().is_some_and(|n| matcher.is_match(n)))
        })
        .map(|p| {
            let modified = p
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (p, modified)
        })
        .collect();
    if found.is_empty() {
        return Ok("No files found".into());
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.1));
    let total = found.len();
    let mut out: Vec<String> = found
        .iter()
        .take(MAX_MATCHES)
        .map(|(p, _)| shown(p, root))
        .collect();
    if total > MAX_MATCHES {
        out.push(format!("({total} files in all; narrow the pattern)"));
    }
    Ok(out.join("\n"))
}

pub(super) fn grep(
    pattern: &str,
    path: &Path,
    filter: Option<&str>,
    nocase: bool,
    root: &Path,
) -> Result<String, Error> {
    let regex = regex::RegexBuilder::new(pattern)
        .case_insensitive(nocase)
        .build()
        .map_err(|e| e.to_string())?;
    let filter = filter
        .map(|g| globset::Glob::new(g).map(|g| g.compile_matcher()))
        .transpose()
        .map_err(|e| e.to_string())?;
    let files: Box<dyn Iterator<Item = PathBuf>> = if path.is_file() {
        Box::new(std::iter::once(path.to_path_buf()))
    } else {
        Box::new(walk(path))
    };
    let mut out = Vec::new();
    let mut more = false;
    let mut buf = Vec::new();
    'files: for file in files {
        if let Some(filter) = &filter {
            let rel = file.strip_prefix(path).unwrap_or(&file);
            if !filter.is_match(rel) && !file.file_name().is_some_and(|n| filter.is_match(n)) {
                continue;
            }
        }
        let Ok(OpenedText::Reader(mut reader)) = open_text_file(&file) else {
            continue;
        };
        let mut line_num = 0usize;
        while let Ok(Some(_)) = read_bounded_line(&mut reader, &mut buf, MAX_GREP_LINE_BYTES) {
            line_num += 1;
            let line = String::from_utf8_lossy(&buf);
            if regex.is_match(&line) {
                // One match past the limit is enough to know there are more.
                if out.len() == MAX_MATCHES {
                    more = true;
                    break 'files;
                }
                let line: String = line.trim().chars().take(300).collect();
                out.push(format!("{}:{}: {line}", shown(&file, root), line_num));
            }
        }
    }
    if out.is_empty() {
        return Ok("No matches".into());
    }
    if more {
        out.push(format!(
            "(more than {MAX_MATCHES} matches; narrow the search)"
        ));
    }
    Ok(out.join("\n"))
}
