//! The text of the Git LFS batch API (SYNC-250, SEC-105): the request, and the answer read strictly. Everything in an answer
//! is untrusted: sizes and counts are limited, an object that was not asked for is ignored, and no text of it becomes a path.

use super::*;
use serde_json::{json, Value};

/// The most objects of one request.
pub(super) const MAX_OBJECTS: usize = 100;
const MAX_HEADERS: usize = 32;
const MAX_TEXT: usize = 8192;
pub(super) const MEDIA_TYPE: &str = "application/vnd.git-lfs+json";

/// Where to send or fetch one object, or to report it.
pub(super) struct Action {
    pub href: String,
    pub headers: Vec<String>,
}

/// What the server says of one object asked for.
#[derive(Default)]
pub(super) struct Answered {
    pub download: Option<Action>,
    pub upload: Option<Action>,
    pub verify: Option<Action>,
    pub error: Option<String>,
}

pub(super) fn request(operation: &str, objects: &[Pointer], branch: Option<&str>) -> String {
    let objects: Vec<Value> = objects.iter().map(|p| json!({"oid": p.oid, "size": p.size})).collect();
    let mut body = json!({"operation": operation, "transfers": ["basic"], "hash_algo": "sha256", "objects": objects});
    if let Some(branch) = branch {
        body["ref"] = json!({"name": format!("refs/heads/{branch}")});
    }
    body.to_string()
}

/// The answer for each of `asked`, in their order; `None` for one that the answer leaves out.
pub(super) fn parse(body: &[u8], asked: &[Pointer]) -> Result<Vec<Option<Answered>>, String> {
    let bad = || "the answer of the Git LFS server is not understood".to_string();
    let value: Value = serde_json::from_slice(body).map_err(|_| bad())?;
    if value.get("transfer").is_some_and(|t| t.as_str() != Some("basic")) {
        return Err("the Git LFS server asks for a transfer that Shale does not have (only “basic”)".to_string());
    }
    if value.get("hash_algo").is_some_and(|h| h.as_str() != Some("sha256")) {
        return Err("the Git LFS server uses another hash than SHA-256".to_string());
    }
    let objects = value.get("objects").and_then(Value::as_array).filter(|list| list.len() <= 10 * MAX_OBJECTS).ok_or_else(bad)?;
    let mut out: Vec<Option<Answered>> = asked.iter().map(|_| None).collect();
    for object in objects {
        let oid = object.get("oid").and_then(Value::as_str).unwrap_or_default();
        let Some(at) = asked.iter().position(|p| p.oid == oid) else { continue };
        if out[at].is_some() {
            continue;
        }
        // a server that names another size than the pointer's holds another file
        if object.get("size").and_then(Value::as_u64).is_some_and(|size| size != asked[at].size) {
            out[at] = Some(Answered { error: Some("the server names another size than the file has".to_string()), ..Answered::default() });
            continue;
        }
        out[at] = Some(answered(object)?);
    }
    Ok(out)
}

fn answered(object: &Value) -> Result<Answered, String> {
    if let Some(error) = object.get("error") {
        let message = error.get("message").and_then(Value::as_str).map(words).unwrap_or_default();
        let code = error.get("code").and_then(Value::as_u64).unwrap_or(0);
        return Ok(Answered { error: Some(format!("the server says: {message} ({code})")), ..Answered::default() });
    }
    let action = |name: &str| -> Result<Option<Action>, String> {
        let Some(action) = object.get("actions").and_then(|a| a.get(name)) else { return Ok(None) };
        let href = action.get("href").and_then(Value::as_str).filter(|h| !h.is_empty() && h.len() <= MAX_TEXT).ok_or_else(|| format!("the Git LFS server named no address to {name} a file"))?;
        Ok(Some(Action { href: href.to_string(), headers: headers(action.get("header"))? }))
    };
    Ok(Answered { download: action("download")?, upload: action("upload")?, verify: action("verify")?, error: None })
}

/// The header lines of an action, or of the answer over ssh. Headers that belong to the connection are left out.
pub(super) fn headers(value: Option<&Value>) -> Result<Vec<String>, String> {
    let bad = || "the Git LFS server named headers that Shale does not send".to_string();
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    let map = value.as_object().filter(|m| m.len() <= MAX_HEADERS).ok_or_else(bad)?;
    let mut out = Vec::new();
    for (name, value) in map {
        let token = !name.is_empty() && name.len() <= 256 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
        let value = value.as_str().filter(|v| v.len() <= MAX_TEXT && !v.chars().any(char::is_control)).ok_or_else(bad)?;
        if !token {
            return Err(bad());
        }
        if !["host", "content-length", "connection", "proxy-authorization", "proxy-connection", "expect"].iter().any(|own| name.eq_ignore_ascii_case(own)) {
            out.push(format!("{name}: {value}"));
        }
    }
    Ok(out)
}

/// A text of the server as it may be shown: one line, not long, no login of an address.
pub(super) fn words(text: &str) -> String {
    let line: String = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
    hide_passwords(&line)
}
