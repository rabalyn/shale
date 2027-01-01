//! Tags for imported things, without any server: plain counting over the vault's notes.
//!
//! - **Direct**: a tag whose words appear in the text ("lecture-hall-b" in "… Lecture Hall B …",
//!   or the last part of a nested tag) is set right away.
//! - **Learned**: for each tag, the words that appear in most of its notes but rarely in other
//!   notes. A text with several of those words gets the tag suggested. The word lists are learned
//!   again in the background from time to time and kept in `<vault>/.shale/tag-words.json`.
//!
//! Everything is deterministic: the same notes always give the same lists.

use crate::vault::NoteIndex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Words that say nothing about a topic (German and English).
const STOP: &[&str] = &[
    "aber",
    "alle",
    "allem",
    "allen",
    "aller",
    "alles",
    "also",
    "anbei",
    "andere",
    "anderen",
    "auch",
    "beim",
    "bereits",
    "bitte",
    "dann",
    "dass",
    "daher",
    "damit",
    "danke",
    "dank",
    "darf",
    "darum",
    "dass",
    "deine",
    "denen",
    "denn",
    "diese",
    "diesem",
    "diesen",
    "dieser",
    "dieses",
    "doch",
    "dort",
    "durch",
    "eine",
    "einem",
    "einen",
    "einer",
    "eines",
    "etwa",
    "etwas",
    "euch",
    "eure",
    "fuer",
    "für",
    "gerne",
    "gibt",
    "grüße",
    "gruesse",
    "grüßen",
    "haben",
    "habe",
    "hallo",
    "hast",
    "hatte",
    "hier",
    "ihre",
    "ihrem",
    "ihren",
    "ihrer",
    "immer",
    "jetzt",
    "kann",
    "kein",
    "keine",
    "können",
    "koennen",
    "könnte",
    "liebe",
    "lieber",
    "machen",
    "mehr",
    "meine",
    "meinen",
    "mich",
    "mit",
    "muss",
    "nach",
    "nicht",
    "noch",
    "nur",
    "oder",
    "ohne",
    "schon",
    "sehr",
    "sein",
    "seine",
    "sich",
    "sind",
    "sowie",
    "über",
    "ueber",
    "unsere",
    "unter",
    "viele",
    "viel",
    "vielen",
    "von",
    "vom",
    "wann",
    "warum",
    "weil",
    "wenn",
    "werde",
    "werden",
    "wieder",
    "wird",
    "wir",
    "wurde",
    "zum",
    "zur",
    "zwischen",
    "about",
    "after",
    "again",
    "also",
    "best",
    "could",
    "dear",
    "does",
    "from",
    "have",
    "hello",
    "here",
    "into",
    "just",
    "like",
    "make",
    "many",
    "more",
    "most",
    "much",
    "only",
    "other",
    "please",
    "regards",
    "should",
    "some",
    "such",
    "than",
    "thank",
    "thanks",
    "that",
    "their",
    "them",
    "then",
    "there",
    "these",
    "they",
    "this",
    "those",
    "very",
    "want",
    "were",
    "what",
    "when",
    "where",
    "which",
    "will",
    "with",
    "would",
    "your",
    "yours",
    "https",
    "http",
    "www",
    "mailto",
    "type",
    "email",
    "date",
    "subject",
    "tags",
    "message",
    "attachments",
    "original",
];

/// The words of a text: lower case, letters and digits (umlauts too), at least 4 characters,
/// no stop words, not only digits.
pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4 && !w.chars().all(|c| c.is_ascii_digit())).map(|w| w.to_lowercase()).filter(|w| !STOP.contains(&w.as_str())).collect()
}

/// The text with every run of non-letters as one space, lower case, padded with spaces.
fn flat(text: &str) -> String {
    let mut out = String::from(" ");
    let mut space = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    if !space {
        out.push(' ');
    }
    out
}

/// Tags that are written in the text: all words of the tag (or of the last part of a nested
/// tag) next to each other, e.g. `lecture-hall-b` in "Lecture Hall B".
pub fn direct(tags: &[String], text: &str) -> Vec<String> {
    let f = flat(text);
    let mut out: Vec<String> = Vec::new();
    for t in tags {
        let last = t.rsplit('/').next().unwrap_or(t);
        let phrase = flat(last);
        let letters = phrase.chars().filter(|c| c.is_alphanumeric()).count();
        // short tags ("ab", "it") match too much by accident
        if letters < 4 || STOP.contains(&phrase.trim()) {
            continue;
        }
        if f.contains(&phrase) && !out.contains(t) {
            out.push(t.clone());
        }
    }
    out.sort();
    out
}

