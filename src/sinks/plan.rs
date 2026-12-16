//! The plan of a push (EXT-134): what the host offers the helper. The host chooses the entries with its publishing rules and gives them here as
//! [`PlanEntry`] values (a file of the vault, or a picture made in memory); this module applies the limits, keeps the order, answers
//! `sink/entries` in pages of 500 and finds an entry for `sink/open`. The helper gets no path of the vault, only keys.

use crate::digest::sha256_hex;
use shale_source_protocol::{check_only, EntryKind, SinkEntriesPage, SinkEntry, SinkHeld, SinkLimits, SinkOutside, MAX_PLAN, PLAN_PAGE};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where the content of an entry comes from when the helper asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// A file of the vault, copied only when asked.
    File(PathBuf),
    /// A picture the host drew (a formula, a drawing, a mermaid diagram): it has no file, the vault gets none.
    Memory(Vec<u8>),
}

/// One entry of the plan and where its content is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanEntry {
    pub entry: SinkEntry,
    pub content: Content,
}

/// An entry that was left out of the plan and why (too big, or a note the gate of EXT-159 refuses); the result of the run says it (EXT-134: never cut, the others go on).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub key: String,
    pub reason: String,
    /// the entry is a note (not a file or a picture): only notes are told to the helper (EXT-204)
    pub note: bool,
}

/// The plan of one run.
#[derive(Debug, Default)]
pub struct Plan {
    entries: Vec<PlanEntry>,
    pub left_out: Vec<LeftOut>,
    /// The files of the plan that each note shows (EXT-151): the note's key and the keys of the file entries it embeds or links, so a push of only
    /// some notes can serve the files those notes show and no other.
    shown: HashMap<String, HashSet<String>>,
    /// The notes with the sink's note property outside every home (EXT-156): not entries, so `sink/open` never serves them.
    pub outside: Vec<SinkOutside>,
    /// More notes were outside than `outside` holds.
    pub outside_truncated: bool,
    /// The notes with the property outside the homes that the gate refuses, so they are not in `outside` (EXT-204): their keys.
    pub outside_refused: Vec<String>,
    /// The files a note of the plan shows but that are held back because a private note that is not sent links them (EXT-200, ADDON-044): not entries of the plan, so
    /// `sink/open` never serves them; the helper is told, so that it does not take a file it sent earlier for one the page dropped.
    pub held: Vec<SinkHeld>,
}

