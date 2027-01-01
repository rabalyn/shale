//! Merging the front matter of a template into the note it is inserted into (TPL-076 to TPL-080, #1211). A pure function of
//! the text: [`plan`] (the note, the template's front matter, the keys that are not the person's to ask about) says which keys
//! are added, which are the same, which are kept without a question and which differ and must be asked; [`decide`] turns the
//! answers into one decision per asked key; [`apply`] writes the result into the note's front matter. The questions
//! themselves are the palette's steps (`app/template_merge.rs`); "Update from event" (TPL-086) asks the same ones.
//!
//! Values are compared as parsed values (the items, not the text), keys without case. A key the note has with no value counts
//! as missing, and a template key with no value never asks and never changes a key the note has.

use crate::markdown;
use crate::properties::{self, Value};
use std::collections::BTreeMap;

/// The keys that a merge never copies: the template's own block, the copy marks (TPL-002, TPL-062) and the `modified:` stamp of the
/// template file (a save stamps it, VAULT-045; it is the template's date, never the note's, TPL-092).
const NEVER_COPIED: [&str; 5] = ["template", "capture", "template-origin", "template-base", "modified"];
/// The longest a value is shown in a question.
const SHOWN_CHARS: usize = 40;

/// The front matter keys that are not asked about and not changed: the keys of the add-ons and the host (TPL-077).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owned {
    /// (key in lower case, whose it is)
    keys: Vec<(String, String)>,
    /// (prefix in lower case, whose it is)
    prefixes: Vec<(String, String)>,
}

impl Owned {
    /// `owner` owns the key `key`.
    pub fn key(&mut self, key: &str, owner: &str) {
        if !key.trim().is_empty() {
            self.keys.push((key.trim().to_lowercase(), owner.to_string()));
        }
    }

    /// `owner` owns every key that starts with `prefix`.
    pub fn prefix(&mut self, prefix: &str, owner: &str) {
        if !prefix.is_empty() {
            self.prefixes.push((prefix.to_lowercase(), owner.to_string()));
        }
    }

    /// Whose the key is, none when it is the person's.
    pub fn owner_of(&self, key: &str) -> Option<&str> {
        let k = key.trim().to_lowercase();
        let by_key = self.keys.iter().find(|(o, _)| *o == k);
        let by_prefix = self.prefixes.iter().find(|(p, _)| k.starts_with(p.as_str()));
        by_key.or(by_prefix).map(|(_, owner)| owner.as_str())
    }
}

/// The value of one key of a front matter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Val {
    /// the values: one for a scalar, none when the key has no value
    pub items: Vec<String>,
    /// written as a list (a block, or `[a, b]`)
    pub list: bool,
    /// a scalar as written after `key:`
    raw: String,
}

impl Val {
    /// The value as a question shows it: a list as `[a, b]`, long text cut, an empty one named.
    pub fn shown(&self) -> String {
        let text = if self.list { format!("[{}]", self.items.join(", ")) } else { self.items.join(", ") };
        if text.trim().is_empty() {
            return crate::i18n::tr("tpl-merge-empty");
        }
        if text.chars().count() > SHOWN_CHARS {
            return format!("{}…", text.chars().take(SHOWN_CHARS).collect::<String>());
        }
        text
    }

    fn same(&self, other: &Val) -> bool {
        self.items.len() == other.items.len() && self.items.iter().zip(&other.items).all(|(a, b)| a.trim() == b.trim())
    }

    fn value(&self) -> Value {
        if self.list {
            Value::List(self.items.clone())
        } else {
            Value::Raw(self.raw.clone())
        }
    }

    /// This list with the entries of `other` that it lacks (compared without case) behind it.
    fn union(&self, other: &Val) -> Value {
        let mut items = self.items.clone();
        for n in &other.items {
            if !holds(&items, n) {
                items.push(n.clone());
            }
        }
        Value::List(items)
    }
}

/// Is `entry` one of `items`, compared trimmed and without case?
fn holds(items: &[String], entry: &str) -> bool {
    items.iter().any(|i| i.trim().to_lowercase() == entry.trim().to_lowercase())
}

/// A key of a front matter as it is written.
struct Entry {
    key: String,
    lower: String,
    val: Val,
}

/// The keys of the front matter of `text` in order, with the spelling and the written value of each.
fn entries(text: &str) -> Vec<Entry> {
    let mut raws: BTreeMap<String, (String, String)> = BTreeMap::new();
    for line in markdown::front_matter_head(text).lines().skip(1) {
        if line.starts_with(|c: char| c.is_whitespace() || c == '-' || c == '#') {
            continue;
        }
        if let Some((k, rest)) = line.split_once(':').filter(|(k, _)| !k.trim().is_empty()) {
            raws.entry(k.trim().to_lowercase()).or_insert_with(|| (k.trim().to_string(), rest.trim().to_string()));
        }
    }
    markdown::front_matter_entries(text)
        .into_iter()
        .map(|(lower, items, scalar)| {
            let (key, raw) = raws.get(&lower).cloned().unwrap_or_else(|| (lower.clone(), items.first().cloned().unwrap_or_default()));
            let list = !scalar && !items.is_empty();
            Entry { key, lower, val: Val { items, list, raw } }
        })
        .collect()
}

