//! The pages of a `read` of a state document (EXT-485, EXT-621). A read with more than one page keeps the sorted entries of that one
//! document for the next page, so the document is parsed once, not once a page.
//!
//! What bounds it: a store keeps at most one read, each value as its compact text, so no more than the document's file holds (its
//! declared size, EXT-486). It goes with the last page, with the next read of anything else and with every other operation. It is
//! used only while the file is the one that was read, so another Shale that writes between two pages is seen.

use super::{file_of, load, DeviceStore, Entries, PAGE_LINE};
use crate::vault::FileStamp;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{DeviceStateReply, StateDecl, STATE_PAGE};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::MutexGuard;

/// What a paged read left for its next page.
pub(super) struct Rest {
    folder: String,
    document: String,
    stamp: FileStamp,
    /// the key the last page ended with
    after: String,
    /// the entries after it, sorted, each value as its compact text
    entries: VecDeque<(String, String)>,
}

/// The stamp of a plain file; `None` for anything else, whose read is never kept.
fn stamp_of(path: &Path) -> Option<FileStamp> {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()).then(|| FileStamp::of(path)).flatten()
}

/// The entries whose key is after `after`, sorted.
fn sorted(entries: Entries, after: Option<&str>) -> VecDeque<(String, String)> {
    let mut out: Vec<(String, String)> = entries.into_iter().filter(|(k, _)| after.is_none_or(|a| k.as_str() > a)).map(|(k, v)| (k, v.to_string())).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into()
}

/// Takes one page off the front of `rest`.
fn page(rest: &mut VecDeque<(String, String)>) -> Result<DeviceStateReply, RpcError> {
    let mut reply = DeviceStateReply::default();
    let mut size = 0;
    while let Some((key, text)) = rest.pop_front() {
        let more = Value::from(key.as_str()).to_string().len() + text.len() + 2;
        // a large entry after many small ones starts a page of its own: the reply is one message line
        if size + more > PAGE_LINE {
            if let Some((last, _)) = reply.entries.last_key_value() {
                reply.next = Some(last.clone());
                rest.push_front((key, text));
                break;
            }
        }
        size += more;
        let value = serde_json::from_str(&text).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        reply.entries.insert(key.clone(), value);
        if size >= STATE_PAGE && !rest.is_empty() {
            reply.next = Some(key);
            break;
        }
    }
    Ok(reply)
}

impl DeviceStore {
    pub(super) fn kept(&self) -> MutexGuard<'_, Option<Rest>> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn read(&self, folder: &str, decl: &StateDecl, after: Option<&str>) -> Result<DeviceStateReply, RpcError> {
        let (dir, _lock) = self.lock(folder)?;
        let stamp = stamp_of(&file_of(&dir, decl));
        // taken out in every case: a read of anything else ends the one before
        let kept = self.kept().take().filter(|k| k.folder == folder && k.document == decl.id && after == Some(k.after.as_str()) && stamp == Some(k.stamp));
        let mut entries = match kept {
            Some(k) => k.entries,
            None => sorted(load(&dir, decl)?.0, after),
        };
        let reply = page(&mut entries)?;
        if let (Some(next), Some(stamp)) = (&reply.next, stamp) {
            *self.kept() = Some(Rest { folder: folder.to_string(), document: decl.id.clone(), stamp, after: next.clone(), entries });
        }
        Ok(reply)
    }
}
