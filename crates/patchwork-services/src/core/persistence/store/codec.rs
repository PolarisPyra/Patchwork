use serde::Serialize;
use serde::de::DeserializeOwned;

pub(in super::super) fn err(e: impl std::fmt::Display) -> String {
    format!("Database error: {e}")
}

/// Enums are stored as their serde name, e.g. `"claude"`.
pub(in super::super) fn enc<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        other => other.map(|v| v.to_string()).unwrap_or_default(),
    }
}

pub(in super::super) fn dec<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(s)).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(in super::super) fn json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "[]".into())
}

/// Decode lists straight from SQLite's row buffer. Empty lists dominate message metadata.
pub(in super::super) fn from_json<T: DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: usize,
) -> rusqlite::Result<Vec<T>> {
    Ok(decode_list(row.get_ref(index)?.as_str()?))
}

pub(in super::super) fn decode_list<T: DeserializeOwned>(text: &str) -> Vec<T> {
    match text {
        "[]" => Vec::new(),
        text => {
            // These lists live as long as the store. A one-element Vec otherwise
            // reserves space for four full ToolCalls, Parts or Attachments.
            let mut items: Vec<T> = serde_json::from_str(text).unwrap_or_default();
            items.shrink_to_fit();
            items
        }
    }
}
