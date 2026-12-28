//! "Rename all" of the vault check (VAULT-028) as one job off the window's thread (VAULT-072, #1429): one journaled rename after the other,
//! deepest first, under one hold of the files. After each one the window follows as after any rename; the report comes at the end.

use super::move_job::{Ask, MoveJob, Plan, Stage, Tell};
use super::ShaleApp;
use crate::git::TreeGuard;
use crate::vault::{name_key, rel_to_string};
use crate::vault_check::Finding;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What is still to rename and what was done.
#[derive(Default)]
pub(crate) struct Batch {
    pub(crate) todo: VecDeque<Finding>,
    done: usize,
    links: usize,
    errors: Vec<String>,
}

impl Batch {
    /// One rename has ended: with the number of files whose links it rewrote, or with why it failed.
    pub(super) fn ended(&mut self, rel: &Path, result: Result<usize, &str>) {
        match result {
            Ok(links) => {
                self.done += 1;
                self.links += links;
            }
            Err(why) => self.errors.push(format!("“{}”: {why}", rel_to_string(rel))),
        }
    }

    fn report(&self) -> String {
        let done = self.done;
        let mut report = format!("Renamed {done} {}", if done == 1 { "file or folder" } else { "files and folders" });
        if self.links > 0 {
            report.push_str(&format!(", updated links in {} file(s)", self.links));
        }
        if !self.errors.is_empty() {
            report.push_str(&format!(". Not renamed: {}", self.errors.join(", ")));
        }
        report
    }
}

impl MoveJob {
    /// Every rename of the batch has ended and the person is not told yet.
    pub(super) fn has_report(&self) -> bool {
        self.report.is_some()
    }
}

impl ShaleApp {
    /// Rename `todo`, one after the other.
    pub(crate) fn start_rename_all(&mut self, todo: Vec<Finding>) {
        let batch = Box::new(Batch { todo: todo.into(), ..Batch::default() });
        if let Err(why) = self.start_job(Ask::Findings(batch), None) {
            self.toast(why);
        }
    }

    /// Plan the next rename of the batch that can be made. None: none is left, and the report is told with the next frame.
    pub(super) fn batch_next(&mut self, mut batch: Box<Batch>, tree: Arc<TreeGuard>, reread: bool) -> Option<Stage> {
        while let Some(f) = batch.todo.pop_front() {
            match self.plan_finding(&f, &tree) {
                Ok(to) => {
                    let update_links = self.cfg.update_links_on_rename;
                    let plan = Plan { rel: f.rel, to, is_dir: f.is_dir, update_links, tell: Tell::Finding(batch), claims: None, gone: Vec::new() };
                    return Some(Stage::Ready { plan, tree, reread });
                }
                Err(why) => batch.ended(&f.rel, Err(&why)),
            }
        }
        self.move_job.report = Some(batch);
        None
    }

    /// The new path of one finding: its proposed name, or the next free one.
    fn plan_finding(&mut self, f: &Finding, tree: &TreeGuard) -> Result<PathBuf, String> {
        let proposed = f.proposed.as_deref().ok_or("no name fits")?;
        self.save_all_for_move(tree)?;
        let root = self.vault.as_ref().ok_or("no vault")?.root.clone();
        let parent = f.rel.parent().unwrap_or(Path::new(""));
        // names in the folder now, for a name that was taken after the check
        let existing: HashSet<String> = std::fs::read_dir(root.join(parent)).map_err(|e| e.to_string())?.flatten().map(|e| name_key(&e.file_name().to_string_lossy())).collect();
        if root.join(&f.rel).symlink_metadata().is_err() {
            return Err(crate::i18n::tr_args("move-job-gone", &[("name", rel_to_string(&f.rel).as_str())]));
        }
        Ok(parent.join(crate::vault_check::free_name(proposed, f.is_dir, |n| existing.contains(&name_key(n)))))
    }

    /// The report of a batch that has ended, and the check again.
    pub(super) fn tell_batch(&mut self) {
        let Some(batch) = self.move_job.report.take() else { return };
        let report = batch.report();
        self.toast(report.clone());
        self.start_vault_check();
        self.vault_check.report = Some(report);
    }
}