/// For each tag, the words typical for its notes, with a score (0..1).
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
pub struct TagWords {
    pub tags: BTreeMap<String, Vec<(String, f32)>>,
    /// how many notes it was learned from
    pub notes: usize,
}

/// Learn from notes given as (their words, their tags).
pub fn learn(docs: &[(BTreeSet<String>, Vec<String>)]) -> TagWords {
    let n = docs.len();
    let mut df: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_tag: BTreeMap<&str, (usize, BTreeMap<&str, usize>)> = BTreeMap::new();
    for (ws, tags) in docs {
        for w in ws {
            *df.entry(w).or_default() += 1;
        }
        let mut seen = BTreeSet::new();
        for t in tags {
            if !seen.insert(t.as_str()) {
                continue;
            }
            let e = per_tag.entry(t).or_default();
            e.0 += 1;
            for w in ws {
                *e.1.entry(w).or_default() += 1;
            }
        }
    }
    let common = ((n as f32) * 0.3).max(3.0) as usize;
    let mut out = TagWords { tags: BTreeMap::new(), notes: n };
    for (tag, (count, tf)) in per_tag {
        if count < 2 {
            continue;
        }
        let tag_words: Vec<String> = flat(tag).split_whitespace().map(|s| s.to_string()).collect();
        let mut list: Vec<(String, f32)> = tf
            .into_iter()
            .filter(|(w, c)| *c >= 2 && !tag_words.iter().any(|t| t == w))
            .filter_map(|(w, c)| {
                let d = df[w];
                let in_tag = c as f32 / count as f32; // how many of the tag's notes have it
                let only_here = c as f32 / d as f32; // how many of the notes with it have the tag
                (in_tag >= 0.5 && only_here >= 0.6 && d <= common.max(c)).then(|| (w.to_string(), (in_tag * only_here * 100.0).round() / 100.0))
            })
            .collect();
        list.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        list.truncate(20);
        if !list.is_empty() {
            out.tags.insert(tag.to_string(), list);
        }
    }
    out
}

/// What the learning job needs of the vault, taken on the main thread: the `Arc`s of the note index (PERF-044), no text is copied.
pub fn job_input(v: &crate::vault::Vault) -> Vec<Arc<NoteIndex>> {
    v.notes.values().map(Arc::clone).collect()
}

/// Learn from the vault's notes (tags from `#tags` and the properties). `None`: `cancel` was
/// asked for, checked between two notes, and nothing was learned.
pub fn learn_from_vault(notes: &[Arc<NoteIndex>], cancel: &crate::busy::Cancel) -> Option<TagWords> {
    let mut docs: Vec<(BTreeSet<String>, Vec<String>)> = Vec::with_capacity(notes.len());
    for n in notes {
        if cancel.is_cancelled() {
            return None;
        }
        docs.push((words(&n.text), n.tags.clone()));
    }
    Some(learn(&docs))
}

/// The task of learning the words of the tags (TAG-003, JOB-023).
pub const TAG_LEARNING: crate::busy::Key = crate::busy::Key::new("tag-learning");

/// Learning is listed in the busy indicator only when it takes this long: it runs on its own
/// every half hour after a change, and a small vault is done in a moment.
pub const LISTED_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

