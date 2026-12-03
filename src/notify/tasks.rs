//! The source "tasks due" (NOTIF-071 to NOTIF-075): every open task whose due date is today or
//! earlier, once a day, when a vault is opened and when the local day changes.

use super::{Incoming, Place, Source, Target};
use crate::app::ShaleApp;
use crate::calendar::time;
use crate::markdown::Task;
use std::path::{Path, PathBuf};

/// What the source has looked at: the vault and the day of its last look.
#[derive(Default)]
pub struct TasksSeen(Option<(PathBuf, i64)>);

/// FNV-1a: a hash that stays the same between versions and systems, for keys (NOTIF-013).
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// `YYYY-MM-DD` of a local day number.
pub fn date_text(day: i64) -> String {
    let (y, m, d) = time::civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The dedup key of a task on a day (NOTIF-073): the note, a hash of the text, the due date and the day.
fn key(rel: &Path, task: &Task, due: &str, today: &str) -> String {
    format!("task:{}:{:016x}:{due}:{today}", crate::vault::rel_to_string(rel), hash(&task.text))
}

/// The items for `tasks` on `today` (`YYYY-MM-DD`): the open tasks due today or earlier that
/// `is_new` lets through, as one item for a single task and one bundle for several (NOTIF-074).
pub fn items(tasks: &[(PathBuf, Task)], today: &str, is_new: impl Fn(&str) -> bool) -> Option<Incoming> {
    let due: Vec<(&PathBuf, &Task, String)> = tasks.iter().filter(|(_, t)| t.open()).filter_map(|(rel, t)| t.due.as_deref().filter(|d| *d <= today).map(|d| (rel, t, key(rel, t, d, today)))).filter(|(_, _, k)| is_new(k)).collect();
    let keys: Vec<String> = due.iter().map(|(_, _, k)| k.clone()).collect();
    match due.as_slice() {
        [] => None,
        [(rel, task, _)] => {
            let note = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let title = crate::panels::strip_due(&task.text);
            Some(Incoming { source: Source::TASKS, place: Place { account: None, name: note }, who: None, title: Some(title), count: 1, target: Target::NoteLine { rel: crate::vault::rel_to_string(rel), line: task.line }, keys })
        }
        many => {
            let overdue = many.iter().filter(|(_, t, _)| t.due.as_deref().is_some_and(|d| d < today)).count();
            let on_day = many.len() - overdue;
            let word = |n: usize| if n == 1 { "task" } else { "tasks" };
            let title = match (on_day, overdue) {
                (0, o) => format!("{o} {} overdue", word(o)),
                (n, 0) => format!("{n} {} due today", word(n)),
                (n, o) => format!("{n} {} due today, {o} overdue", word(n)),
            };
            Some(Incoming { source: Source::TASKS, place: Place { account: None, name: "Tasks".into() }, who: None, title: Some(title), count: many.len(), target: Target::Tasks, keys })
        }
    }
}

impl ShaleApp {
    /// Looks at the tasks once for each vault and each local day (NOTIF-071, NOTIF-072).
    pub(crate) fn tasks_notify_tick(&mut self) {
        let Some(v) = self.vault.as_ref().filter(|_| !self.vault_load.is_loading()) else {
            // a vault that is opened again is looked at again
            self.notify.tasks_seen = TasksSeen::default();
            return;
        };
        if !Source::TASKS.policy(&self.notify.policy).enabled {
            // switched on again later: look again at once
            self.notify.tasks_seen = TasksSeen::default();
            return;
        }
        let day = time::today();
        if self.notify.tasks_seen.0.as_ref().is_some_and(|(root, d)| *root == v.root && *d == day) {
            return;
        }
        self.notify.tasks_seen = TasksSeen(Some((v.root.clone(), day)));
        let tasks = self.vault_cache.tasks(v);
        let item = items(&tasks, &date_text(day), |k| self.notify.is_new(k));
        if let Some(inc) = item {
            self.notify_post(inc);
        }
    }
}
