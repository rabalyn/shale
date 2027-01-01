//! The git sync add-on (EXT-071, ADR-0056 decision c): what only syncing a vault with a remote needs
//! on top of the core git service (`crate::git`): the "Turn on sync" wizard (its state and its
//! dialog), and the move of a vault's history into and out of the vault's own `.git` (SYNC-063,
//! SYNC-072, SYNC-073). It uses the core's git API only (EXT-093) and no other add-on.

#[cfg(test)]
use crate::git::interrupted;
use crate::git::{check_url, lfs, Git, TreeLock};
use std::path::Path;

pub mod action;
mod block_merge;
#[cfg(test)]
mod block_merge_sync_tests;
mod conflict_file;
mod copy_undo;
mod cycle;
mod foreign;
pub mod movein;
pub mod moveout;
pub mod names;
mod own_merge;
mod people_front;
pub(crate) mod people_merge;
mod people_step;
pub mod schedule;
pub mod trail;
pub mod wizard;

pub use cycle::{connect, sync, sync_report, Files, Report, SyncFailure};

/// [`connect`], after the local-only history of the vault was moved into its new `.git`
/// (SYNC-072, SYNC-073). True: a history was moved. A failure of the move connects nothing and
/// leaves the vault without `.git` and the history where it was. Runs git for long: a job.
pub fn connect_moving(git: &Git, vault: &Path, url: &str, history_root: &Path, tree: &TreeLock) -> Result<bool, String> {
    check_url(url)?;
    let moved = movein::move_in(git, vault, history_root, tree, moveout::TREE_WAIT)?.is_some();
    if moved {
        // like a new repository: media go to LFS from the next commit on (SYNC-017)
        lfs::prepare_new(&tree.hold(), git, vault, lfs::Routes::Vault)?;
    }
    connect(&tree.hold(), git, vault, url)?;
    Ok(moved)
}

#[cfg(test)]
mod movein_tests;
#[cfg(test)]
mod moveout_tests;
#[cfg(all(test, unix))]
mod own_files_tests;
#[cfg(test)]
mod partial_tests;

#[cfg(test)]
mod before_tests;
#[cfg(all(test, unix))]
mod conflict_file_tests;
#[cfg(all(test, unix))]
mod copy_undo_tests;
#[cfg(test)]
mod cycle_tests;
#[cfg(test)]
mod decisions_tests;
#[cfg(test)]
mod drives_tests;
#[cfg(test)]
mod env_support_tests;
#[cfg(test)]
mod foreign_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod held_files_tests;
#[cfg(test)]
mod history_sync_tests;
#[cfg(test)]
mod holding_tests;
#[cfg(test)]
mod ignore_sync_tests;
#[cfg(test)]
mod interrupted_tests;
#[cfg(all(test, unix))]
mod no_loss_fault_tests;
#[cfg(all(test, target_os = "linux"))]
mod non_utf8_names_tests;
#[cfg(test)]
mod people_merge_tests;
#[cfg(test)]
mod people_sync_tests;
#[cfg(test)]
mod purge_blocks_tests;
#[cfg(all(test, unix))]
mod purge_earlier_tests;
#[cfg(test)]
mod purge_held_tests;
#[cfg(test)]
mod purge_lock_tests;
#[cfg(test)]
mod purge_loose_tests;
#[cfg(all(test, unix))]
mod purge_names_tests;
#[cfg(all(test, unix))]
mod purge_race_tests;
#[cfg(all(test, unix))]
mod purge_search_tests;
#[cfg(test)]
mod purge_sync_tests;
#[cfg(test)]
mod random_people_tests;
#[cfg(test)]
mod random_sync_tests;
#[cfg(all(test, target_os = "linux"))]
mod same_name_sync_tests;
#[cfg(test)]
mod staged_tests;
#[cfg(all(test, unix))]
mod trust_sync_tests;
