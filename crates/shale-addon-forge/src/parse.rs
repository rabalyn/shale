//! A forge's answer is checked before it is used (FRG-015, DEV-061): JSON nested deeper than [`MAX_DEPTH`] or an answer over [`MAX_BODY`] is an error for that request; a
//! field that is missing or of the wrong type makes that one item an "unreadable item" row (see `github::map`), never the whole page.

use crate::error::ForgeError;
use serde_json::Value;

/// The deepest nesting of arrays and objects a forge's answer may have (forge JSON is 4 or 5 deep).
pub const MAX_DEPTH: usize = 32;
/// The biggest answer, in bytes (FRG-280): over one protocol line the host keeps it and the add-on reads it in chunks (`http-read`,
/// EXT-110). The host runs at most 8 requests of an add-on at once, so the bodies held in memory stay under 64 MiB.
pub const MAX_BODY: usize = 8 * 1024 * 1024;

/// How deep the arrays and objects of `bytes` nest, counted without parsing (a string and its escapes are skipped).
fn depth(bytes: &[u8]) -> usize {
    let (mut now, mut max, mut in_string, mut escaped) = (0usize, 0usize, false, false);
    for &b in bytes {
        if in_string {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' | b'{' => {
                now += 1;
                max = max.max(now);
            }
            b']' | b'}' => now = now.saturating_sub(1),
            _ => {}
        }
    }
    max
}

/// The JSON of an answer's body, or why it is none.
pub fn json(bytes: &[u8]) -> Result<Value, ForgeError> {
    if bytes.len() > MAX_BODY {
        return Err(ForgeError::TooLarge);
    }
    if depth(bytes) > MAX_DEPTH {
        return Err(ForgeError::Parse("the JSON is nested too deep".into()));
    }
    serde_json::from_slice(bytes).map_err(|_| ForgeError::Parse("not JSON".into()))
}

/// The text of a field, or empty when it is missing or no text.
pub fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A whole number of a field, or 0.
pub fn count(v: &Value, key: &str) -> u32 {
    count_opt(v, key).unwrap_or(0)
}

/// A whole number of a field, or none when the field is missing or no number (a count the forge does not give is not 0, #1417).
pub fn count_opt(v: &Value, key: &str) -> Option<u32> {
    v.get(key).and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX))
}

/// The id of a job in a field of `v`, as digits: a whole number, or a text of digits (at most 20); anything else is empty (the job has no log to ask for, EXT-416).
pub fn job_id(v: &Value, key: &str) -> String {
    let id = match v.get(key) {
        Some(Value::Number(n)) => n.as_u64().map(|n| n.to_string()).unwrap_or_default(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    if !id.is_empty() && id.len() <= shale_source_protocol::MAX_JOB_ID_DIGITS && id.bytes().all(|b| b.is_ascii_digit()) {
        id
    } else {
        String::new()
    }
}

/// The words of a forge's error answer (`message`, else `error`), cleaned and short.
pub fn words(bytes: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return String::new() };
    let said = v.get("message").and_then(Value::as_str).or_else(|| v.get("error").and_then(Value::as_str)).unwrap_or("");
    crate::sanitize::line(said, 300)
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;
