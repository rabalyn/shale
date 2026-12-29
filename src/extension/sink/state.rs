//! What the window keeps of the sinks of the add-ons (EXT-133, EXT-137, EXT-140): the running pushes and checks, what the last ones came to, the
//! secrets as typed and the rules as text. It lives in the add-on state (`AddonsApp::sinks`), so the window gets no field of its own for it;
//! `app/sinks.rs` starts and takes the tasks and `app/sinks_ui.rs` draws the page.

use super::describing::Describing;
use super::run::Report;
use crate::busy;
use crate::publish_rules::lists::Lists;
use crate::secret::Secret;
use shale_source_protocol::SinkChecked;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A push or a check as it ended: when, and what it came to.
pub struct Finished<T> {
    pub at: String,
    pub dry_run: bool,
    pub result: Result<T, String>,
}

pub struct Pushing {
    pub key: String,
    pub root: PathBuf,
    pub dry_run: bool,
    pub step: Arc<Mutex<String>>,
    pub job: busy::Job<Result<Report, String>>,
}

/// What Settings → Add-ons → Publishing keeps of the sinks of the add-ons.
#[derive(Default)]
pub struct SinksState {
    pub pushing: Vec<Pushing>,
    pub checking: Vec<(String, busy::Job<Result<SinkChecked, String>>)>,
    /// The last push of each sink of this session, by key.
    pub last: BTreeMap<String, Finished<Report>>,
    /// The last check of each sink of this session, by key.
    pub checked: BTreeMap<String, Finished<SinkChecked>>,
    /// Whether the keyring holds a secret, by `<key>/<field>`: asked once, not at every frame.
    pub stored: BTreeMap<String, bool>,
    /// The secrets as typed, by `<key>/<field>`: they go to the keyring and nowhere else (EXT-135).
    pub typed: BTreeMap<String, Secret>,
    /// Why a typed secret was not kept, by `<key>/<field>`.
    pub problems: BTreeMap<String, String>,
    /// The rules of each sink as text, for the vault they were made for.
    pub lists: BTreeMap<String, (u64, Lists)>,
    /// The description lines of each sink that gives them, by key (EXT-150).
    pub describing: BTreeMap<String, Describing>,
}

/// `<addon-id>/<sink-id>`, the key of a sink (EXT-043).
pub fn key_of(addon: &str, sink: &str) -> String {
    format!("{addon}/{sink}")
}

impl SinksState {
    /// A push or a check runs.
    #[cfg(test)]
    pub fn running(&self) -> bool {
        !self.pushing.is_empty() || !self.checking.is_empty()
    }

    /// The push of sink `key` runs: what it does now, and whether it is a dry run.
    pub fn pushing(&self, key: &str) -> Option<(String, bool)> {
        self.pushing.iter().find(|p| p.key == key).map(|p| (p.step.lock().map(|s| s.clone()).unwrap_or_default(), p.dry_run))
    }

    /// The check of sink `key` runs.
    pub fn checking(&self, key: &str) -> bool {
        self.checking.iter().any(|(k, _)| k == key)
    }

    /// The vault is being left: every push and check is asked to stop (EXT-133).
    pub fn stop(&self) {
        self.pushing.iter().for_each(|p| p.job.cancel());
        self.checking.iter().for_each(|(_, j)| j.cancel());
        self.describing.values().for_each(Describing::stop);
    }
}
