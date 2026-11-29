//! What changed between two versions of a quilt, as a unified patch with the unchanged lines far
//! from any change left out, for gpui-kit's diff viewer to show.

// Rust guideline compliant 2026-11-29

use std::fmt::Write as _;

/// The unchanged lines kept on each side of a change.
const AROUND: usize = 3;

/// The most pairs of lines compared one by one. Past it, the changed middle shows as all of the
/// old lines taken out and all of the new put in, rather than taking long or much memory.
const MOST_PAIRS: usize = 4_000_000;

/// One line of the changes between two versions.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ChangeRow {
    /// A line both versions have.
    Same(String),
    /// A line only the newer version has.
    Added(String),
    /// A line only the older version has.
    Removed(String),
}

/// The unified patch that turns `old` into `new`, both named `name`, with [`AROUND`] unchanged
/// lines kept on each side of a change. Empty when the two are the same.
#[must_use]
pub fn quilt_patch(name: &str, old: &str, new: &str) -> String {
    let rows = line_changes(old, new);
    let changed: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !matches!(r, ChangeRow::Same(_)))
        .map(|(i, _)| i)
        .collect();
    let Some(&first) = changed.first() else {
        return String::new();
    };
    // Each hunk's rows, from AROUND before its first change to AROUND after its last; changes
    // whose context meets share a hunk.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut span = (first.saturating_sub(AROUND), first);
    for &c in &changed[1..] {
        if c.saturating_sub(AROUND) <= span.1 + AROUND + 1 {
            span.1 = c;
        } else {
            spans.push(span);
            span = (c.saturating_sub(AROUND), c);
        }
    }
    spans.push(span);

    let mut out = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n");
    // The line numbers, from 1, that each row starts at in the old and the new version.
    let (mut old_no, mut new_no) = (1usize, 1usize);
    let mut at = 0;
    for (start, last) in spans {
        let end = (last + AROUND + 1).min(rows.len());
        for row in &rows[at..start] {
            step(row, &mut old_no, &mut new_no);
        }
        let hunk = &rows[start..end];
        let olds = hunk
            .iter()
            .filter(|r| !matches!(r, ChangeRow::Added(_)))
            .count();
        let news = hunk
            .iter()
            .filter(|r| !matches!(r, ChangeRow::Removed(_)))
            .count();
        // An empty side names the line before it, as git does.
        let from = |no: usize, n: usize| if n == 0 { no - 1 } else { no };
        let _ = writeln!(
            out,
            "@@ -{},{olds} +{},{news} @@",
            from(old_no, olds),
            from(new_no, news)
        );
        for row in hunk {
            let (mark, line) = match row {
                ChangeRow::Same(l) => (' ', l),
                ChangeRow::Added(l) => ('+', l),
                ChangeRow::Removed(l) => ('-', l),
            };
            out.push(mark);
            out.push_str(line);
            out.push('\n');
            step(row, &mut old_no, &mut new_no);
        }
        at = end;
    }
    out
}

/// Moves the line numbers past `row`.
fn step(row: &ChangeRow, old_no: &mut usize, new_no: &mut usize) {
    match row {
        ChangeRow::Same(_) => {
            *old_no += 1;
            *new_no += 1;
        }
        ChangeRow::Added(_) => *new_no += 1,
        ChangeRow::Removed(_) => *old_no += 1,
    }
}

/// Every line of `old` and `new`, each marked as both have it, or only one of them.
fn line_changes(old: &str, new: &str) -> Vec<ChangeRow> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mid_a, mid_b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut rows: Vec<ChangeRow> = a[..start]
        .iter()
        .map(|l| ChangeRow::Same((*l).to_owned()))
        .collect();
    if mid_a.len().saturating_mul(mid_b.len()) > MOST_PAIRS {
        rows.extend(mid_a.iter().map(|l| ChangeRow::Removed((*l).to_owned())));
        rows.extend(mid_b.iter().map(|l| ChangeRow::Added((*l).to_owned())));
    } else {
        rows.extend(common(mid_a, mid_b));
    }
    rows.extend(
        a[a.len() - end..]
            .iter()
            .map(|l| ChangeRow::Same((*l).to_owned())),
    );
    rows
}

/// The rows from `a` to `b` through their longest run of lines in common.
fn common(a: &[&str], b: &[&str]) -> Vec<ChangeRow> {
    let width = b.len() + 1;
    // `longest[i * width + j]`: the most lines `a[i..]` and `b[j..]` have in common, in order.
    let mut longest = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i * width + j] = if a[i] == b[j] {
                longest[(i + 1) * width + j + 1] + 1
            } else {
                longest[(i + 1) * width + j].max(longest[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut rows = Vec::with_capacity(a.len() + b.len());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            rows.push(ChangeRow::Same(a[i].to_owned()));
            (i, j) = (i + 1, j + 1);
        } else if i < a.len()
            && (j == b.len() || longest[(i + 1) * width + j] >= longest[i * width + j + 1])
        {
            rows.push(ChangeRow::Removed(a[i].to_owned()));
            i += 1;
        } else {
            rows.push(ChangeRow::Added(b[j].to_owned()));
            j += 1;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::quilt_patch;

    #[test]
    fn the_same_text_has_no_patch() {
        assert_eq!(quilt_patch("a.html", "x\ny\n", "x\ny\n"), "");
    }

    #[test]
    fn a_first_version_is_all_added() {
        assert_eq!(
            quilt_patch("a.html", "", "one\ntwo\n"),
            "diff --git a/a.html b/a.html\n--- a/a.html\n+++ b/a.html\n\
             @@ -0,0 +1,2 @@\n+one\n+two\n"
        );
    }

    /// The lines `1` to `n`, each ended by a newline.
    fn numbered(n: usize) -> String {
        (1..=n).fold(String::new(), |mut s, n| {
            s.push_str(&n.to_string());
            s.push('\n');
            s
        })
    }

    #[test]
    fn a_change_keeps_three_lines_each_side() {
        let old = numbered(10);
        let new = old.replace("5\n", "five\n");
        let patch = quilt_patch("q", &old, &new);
        let body: Vec<&str> = patch.lines().skip(3).collect();
        assert_eq!(
            body,
            [
                "@@ -2,7 +2,7 @@",
                " 2",
                " 3",
                " 4",
                "-5",
                "+five",
                " 6",
                " 7",
                " 8"
            ]
        );
    }

    #[test]
    fn far_apart_changes_are_separate_hunks() {
        let old = numbered(20);
        let new: String = (1..=20)
            .map(|n| match n {
                2 => "two\n".to_string(),
                18 => "eighteen\n".to_string(),
                n => format!("{n}\n"),
            })
            .collect();
        let patch = quilt_patch("q", &old, &new);
        let headers: Vec<&str> = patch.lines().filter(|l| l.starts_with("@@")).collect();
        assert_eq!(headers, ["@@ -1,5 +1,5 @@", "@@ -15,6 +15,6 @@"]);
    }

    #[test]
    fn the_patch_reads_back_in_the_kit_viewer_shape() {
        let patch = quilt_patch("q", "a\nb\n", "a\nc\n");
        assert!(patch.contains("@@ -1,2 +1,2 @@\n a\n-b\n+c\n"));
    }
}