/// A key that is not asked and not changed (TPL-077).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// `created:`, with the note's own date (empty: the note has none yet)
    Created { date: String },
    /// a key of an add-on or the host
    Owned { key: String, owner: String },
}

/// A key whose value differs: the note's and the template's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub key: String,
    pub old: Val,
    pub new: Val,
}

/// What the merge does before anything is asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// the keys that are added (or filled in), as written in the template
    pub added: Vec<String>,
    /// the keys the note has with the same value
    pub same: Vec<String>,
    pub kept: Vec<Kept>,
    /// the keys to ask, in the order of the template
    pub asks: Vec<Ask>,
    adds: Vec<(String, Val)>,
}

/// What one question shows; the same for the merge of a template and "Update from event" (TPL-086).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub key: String,
    /// the note's value and the new one, as shown
    pub old: String,
    pub new: String,
    /// a list value: it can be added to
    pub is_list: bool,
}

impl Plan {
    /// A list whose every entry the note's list holds already is no question: the key counts as the same (TPL-114). For a
    /// template that is merged into a note, not for "Update from event" (TPL-086), where a shorter list is a change.
    #[must_use]
    pub fn held_lists_are_same(mut self) -> Plan {
        let held = |a: &Ask| a.old.list && a.new.list && a.new.items.iter().all(|n| holds(&a.old.items, n));
        let (same, asks): (Vec<Ask>, Vec<Ask>) = std::mem::take(&mut self.asks).into_iter().partition(held);
        self.same.extend(same.into_iter().map(|a| a.key));
        self.asks = asks;
        self
    }

    /// The questions of [`Plan::asks`].
    pub fn questions(&self) -> Vec<Question> {
        self.asks.iter().map(|a| Question { key: a.key.clone(), old: a.old.shown(), new: a.new.shown(), is_list: a.old.list || a.new.list }).collect()
    }

    /// The line under the choices: "Added: … · Same: … · Kept: created (<date>), <key> (owned by <add-on>)" (TPL-078).
    pub fn summary(&self) -> String {
        use crate::i18n::tr_args;
        let mut parts: Vec<String> = Vec::new();
        if !self.added.is_empty() {
            parts.push(tr_args("tpl-merge-added", &[("keys", self.added.join(", ").as_str())]));
        }
        if !self.same.is_empty() {
            parts.push(tr_args("tpl-merge-same", &[("keys", self.same.join(", ").as_str())]));
        }
        if !self.kept.is_empty() {
            let each: Vec<String> = self
                .kept
                .iter()
                .map(|k| match k {
                    Kept::Created { date } if date.is_empty() => crate::i18n::tr("tpl-merge-kept-created-undated"),
                    Kept::Created { date } => tr_args("tpl-merge-kept-created", &[("date", date.as_str())]),
                    Kept::Owned { key, owner } => tr_args("tpl-merge-kept-owned", &[("key", key.as_str()), ("owner", owner.as_str())]),
                })
                .collect();
            parts.push(tr_args("tpl-merge-kept", &[("keys", each.join(", ").as_str())]));
        }
        parts.join(" · ")
    }
}

/// What the person chooses for one key (TPL-078).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Keep,
    Overwrite,
    /// a list: the note's entries and the template's new ones
    Add,
    KeepRest,
    OverwriteRest,
}

/// The choices of a question in the order they are listed: Keep (the default), Overwrite, Add for a list, Keep all the rest, Overwrite all the rest.
pub fn choices(is_list: bool) -> Vec<Choice> {
    let mut all = vec![Choice::Keep, Choice::Overwrite];
    if is_list {
        all.push(Choice::Add);
    }
    all.extend([Choice::KeepRest, Choice::OverwriteRest]);
    all
}

/// What is done with one asked key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Keep,
    Overwrite,
    Add,
}

/// One decision for each of `n` asked keys from the answers so far: "all the rest" decides the key it was chosen at and every key after it
/// (a list is kept or overwritten as a whole); a key with no answer is kept.
pub fn decide(n: usize, answers: &[Choice]) -> Vec<Decision> {
    let mut out: Vec<Decision> = Vec::with_capacity(n);
    for answer in answers {
        let (decision, rest) = match answer {
            Choice::Keep => (Decision::Keep, false),
            Choice::Overwrite => (Decision::Overwrite, false),
            Choice::Add => (Decision::Add, false),
            Choice::KeepRest => (Decision::Keep, true),
            Choice::OverwriteRest => (Decision::Overwrite, true),
        };
        if rest {
            out.resize(n.max(out.len()), decision);
            break;
        }
        out.push(decision);
    }
    out.resize(n.max(out.len()), Decision::Keep);
    out.truncate(n);
    out
}

