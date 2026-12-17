use super::MAX_CHOICES;

pub(super) struct ParsedOption {
    pub(super) title: String,
    pub(super) description: Option<String>,
    pub(super) recommended: bool,
}

pub(super) fn parse_option(label: &str, explicit_description: Option<&str>) -> ParsedOption {
    let (recommended, rest) = strip_recommended_prefix(label.trim());
    let explicit = explicit_description
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string);

    if explicit.is_some() {
        return ParsedOption {
            title: rest.to_string(),
            description: explicit,
            recommended,
        };
    }

    if let Some((head, tail)) = split_trailing_parenthetical(rest) {
        return ParsedOption {
            title: head.to_string(),
            description: Some(capitalize_first(tail)),
            recommended,
        };
    }

    ParsedOption {
        title: rest.to_string(),
        description: None,
        recommended,
    }
}

fn strip_recommended_prefix(s: &str) -> (bool, &str) {
    const TAG: &str = "(recommended)";
    if s.get(..TAG.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(TAG))
    {
        let rest = s[TAG.len()..].trim_start();
        if !rest.is_empty() {
            return (true, rest);
        }
    }
    (false, s)
}

fn split_trailing_parenthetical(s: &str) -> Option<(&str, &str)> {
    let inner = s.strip_suffix(')')?;
    let open = inner.rfind(" (")?;
    let head = inner[..open].trim_end();
    let tail = inner[open + 2..].trim();
    if head.is_empty() || tail.is_empty() || tail.contains(['(', ')']) {
        return None;
    }
    Some((head, tail))
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    out
}

pub(super) fn summarize_values(values: &[String]) -> String {
    values
        .iter()
        .map(|v| parse_option(v, None).title)
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn parse_choices(text: &str) -> Option<Vec<String>> {
    let start = text.rfind("```choices")?;
    let body = text[start + "```choices".len()..]
        .trim_start_matches([' ', '\t', '\r'])
        .strip_prefix('\n')?;
    let end = body.find("\n```")?;
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&body[..end]).ok()?;
    let options: Vec<String> = parsed
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .filter(|o| !o.trim().is_empty())
        .take(MAX_CHOICES)
        .collect();
    (!options.is_empty()).then_some(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_and_fallback_choices() {
        let options =
            parse_choices("Choose one?\r\n```choices\r\n[\"123456789012界\",\"B\"]\r\n```")
                .expect("choices");
        assert_eq!(parse_option(&options[0], None).title, "123456789012界");
        assert!(parse_option("(Recommended) A", None).recommended);
    }
}
