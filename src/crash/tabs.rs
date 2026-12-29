//! "Start without the open tabs" (CRASH-008): the request, and the copy of the list of tabs that is made before the tabs are dropped.
//!
//! The request is one flag of the window's thread, set by `main.rs` for `--without-tabs` and taken by the first vault that is opened. It is a flag of the thread and
//! not of the process, so a test that sets it cannot change what another test's window does. The old list is the saved state of the vault (`.shale/state.json`);
//! it is written completely to a file of its own below the data folder before the window forgets it, and when that fails the tabs are restored as usual: the list
//! is never thrown away. Nothing here writes into the vault.

use serde::Serialize;
use std::cell::Cell;
use std::path::{Path, PathBuf};

thread_local! {
    /// `--without-tabs` was given and no vault has taken it yet.
    static WITHOUT_TABS: Cell<bool> = const { Cell::new(false) };
}

/// The first vault this thread opens opens no tab (`--without-tabs`).
pub fn ask_without_tabs() {
    WITHOUT_TABS.with(|asked| asked.set(true));
}

/// Take the request: true once, for the first vault that is opened.
pub fn take_without_tabs() -> bool {
    WITHOUT_TABS.with(|asked| asked.replace(false))
}

/// Write the saved state of the vault `vault` (its list of tabs among the rest) as a new file of `dir`, complete, for the user only; `now` is seconds since 1970. The
/// path of the copy. An error means nothing was written and the tabs must not be dropped.
pub fn keep_copy(dir: &Path, vault: &Path, state: &impl Serialize, now: u64) -> Result<PathBuf, String> {
    let state = serde_json::to_value(state).map_err(|e| format!("the list of tabs cannot be written: {e}"))?;
    let mut copy = serde_json::Map::new();
    copy.insert("vault".to_string(), serde_json::Value::String(vault.display().to_string()));
    copy.insert("state".to_string(), state);
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(copy)).map_err(|e| format!("the list of tabs cannot be written: {e}"))?;
    crate::crash_report::save_tab_copy(dir, &bytes, now).map_err(|e| format!("the copy of the list of tabs cannot be saved: {e}"))
}
