//! What an agent's request for a secret carries, which the chat shows as a private card.

use serde::{Deserialize, Serialize};

/// Where a secret request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SecretStatus {
    Pending,
    Saved,
    Declined,
    /// The turn ended, or the agent stopped waiting, before the user answered.
    Cancelled,
    TimedOut,
}

/// What makes an approval a request for a secret, whose title is the card's label and whose
/// detail says what it is for. It never holds the value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Secret {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    pub status: SecretStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedSecret {
    pub label: &'static str,
    pub range: std::ops::Range<usize>,
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_boundary_before(bytes: &[u8], pos: usize) -> bool {
    pos == 0 || !is_token_byte(bytes[pos - 1])
}

fn scan_prefix(
    text: &str,
    prefix: &str,
    min_tail: usize,
    label: &'static str,
    out: &mut Vec<DetectedSecret>,
) {
    let bytes = text.as_bytes();
    let mut offset = 0;
    while let Some(rel) = text[offset..].find(prefix) {
        let start = offset + rel;
        let after_prefix = start + prefix.len();
        if is_boundary_before(bytes, start) {
            let mut end = after_prefix;
            while end < bytes.len() && is_token_byte(bytes[end]) {
                end += 1;
            }
            if end - after_prefix >= min_tail {
                out.push(DetectedSecret {
                    label,
                    range: start..end,
                });
                offset = end;
                continue;
            }
        }
        offset = after_prefix;
    }
}

fn scan_pem_keys(text: &str, out: &mut Vec<DetectedSecret>) {
    let mut offset = 0;
    while let Some(rel) = text[offset..].find("-----BEGIN ") {
        let start = offset + rel;
        let after_begin = start + "-----BEGIN ".len();
        let Some(header_end_rel) = text[after_begin..].find("PRIVATE KEY-----") else {
            break;
        };
        let header_end = after_begin + header_end_rel + "PRIVATE KEY-----".len();
        if text[after_begin..header_end].contains('\n') {
            offset = after_begin;
            continue;
        }
        let end = if let Some(end_rel) = text[header_end..].find("-----END ") {
            let end_start = header_end + end_rel;
            if let Some(close_rel) = text[end_start..].find("PRIVATE KEY-----") {
                end_start + close_rel + "PRIVATE KEY-----".len()
            } else {
                header_end
            }
        } else {
            header_end
        };
        out.push(DetectedSecret {
            label: "Private key",
            range: start..end,
        });
        offset = end;
    }
}

fn scan_aws_keys(text: &str, out: &mut Vec<DetectedSecret>) {
    let bytes = text.as_bytes();
    for prefix in ["AKIA", "ASIA"] {
        let mut offset = 0;
        while let Some(rel) = text[offset..].find(prefix) {
            let start = offset + rel;
            let end = start + 20;
            if is_boundary_before(bytes, start)
                && end <= bytes.len()
                && bytes[start + 4..end]
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && (end == bytes.len() || !is_token_byte(bytes[end]))
            {
                out.push(DetectedSecret {
                    label: "AWS access key",
                    range: start..end,
                });
                offset = end;
                continue;
            }
            offset = start + 4;
        }
    }
}

#[must_use]
pub fn detect_secrets(text: &str) -> Vec<DetectedSecret> {
    if text.len() < 16 {
        return Vec::new();
    }
    let mut found = Vec::new();
    scan_pem_keys(text, &mut found);
    scan_prefix(text, "sk-ant-", 20, "Anthropic API key", &mut found);
    scan_prefix(text, "sk-proj-", 20, "OpenAI API key", &mut found);
    scan_prefix(text, "sk-", 24, "API secret key", &mut found);
    scan_prefix(text, "github_pat_", 20, "GitHub token", &mut found);
    scan_prefix(text, "ghp_", 20, "GitHub token", &mut found);
    scan_prefix(text, "gho_", 20, "GitHub token", &mut found);
    scan_prefix(text, "ghu_", 20, "GitHub token", &mut found);
    scan_prefix(text, "ghs_", 20, "GitHub token", &mut found);
    scan_prefix(text, "ghr_", 20, "GitHub token", &mut found);
    scan_prefix(text, "xoxb-", 16, "Slack token", &mut found);
    scan_prefix(text, "xoxp-", 16, "Slack token", &mut found);
    scan_prefix(text, "xoxa-", 16, "Slack token", &mut found);
    scan_prefix(text, "xoxr-", 16, "Slack token", &mut found);
    scan_prefix(text, "AIza", 32, "Google API key", &mut found);
    scan_aws_keys(text, &mut found);

    found.sort_by_key(|item| (item.range.start, std::cmp::Reverse(item.range.end)));
    let mut merged: Vec<DetectedSecret> = Vec::with_capacity(found.len());
    for item in found {
        if let Some(prev) = merged.last()
            && item.range.start < prev.range.end
        {
            continue;
        }
        merged.push(item);
    }
    merged
}

#[must_use]
pub fn redact_secrets(text: &str) -> String {
    let matches = detect_secrets(text);
    if matches.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for item in matches {
        if item.range.start > cursor {
            out.push_str(&text[cursor..item.range.start]);
        }
        out.push_str("[REDACTED]");
        cursor = item.range.end;
    }
    if cursor < text.len() {
        out.push_str(&text[cursor..]);
    }
    out
}