/// What the merge of `template_front` (the template's front matter as expanded, `---` lines and all) into `note` does (TPL-076, TPL-077):
/// a key the note lacks is added; the same value is left; `created:` and the keys of `owned` are kept; any other key with a different
/// value is to be asked (a template merge then takes [`Plan::held_lists_are_same`]).
pub fn plan(note: &str, template_front: &str, owned: &Owned) -> Plan {
    let mine = entries(note);
    let mut plan = Plan::default();
    let mut seen: Vec<String> = Vec::new();
    for t in entries(template_front) {
        if NEVER_COPIED.contains(&t.lower.as_str()) || seen.contains(&t.lower) {
            continue;
        }
        seen.push(t.lower.clone());
        let old = mine.iter().find(|e| e.lower == t.lower).map(|e| &e.val);
        let owner = if t.lower == "created" { None } else { owned.owner_of(&t.lower) };
        if old.is_some_and(|o| o.same(&t.val)) {
            plan.same.push(t.key);
        } else if t.lower == "created" {
            plan.kept.push(Kept::Created { date: old.map(|o| o.items.join(", ")).unwrap_or_default() });
        } else if let Some(owner) = owner {
            plan.kept.push(Kept::Owned { key: t.key, owner: owner.to_string() });
        } else {
            match old.filter(|o| !o.items.is_empty()) {
                // the template has nothing to say about a key the note has a value for
                Some(_) if t.val.items.is_empty() => plan.same.push(t.key),
                Some(o) => plan.asks.push(Ask { key: t.key, old: o.clone(), new: t.val }),
                None => {
                    plan.added.push(t.key.clone());
                    plan.adds.push((t.key, t.val));
                }
            }
        }
    }
    plan
}

/// `note` with the merge done: the added keys, and the asked keys as `decisions` say (one for each of [`Plan::asks`], see [`decide`]). Only
/// the lines of the changed keys change; a note with no front matter gets one at its top when a key is added.
pub fn apply(note: &str, plan: &Plan, decisions: &[Decision]) -> String {
    let mut text = note.to_string();
    for (key, val) in &plan.adds {
        text = properties::write(&text, key, &val.value());
    }
    for (ask, decision) in plan.asks.iter().zip(decisions) {
        let value = match decision {
            Decision::Keep => continue,
            Decision::Overwrite => ask.new.value(),
            Decision::Add => ask.old.union(&ask.new),
        };
        text = properties::write(&text, &ask.key, &value);
    }
    text
}

/// How many bytes the front matter at the top of `text` takes, its closing `---` line included; 0 when there is none.
pub fn front_len(text: &str) -> usize {
    let n = markdown::front_matter_lines(text);
    text.split_inclusive('\n').take(n).map(str::len).sum()
}

/// The front matter at the top of `text` (empty when there is none) and the rest.
pub fn split(text: &str) -> (&str, &str) {
    text.split_at(front_len(text))
}

/// The body `body` of a template as it goes into `note` at the byte `at` (TPL-101), and where the byte `cursor` of it is now: its
/// headings are moved so that the highest is one level below the heading of the section at `at` (kept as written above the first
/// heading, and inside a code block), and a text that starts with a block (a heading, a quote, a table, a list, a fence) starts a line of its own.
pub fn fit_at(note: &str, at: usize, body: &str, cursor: usize) -> (String, usize) {
    let at = at.min(note.len());
    let (mut out, mut cursor) = (body.to_string(), cursor.min(body.len()));
    let line = note.as_bytes()[..at].iter().filter(|b| **b == b'\n').count();
    let in_code = crate::markdown::fenced_code_lines(note).get(line).copied().unwrap_or(false);
    let starts: Vec<usize> = std::iter::once(0).chain(note.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let above = crate::markdown::find_headings(note).into_iter().take_while(|h| starts.get(h.0).is_some_and(|s| *s < at)).last();
    let heads = crate::markdown::find_headings(body);
    if let (false, Some((_, level, _)), Some(highest)) = (in_code, above, heads.iter().map(|h| h.1).min()) {
        let lines: Vec<usize> = std::iter::once(0).chain(body.match_indices('\n').map(|(i, _)| i + 1)).collect();
        for (li, old, _) in heads.into_iter().rev() {
            let new = (old + level + 1).saturating_sub(highest).clamp(1, 6);
            let from = lines[li];
            out.replace_range(from..from + old, &"#".repeat(new));
            if cursor > from {
                cursor = (cursor + new).saturating_sub(old).max(from);
            }
        }
    }
    let block = ["#", ">", "|", "- ", "* ", "```", "$$"].iter().any(|m| out.starts_with(m));
    if block && at > 0 && !note[..at].ends_with('\n') {
        out.insert(0, '\n');
        cursor += 1;
    }
    (out, cursor)
}