/// Tags whose typical words are in the text: (tag, the words that matched), best first.
pub fn suggest(tw: &TagWords, text: &str, skip: &[String]) -> Vec<(String, Vec<String>)> {
    let ws = words(text);
    let mut out: Vec<(f32, String, Vec<String>)> = Vec::new();
    for (tag, list) in &tw.tags {
        if skip.iter().any(|s| s.eq_ignore_ascii_case(tag)) {
            continue;
        }
        let hits: Vec<&(String, f32)> = list.iter().filter(|(w, _)| ws.contains(w)).collect();
        let score: f32 = hits.iter().map(|h| h.1).sum();
        if hits.len() >= 2 || score >= 0.8 {
            out.push((score, tag.clone(), hits.iter().map(|h| h.0.clone()).collect()));
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    out.into_iter().take(8).map(|(_, t, w)| (t, w)).collect()
}

/// Where the learned lists are kept in a vault.
pub fn file_in(vault_root: &std::path::Path) -> std::path::PathBuf {
    vault_root.join(".shale").join("tag-words.json")
}

pub fn load(vault_root: &std::path::Path) -> Option<TagWords> {
    serde_json::from_str(&crate::fsutil::read_to_string(file_in(vault_root)).ok()?).ok()
}

pub fn save(vault_root: &std::path::Path, tw: &TagWords) -> std::io::Result<()> {
    crate::vault::place::check(vault_root)?;
    let p = file_in(vault_root);
    if let Some(d) = p.parent() {
        crate::fsutil::make_dirs_in(vault_root, d)?;
    }
    crate::fsutil::write_atomic_in(vault_root, &p, serde_json::to_string_pretty(tw).unwrap_or_default().as_bytes())
}

/// How long after a learning job started the next one may start (TAG-003).
const RELEARN_AFTER: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// The learned tag words of the open vault and the background job that learns them again.
pub struct TagLearner {
    /// words typical for each tag (learned from the vault)
    pub words: Option<TagWords>,
    job: Option<Learning>,
    /// the vault the words belong to
    root: Option<std::path::PathBuf>,
    /// the vault generation the last job started for
    pub(crate) generation: u64,
    /// when the last job started
    at: Option<std::time::Instant>,
    /// learned, but not saved because the vault has no `.shale/` of its own yet (VAULT-033, #595)
    unsaved: bool,
}

/// The running job: its result, and the task that keeps it listed (and ends with it, also when the
/// vault changes and the learner is dropped, VAULT-037).
struct Learning {
    rx: std::sync::mpsc::Receiver<Result<Option<TagWords>, String>>,
    _task: crate::busy::Task,
}

impl TagLearner {
    pub fn new() -> Self {
        Self { words: None, job: None, root: None, generation: u64::MAX, at: None, unsaved: false }
    }

    /// Forget the learned words so that they are learned again at once.
    pub fn forget(&mut self) {
        self.words = None;
        self.generation = u64::MAX;
        self.at = None;
        self.unsaved = false;
    }

    /// Keep the words in the vault: only when the vault has a `.shale/` of its own (a settings or
    /// state file, an undo history), so that opening a folder as a vault writes nothing into it
    /// (VAULT-033, #595). Until then they stay in memory, and the next `tick` after the folder is
    /// there saves them.
    fn keep(&mut self, root: &std::path::Path, tree: Option<&crate::git::TreeLock>, problems: &mut Vec<String>) {
        let Some(tw) = &self.words else { return };
        if !root.join(".shale").is_dir() {
            self.unsaved = true;
            return;
        }
        // the file is written under the lock on the vault's files, tried once (SYNC-146): while another job has it the words stay unsaved, and the next tick tries again
        let _held = match tree.map(crate::git::TreeLock::try_hold) {
            Some(None) => {
                self.unsaved = true;
                return;
            }
            Some(held) => held,
            None => None,
        };
        self.unsaved = false;
        if let Err(e) = save(root, tw) {
            problems.push(format!("Could not save the tag words: {e}"));
        }
    }

    /// Whether the vault changed since the last job started and the last one is old enough (or
    /// there was none): the next `tick` starts a job.
    fn due(&self, v: &crate::vault::Vault) -> bool {
        self.due_at(v, std::time::Instant::now())
    }

    /// `due` at a given time, so that the interval can be tested without waiting for it.
    fn due_at(&self, v: &crate::vault::Vault, now: std::time::Instant) -> bool {
        self.job.is_none() && v.generation != self.generation && self.at.map(|t| now.duration_since(t) > RELEARN_AFTER).unwrap_or(true)
    }

    /// Whether a learning job is running.
    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.job.is_some()
    }

    /// Whether a job runs or the next `tick` starts one (it learns the words of a vault it has not
    /// seen yet): the file `.shale/tag-words.json` may still be written (#272).
    #[cfg(test)]
    pub(crate) fn pending(&self, vault: Option<&crate::vault::Vault>) -> bool {
        self.job.is_some() || vault.is_some_and(|v| self.root.as_deref() != Some(v.root.as_path()) || self.due(v))
    }

    /// Learn the words again now and then (in the background), and keep them in the vault, under `tree` (the lock on the vault's files; none: a test of the words
    /// on their own). Returns what went wrong, for the person to see.
    pub fn tick(&mut self, vault: Option<&crate::vault::Vault>, busy: &crate::busy::Busy, tree: Option<&crate::git::TreeLock>) -> Vec<String> {
        let mut problems = Vec::new();
        if let Some(l) = &self.job {
            match l.rx.try_recv() {
                Ok(Err(e)) => {
                    self.job = None;
                    problems.push(format!("Learning tag words failed: {e}"));
                }
                // cancelled: nothing is written, and the words are learned again after the next change of the vault
                Ok(Ok(None)) => self.job = None,
                Ok(Ok(Some(tw))) => {
                    self.words = Some(tw);
                    self.job = None;
                    if let Some(v) = vault {
                        self.keep(&v.root, tree, &mut problems);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.job = None,
                Err(_) => {}
            }
        }
        let Some(v) = vault else { return problems };
        if self.unsaved && self.root.as_deref() == Some(v.root.as_path()) {
            self.keep(&v.root, tree, &mut problems);
        }
        if self.root.as_deref() != Some(v.root.as_path()) {
            // another vault: start with what was learned there before
            self.root = Some(v.root.clone());
            self.words = load(&v.root);
            self.unsaved = false;
            self.generation = u64::MAX;
            self.at = None;
        }
        if self.due(v) {
            if let Some(mut task) = busy.begin_listed_after(TAG_LEARNING, "Learning the words of the tags…", LISTED_AFTER) {
                let cancel = task.cancellable();
                self.generation = v.generation;
                self.at = Some(std::time::Instant::now());
                let notes = job_input(v);
                self.job = Some(Learning { rx: crate::jobs::spawn(move || learn_from_vault(&notes, &cancel), crate::jobs::wake_window), _task: task });
            }
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: TAG-002
    #[test]
    fn words_and_direct_tags() {
        let w = words("Hallo zusammen, der Beamer im Hörsaal B ist kaputt! 2026 https://x.de Grüße");
        assert_eq!(w.into_iter().collect::<Vec<_>>(), vec!["beamer", "hörsaal", "kaputt", "zusammen"]);
        let tags = vec!["lecture-hall-b".to_string(), "projekt/hörsaal".into(), "it".into(), "beamer".into(), "status".into()];
        assert_eq!(direct(&tags, "New projector for Lecture Hall B (Hörsaal); BEAMER broken"), vec!["beamer", "lecture-hall-b", "projekt/hörsaal"]);
        assert!(direct(&tags, "lecture hall bb").is_empty(), "whole words only");
    }

    // spec: TAG-002, TAG-003, VAULT-004
    #[test]
    fn learns_typical_words_and_suggests_tags() {
        let doc = |text: &str, tags: &[&str]| (words(text), tags.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let docs = vec![
            doc("Beamer Projektor Leinwand Hörsaal Stand", &["av-technik"]),
            doc("Projektor Leinwand Kabel HDMI", &["av-technik"]),
            doc("Leinwand Projektor Lampe getauscht", &["av-technik"]),
            doc("Mikrofon Funkstrecke Akku", &["audio"]),
            doc("Mikrofon Akku geladen Kabel", &["audio"]),
            doc("Kabel bestellt Rechnung", &[]),
            doc("Rechnung bezahlt Kabel", &[]),
        ];
        let tw = learn(&docs);
        let av: Vec<&str> = tw.tags["av-technik"].iter().map(|(w, _)| w.as_str()).collect();
        assert_eq!(av, vec!["leinwand", "projektor"], "words in most of its notes and rarely elsewhere; not 'kabel'");
        assert_eq!(tw.tags["audio"].iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>(), vec!["akku", "mikrofon"]);
        assert_eq!(learn(&docs), tw, "deterministic");
        let s = suggest(&tw, "Neue Leinwand und Projektor für Raum 3", &[]);
        assert_eq!(s, vec![("av-technik".to_string(), vec!["leinwand".to_string(), "projektor".into()])]);
        assert!(suggest(&tw, "Neue Leinwand und Projektor", &["av-technik".into()]).is_empty(), "tags already set are not suggested");
        assert!(suggest(&tw, "Nur ein Kabel", &[]).is_empty());
        // kept in the vault
        let d = test_dir::TestDir::new("tagwords");
        save(&d, &tw).unwrap();
        assert_eq!(load(&d), Some(tw));
    }

    use crate::busy::{Busy, Cancel};
    use std::time::Duration;

    fn vault_with_notes(tag: &str) -> (crate::vault::Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("tagwords-{tag}"));
        for (name, text) in [("A.md", "Beamer Projektor Leinwand #av"), ("B.md", "Projektor Leinwand Kabel #av")] {
            std::fs::write(d.join(name), text).unwrap();
        }
        (crate::vault::Vault::open(&d).unwrap(), d)
    }

    // spec: VAULT-033, TAG-003
    #[test]
    fn vault_033_the_words_stay_in_memory_until_the_vault_has_a_shale_folder_of_its_own() {
        let (v, d) = vault_with_notes("memory");
        let busy = Busy::default();
        let mut learner = TagLearner::new();
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        learner.tick(Some(&v), &busy, None);
        while busy.is_running(&TAG_LEARNING) {
            assert!(std::time::Instant::now() < end, "learning ends");
            assert!(learner.tick(Some(&v), &busy, None).is_empty());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(learner.words.is_some(), "the words are learned");
        assert!(!d.join(".shale").exists(), "a folder that is only opened gets no .shale/ for them");
        // the vault gets a `.shale/` (settings, state, an undo history): the next tick keeps the words in it
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        assert!(learner.tick(Some(&v), &busy, None).is_empty());
        assert!(file_in(&d).exists(), "kept once the vault has its own .shale/");
    }

    // spec: TAG-003, JOB-023
    #[test]
    fn tag_003_learning_is_a_task_that_is_listed_after_two_seconds_and_ends_with_the_job() {
        let (v, d) = vault_with_notes("task");
        // a vault with a `.shale/` of its own: the words are kept in it (VAULT-033, #595)
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        let busy = Busy::default();
        let mut learner = TagLearner::new();
        learner.tick(Some(&v), &busy, None);
        let info = busy.info(&TAG_LEARNING).expect("learning is a task from its start");
        assert_eq!((info.label.as_str(), info.cancellable), ("Learning the words of the tags…", true));
        // the clock is given: it is quick, so it is not shown at first, and shown when it has taken long
        assert!(busy.list_at(info.started + Duration::from_millis(1999)).is_empty());
        assert_eq!(busy.list_at(info.started + LISTED_AFTER).iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["Learning the words of the tags…"]);
        // one at a time
        assert!(busy.begin(TAG_LEARNING, "again").is_none());
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while busy.is_running(&TAG_LEARNING) {
            assert!(std::time::Instant::now() < end, "learning ends");
            assert!(learner.tick(Some(&v), &busy, None).is_empty());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(file_in(&d).exists(), "the words are written when the task has ended");
    }

    // spec: TAG-003
    #[test]
    fn tag_003_words_are_learned_again_only_after_a_change_and_half_an_hour() {
        let (v, _d) = vault_with_notes("interval");
        let mut learner = TagLearner::new();
        assert!(learner.due_at(&v, std::time::Instant::now()), "a vault not seen yet is learned at once");
        let started = std::time::Instant::now();
        learner.generation = v.generation;
        learner.at = Some(started);
        let half_hour = Duration::from_secs(30 * 60);
        assert_eq!(RELEARN_AFTER, half_hour);
        assert!(!learner.due_at(&v, started + half_hour + Duration::from_secs(60)), "no change of the vault: nothing to learn again");
        learner.generation = v.generation.wrapping_sub(1);
        assert!(!learner.due_at(&v, started + Duration::from_secs(120) + Duration::from_secs(1)), "changed, but two minutes (the old interval) are not enough");
        assert!(!learner.due_at(&v, started + half_hour - Duration::from_secs(1)), "changed, but the last job is younger than half an hour");
        assert!(!learner.due_at(&v, started + half_hour), "half an hour is not yet more than half an hour");
        assert!(learner.due_at(&v, started + half_hour + Duration::from_secs(1)), "changed and older than half an hour");
    }

    // spec: TAG-003, JOB-006, JOB-023
    #[test]
    fn tag_003_a_cancelled_learning_writes_nothing_and_ends_its_task() {
        let (v, d) = vault_with_notes("cancel");
        let busy = Busy::default();
        let mut learner = TagLearner::new();
        // a learner that has seen this vault and is not due: the job below is the one that runs
        learner.root = Some(v.root.clone());
        learner.generation = v.generation;
        learner.at = Some(std::time::Instant::now());
        let mut task = busy.begin_listed_after(TAG_LEARNING, "Learning the words of the tags…", LISTED_AFTER).unwrap();
        let cancel = task.cancellable();
        let (tx, rx) = std::sync::mpsc::channel();
        learner.job = Some(Learning { rx, _task: task });
        assert!(busy.cancel(busy.info(&TAG_LEARNING).unwrap().id), "Cancel reaches the job");
        assert!(cancel.is_cancelled());
        // the job ends early, with nothing
        tx.send(Ok(None)).unwrap();
        assert!(learner.tick(Some(&v), &busy, None).is_empty(), "no message for a Cancel the person asked for");
        assert!(learner.words.is_none() && !learner.running() && !busy.is_running(&TAG_LEARNING));
        assert!(!file_in(&d).exists(), "nothing is written");
    }

    // spec: TAG-003, JOB-006, JOB-023
    #[test]
    fn tag_003_learning_looks_at_the_cancel_token_between_two_notes() {
        let notes = notes_of(&[("A.md", "Projektor Leinwand", &["av"]), ("B.md", "Projektor Leinwand Kabel", &["av"])]);
        assert!(learn_from_vault(&notes, &Cancel::default()).is_some_and(|t| t.notes == 2));
        let stop = Cancel::default();
        stop.cancel();
        assert_eq!(learn_from_vault(&notes, &stop), None, "a cancelled learning has learned nothing");
    }

    fn notes_of(list: &[(&str, &str, &[&str])]) -> Vec<Arc<NoteIndex>> {
        list.iter().map(|(_, text, tags)| Arc::new(NoteIndex { text: text.to_string(), tags: tags.iter().map(|t| t.to_string()).collect(), ..Default::default() })).collect()
    }

    fn bigger_vault(tag: &str) -> (crate::vault::Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("tagwords-{tag}"));
        for (name, text) in [
            ("A.md", "x\nBeamer Projektor Leinwand Hörsaal #av"),
            ("B.md", "x\nProjektor Leinwand Kabel #av"),
            ("C.md", "x\nLeinwand Projektor Lampe getauscht #av"),
            ("D.md", "x\nMikrofon Funkstrecke Akku #audio"),
            ("E.md", "x\nMikrofon Akku geladen Kabel #audio"),
            ("F.md", "x\nKabel bestellt Rechnung"),
        ] {
            std::fs::write(d.join(name), text).unwrap();
        }
        (crate::vault::Vault::open(&d).unwrap(), d)
    }

    // spec: PERF-044, TAG-003
    #[test]
    fn perf_044_the_learning_job_is_handed_the_notes_of_the_index_and_no_text_is_copied() {
        let (v, _d) = bigger_vault("handover");
        let input = job_input(&v);
        assert_eq!(input.len(), v.notes.len());
        for note in &input {
            assert!(v.notes.values().any(|n| Arc::ptr_eq(note, n)), "the very Arc of the index, not a copy of its text");
        }
    }

    // spec: SYNC-146, TAG-003
    #[test]
    fn sync_146_learned_words_are_not_written_while_another_job_has_the_lock_and_are_written_once_when_it_is_let_go() {
        let (v, d) = vault_with_notes("busy-lock");
        std::fs::create_dir_all(d.join(".shale")).unwrap();
        let (busy, tree) = (Busy::default(), crate::git::TreeLock::for_vault(&d));
        let other = tree.try_hold().unwrap();
        let mut learner = TagLearner::new();
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        learner.tick(Some(&v), &busy, Some(&tree));
        while busy.is_running(&TAG_LEARNING) {
            assert!(std::time::Instant::now() < end, "learning ends");
            learner.tick(Some(&v), &busy, Some(&tree));
            std::thread::sleep(Duration::from_millis(2));
        }
        // the break: in `keep` write the file without `try_hold` on the lock
        learner.tick(Some(&v), &busy, Some(&tree));
        assert!(learner.words.is_some(), "the words are learned");
        assert!(!file_in(&d).exists(), "nothing was written while the other job had the lock");
        assert!(learner.unsaved, "and they stay unsaved");
        drop(other);
        assert!(learner.tick(Some(&v), &busy, Some(&tree)).is_empty());
        assert!(file_in(&d).exists() && !learner.unsaved, "written when the lock was let go");
    }
}
