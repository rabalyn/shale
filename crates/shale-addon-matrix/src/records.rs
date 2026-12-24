//! The two small lists of the add-on, the accounts and the OAuth client ids, are kept by the host (`device/state`, EXT-485,
//! ADR-0087): the add-on names a document and a key, never a file. A write that returns is on the disk.

use serde_json::Value;
use shale_addon_sdk::threaded::Outbox;
use shale_source_protocol::framing::{RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::{methods, DeviceState, DeviceStateReply};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Entries = BTreeMap<String, Value>;

/// The documents the manifest declares.
pub const ACCOUNTS: &str = "accounts";
pub const CLIENTS: &str = "clients";

/// The most pages of one `read`: more than a document of the declared size can have.
const MAX_PAGES: usize = 64;

/// Where the documents are kept. The calls block until the host answered: never make one on the thread that reads the host.
pub trait Records: Send + Sync + std::fmt::Debug {
    fn read(&self, document: &str) -> Result<Entries, String>;
    fn write(&self, document: &str, set: Entries, remove: Vec<String>) -> Result<(), String>;
}

/// The documents as the host keeps them.
pub struct HostRecords(pub Arc<Outbox>);

impl std::fmt::Debug for HostRecords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostRecords")
    }
}

fn in_words(e: RpcError) -> String {
    if e.code == METHOD_NOT_FOUND {
        "This Shale is too old for this version of the Matrix add-on: update Shale.".to_string()
    } else {
        e.message
    }
}

impl HostRecords {
    fn ask(&self, state: &DeviceState) -> Result<DeviceStateReply, String> {
        let answer = self.0.request(methods::DEVICE_STATE, state).map_err(in_words)?;
        serde_json::from_value(answer).map_err(|e| format!("the host's answer cannot be read: {e}"))
    }
}

impl Records for HostRecords {
    fn read(&self, document: &str) -> Result<Entries, String> {
        let (mut all, mut after) = (Entries::new(), None);
        for _ in 0..MAX_PAGES {
            let page = self.ask(&DeviceState::Read { account: None, vault: None, document: document.to_string(), after })?;
            all.extend(page.entries);
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(all),
            }
        }
        Err(format!("the host sent no end of {document:?}"))
    }

    fn write(&self, document: &str, set: Entries, remove: Vec<String>) -> Result<(), String> {
        self.ask(&DeviceState::Write { account: None, vault: None, document: document.to_string(), set, remove }).map(drop)
    }
}

/// Tests (and the host's tests, feature `fake`): each document as a file of the folder, so that every user of one folder sees the same.
#[cfg(any(test, feature = "fake"))]
#[derive(Debug)]
pub struct FolderRecords(pub std::path::PathBuf);

#[cfg(any(test, feature = "fake"))]
impl FolderRecords {
    fn file(&self, document: &str) -> std::path::PathBuf {
        self.0.join(format!("records-{document}.json"))
    }
}

#[cfg(any(test, feature = "fake"))]
impl Records for FolderRecords {
    fn read(&self, document: &str) -> Result<Entries, String> {
        match crate::files::read_to_string(self.file(document)) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{document} of the Matrix client is damaged: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Entries::new()),
            Err(e) => Err(format!("{document} of the Matrix client cannot be read: {e}")),
        }
    }

    fn write(&self, document: &str, set: Entries, remove: Vec<String>) -> Result<(), String> {
        let mut entries = self.read(document)?;
        entries.extend(set);
        remove.iter().for_each(|key| drop(entries.remove(key)));
        crate::files::ensure_private_dir(&self.0).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec(&entries).map_err(|e| e.to_string())?;
        crate::files::write_atomic_private(&self.file(document), &bytes).map_err(|e| format!("{document} of the Matrix client cannot be written: {e}"))
    }
}
