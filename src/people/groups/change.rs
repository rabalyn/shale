//! What really changed in a save (PPL-044) and what that means for the groups: the members of a group that were added or removed, the
//! groups a changed person is in. A stamp is no change: `created`, `modified`, `updated` and `synced` of the front matter, and the `synced`
//! stamps inside `identities`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The front matter keys that only say when: a change of one of them alone is no change.
const STAMPS: &[&str] = &["created", "modified", "updated", "synced"];

/// The front matter keys a source or the matching keeps for itself (PPL-056): a change of one of them is nothing one can see of a person.
const BOOKKEEPING: &[&str] = &["zammad-hash", "zammad-account", "zammad-user-id", "zammad-id", "org-user-id", "forge-hash", "forge-account", "forge-id", "own-contact", "own-contact-match", "own-contact-possible"];

/// What this device knew of a changed person before the change (PPL-053).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looked {
    /// the day this device last looked at the person's note
    pub since: String,
    /// the day of the last change of the person for which this device wrote markers itself
    #[serde(default)]
    pub marked: Option<String>,
}

/// What changed for the blocks of one group (PPL-045).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// the group note
    pub group: PathBuf,
    /// people that are members now and were not
    pub added: Vec<PathBuf>,
    /// people that were members and are not
    pub removed: Vec<PathBuf>,
    /// members whose own note really changed
    pub changed: Vec<PathBuf>,
    /// the day of the change (PPL-051); None: the day of the run
    #[serde(default)]
    pub day: Option<String>,
    /// for the changed members whose change came from elsewhere (PPL-053)
    #[serde(default)]
    pub seen: BTreeMap<PathBuf, Looked>,
}

impl Change {
    /// The notes it names, after a move (VAULT-077).
    pub fn moved(&mut self, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        let to = |p: &mut PathBuf| {
            if let Some(new) = remap(p) {
                *p = new;
            }
        };
        to(&mut self.group);
        self.added.iter_mut().chain(&mut self.removed).chain(&mut self.changed).for_each(to);
        self.seen = std::mem::take(&mut self.seen).into_iter().map(|(p, looked)| (remap(&p).unwrap_or(p), looked)).collect();
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }
}

/// `text` without the lines of the keys of `skip` in its front matter; the value of every `synced` inside `identities` is left out with them (PPL-044).
fn without_keys(text: &str, skip: &[&str]) -> String {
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
        if skip.contains(&key.as_str()) {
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

/// What of a note counts when two states of it are compared (PPL-044, PPL-048, PPL-056): the note without its stamps, without the keys a source
/// keeps for itself and without its group blocks, with `\n` line ends and no white space at its end.
pub fn comparable(text: &str) -> String {
    let keys: Vec<&str> = STAMPS.iter().chain(BOOKKEEPING).copied().collect();
    without_keys(&without_blocks(text).replace("\r\n", "\n"), &keys).trim_end().to_string()
}

/// `text` without the lines of its group blocks: what the update of a block writes is no change of the note it is written in (PPL-044).
fn without_blocks(text: &str) -> String {
    let mut out = text.to_string();
    for b in super::block::find(text).iter().rev() {
        out.replace_range(b.lines.clone(), "");
    }
    out
}

/// The changes of one group and day joined into one, in the order of the days, so that the latest state wins (PPL-052).
pub fn merged(changes: Vec<Change>) -> Vec<Change> {
    let mut out: Vec<Change> = vec![];
    for c in changes {
        match out.iter_mut().find(|o| o.group == c.group && o.day == c.day) {
            Some(o) => {
                o.seen.extend(c.seen);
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
    out.sort_by(|a, b| a.day.cmp(&b.day));
    out
}
