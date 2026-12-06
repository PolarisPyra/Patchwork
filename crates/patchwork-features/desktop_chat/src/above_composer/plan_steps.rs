//! A proposed plan's title, read from its markdown.

// Rust guideline compliant 2026-11-28

/// A plan's title: its first heading, else "Proposed plan".
#[must_use]
pub fn plan_title(markdown: &str) -> String {
    markdown
        .lines()
        .find_map(|line| {
            let indent = line.len() - line.trim_start_matches(' ').len();
            let rest = line.trim_start_matches(' ');
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            let title = rest[hashes..].strip_prefix([' ', '\t'])?.trim();
            (indent <= 3 && (1..=6).contains(&hashes) && !title.is_empty())
                .then(|| title.to_string())
        })
        .unwrap_or_else(|| "Proposed plan".to_string())
}