impl Plan {
    /// The plan of `items` under the limits of the sink: a note over the note limit, a file or picture over the file limit is left out and
    /// reported, the rest keeps its order. A plan of more than [`MAX_PLAN`] entries is refused with a message.
    pub fn build(items: Vec<PlanEntry>, limits: &SinkLimits) -> Result<Plan, String> {
        let (note_max, file_max) = limits.effective();
        let mut plan = Plan::default();
        for item in items {
            let max = if item.entry.kind == EntryKind::Note { note_max } else { file_max };
            if item.entry.size > max {
                plan.left_out.push(LeftOut { key: item.entry.key.clone(), note: item.entry.kind == EntryKind::Note, reason: format!("too big: {} MB is over the limit of {} MB", mb(item.entry.size), mb(max)) });
            } else {
                plan.entries.push(item);
            }
        }
        if plan.entries.len() > MAX_PLAN {
            return Err(format!("the plan has {} entries, more than the {MAX_PLAN} that one push takes: narrow the rules that choose the notes", plan.entries.len()));
        }
        Ok(plan)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The keys, by key, of the notes that exist and are chosen, or carry the sink's property outside the homes, but are not sent in this run (EXT-204): too big, or refused
    /// by the gate. The helper is told these, so a page it sent earlier is not called gone.
    pub fn left_out_notes(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.left_out.iter().filter(|l| l.note).map(|l| l.key.clone()).chain(self.outside_refused.iter().cloned()).collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// Records that the note `note` shows the file `file` (EXT-151); a file that is not an entry of the plan is not recorded.
    pub fn show(&mut self, note: &str, file: &str) {
        if self.find(file, None).is_some_and(|(_, e)| e.entry.kind == EntryKind::File) {
            self.shown.entry(note.to_string()).or_default().insert(file.to_string());
        }
    }

    /// Checks the `only` of a push of some notes (EXT-151) before anything is started: at most [`shale_source_protocol::MAX_ONLY`] keys, none twice,
    /// and each the key of a **note** entry of this plan (a file, a picture or a key the plan does not have is refused with its name).
    pub fn check_only(&self, only: &[String]) -> Result<(), String> {
        check_only(only)?;
        // a note the gate refused or that was too big is not in the plan: the reason is the answer, not "not a note of this push"
        if let Some(l) = only.iter().find_map(|k| self.left_out.iter().find(|l| l.key == *k)) {
            return Err(format!("only: {} is not sent: {}", l.key, l.reason));
        }
        match only.iter().find(|k| self.find(k, None).is_none_or(|(_, e)| e.entry.kind != EntryKind::Note)) {
            Some(bad) => Err(format!("only: {bad} is not a note of this push")),
            None => Ok(()),
        }
    }

    /// The keys `sink/open` may serve in a push of only the notes `only` (EXT-151): those notes and the files they show; the `render` entries of
    /// those notes have the notes' keys, so they are served with them.
    pub fn open_only(&self, only: &[String]) -> HashSet<String> {
        let mut allowed: HashSet<String> = only.iter().cloned().collect();
        allowed.extend(only.iter().filter_map(|k| self.shown.get(k)).flatten().cloned());
        allowed
    }

    /// The keys of the notes and files of the plan (a render entry has the key of its note): what a status entry may name (EXT-138).
    pub fn keys(&self) -> HashSet<String> {
        self.entries.iter().map(|e| e.entry.key.clone()).collect()
    }

    /// The hash of each **note** entry's copy by key: what a review was made from and a push is compared with (XWIKI-184).
    pub fn note_hashes(&self) -> std::collections::BTreeMap<String, String> {
        self.entries.iter().filter(|e| e.entry.kind == EntryKind::Note).map(|e| (e.entry.key.clone(), e.entry.sha256.clone())).collect()
    }

    /// The keys of the **note** entries of the plan (the notes a review may be asked about, EXT-330).
    pub fn note_keys(&self) -> HashSet<String> {
        self.entries.iter().filter(|e| e.entry.kind == EntryKind::Note).map(|e| e.entry.key.clone()).collect()
    }

    /// The page of `sink/entries` that starts at `offset`: at most [`PLAN_PAGE`] entries; past the end it is empty.
    pub fn page(&self, offset: u64) -> SinkEntriesPage {
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(self.entries.len());
        let end = (start + PLAN_PAGE).min(self.entries.len());
        SinkEntriesPage { entries: self.entries[start..end].iter().map(|e| e.entry.clone()).collect(), total: self.entries.len() as u64 }
    }

    /// The entry a `sink/open` names: a note or file by its key, a render entry by its key and block. A key outside the plan is none.
    pub fn find(&self, key: &str, block: Option<u32>) -> Option<(usize, &PlanEntry)> {
        self.entries.iter().enumerate().find(|(_, e)| e.entry.key == key && e.entry.block == block && (block.is_some() == (e.entry.kind == EntryKind::Render)))
    }
}

fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20)
}

/// The hash of a file, remembered by its size and modified time so that an incremental push of a big vault reads only what changed (EXT-134).
#[derive(Debug, Default)]
pub struct HashCache {
    known: HashMap<PathBuf, (u64, SystemTime, String)>,
    /// How many files were read to be hashed (the count of work the tests assert on).
    pub hashed: usize,
}

impl HashCache {
    /// The size and SHA-256 of the file at `path`.
    pub fn hash(&mut self, path: &Path) -> Result<(u64, String), String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
        let (size, modified) = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        if let Some((s, m, h)) = self.known.get(path) {
            if *s == size && *m == modified {
                return Ok((size, h.clone()));
            }
        }
        let hash = hash_file(path)?;
        self.hashed += 1;
        self.known.insert(path.to_path_buf(), (size, modified, hash.clone()));
        Ok((size, hash))
    }
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = crate::fsutil::open_read(path).map_err(|e| e.to_string())?;
    let mut ctx = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(ctx.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// An entry for bytes made in memory (a rendered picture): its size and hash are of the bytes.
pub fn memory_entry(mut entry: SinkEntry, bytes: Vec<u8>) -> PlanEntry {
    entry.size = bytes.len() as u64;
    entry.sha256 = sha256_hex(&bytes);
    PlanEntry { entry, content: Content::Memory(bytes) }
}
