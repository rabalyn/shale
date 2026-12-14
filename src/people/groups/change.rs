//! What really changed in a save (PPL-044) and what that means for the groups: the members of a group that were added or removed, the
//! groups a changed person is in. A stamp is no change: `created`, `modified`, `updated` and `synced` of the front matter, and the `synced`
//! stamps inside `identities`.

use super::model::is_group;
use std::path::{Path, PathBuf};

/// The front matter keys that only say when: a change of one of them alone is no change.
const STAMPS: &[&str] = &["created", "modified", "updated", "synced"];

/// What changed for the blocks of one group (PPL-045).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// the group note
    pub group: PathBuf,
    /// people that are members now and were not
    pub added: Vec<PathBuf>,
    /// people that were members and are not
    pub removed: Vec<PathBuf>,
    /// members whose own note really changed
    pub changed: Vec<PathBuf>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

/// `text` without its stamps (PPL-044): the lines of the stamp keys of the front matter, and the value of every `synced` inside `identities`. What is
/// left is what the comparison of two states looks at.
pub fn without_stamps(text: &str) -> String {
    let front = crate::markdown::front_matter_head(text).len();
    if front == 0 {
        return text.to_string();
    }
    let mut kept: Vec<String> = vec![];
    // the key whose block the line is in (lower case)
    let mut key = String::new();
    for line in text[..front].split('\n') {
        if line.trim() == "---" {
            key.clear();
            kept.push(line.to_string());
            continue;
        }
        let top = !line.starts_with([' ', '\t', '-', '#']) && line.contains(':');
        if top {
            key = line.split(':').next().unwrap_or("").trim().to_lowercase();
        }
        if STAMPS.contains(&key.as_str()) {
            continue;
        }
        let item = line.trim_start().trim_start_matches("- ");
        if key == "identities" && !top && item.starts_with("synced:") {
            kept.push(if line.trim_start().starts_with('-') { "-".to_string() } else { String::new() });
            continue;
        }
        kept.push(line.to_string());
    }
    format!("{}{}", kept.join("\n"), &text[front..])
}

/// Does the note differ from its earlier state in more than its stamps (PPL-044)?
pub fn is_real_change(before: &str, after: &str) -> bool {
    before != after && without_stamps(&without_blocks(before)) != without_stamps(&without_blocks(after))
}

/// `text` without the lines of its group blocks: what the update of a block writes is no change of the note it is written in (PPL-044).
fn without_blocks(text: &str) -> String {
    let mut out = text.to_string();
    for b in super::block::find(text).iter().rev() {
        out.replace_range(b.lines.clone(), "");
    }
    out
}

/// What the window knows that the texts do not: who the members of a group note's text are, and the groups a person is in.
pub struct Lookup<'a> {
    /// the person notes the members of the group note (first argument) written as the text (second) resolve to
    pub members: &'a dyn Fn(&Path, &str) -> Vec<PathBuf>,
    /// the group notes of a person note
    pub groups_of: &'a dyn Fn(&Path) -> Vec<PathBuf>,
}

/// The changes of the groups that a save of the note `rel` makes, from its text `before` and `after` the save (PPL-044, PPL-045).
/// A group note: the members that came and went, compared as person notes (the order and the spelling of the links do not count).
/// A person note: one change for each group it is in, when it really changed. A save that changes nothing real gives none.
pub fn detect(rel: &Path, before: &str, after: &str, look: &Lookup) -> Vec<Change> {
    if before == after {
        return vec![];
    }
    let (was, is) = (is_group(before), is_group(after));
    if was || is {
        let old = if was { (look.members)(rel, before) } else { vec![] };
        let new = if is { (look.members)(rel, after) } else { vec![] };
        let change = Change { group: rel.to_path_buf(), added: new.iter().filter(|p| !old.contains(p)).cloned().collect(), removed: old.iter().filter(|p| !new.contains(p)).cloned().collect(), changed: vec![] };
        return if change.is_empty() { vec![] } else { vec![change] };
    }
    if !is_real_change(before, after) {
        return vec![];
    }
    (look.groups_of)(rel).into_iter().map(|group| Change { group, changed: vec![rel.to_path_buf()], ..Change::default() }).collect()
}

/// The changes of one group joined into one, so that a note is written once for it.
pub fn merged(changes: Vec<Change>) -> Vec<Change> {
    let mut out: Vec<Change> = vec![];
    for c in changes {
        match out.iter_mut().find(|o| o.group == c.group) {
            Some(o) => {
                for (list, more) in [(&mut o.added, c.added), (&mut o.removed, c.removed), (&mut o.changed, c.changed)] {
                    for p in more {
                        if !list.contains(&p) {
                            list.push(p);
                        }
                    }
                }
            }
            None => out.push(c),
        }
    }
    out
}
