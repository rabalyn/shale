//! Randomized data-safety test (ADR-0003: "we never lose or corrupt data").
//!
//! Random sequences of operations run against the real app on a real folder: create, edit and
//! autosave, a second program changing, deleting and creating files, files Shale can't read, a
//! rename, a move, trash, link rewrites, and any of them while a folder is read-only (a failing
//! write). The seeds are fixed, so a failure repeats. After every step these must hold:
//!
//! 1. **Nothing is lost.** Every version of a file (each has a unique token `<n>`) that existed
//!    before the step is still there after it: as a file (also in the trash or a conflict copy),
//!    or in a buffer that is still unsaved. The only versions allowed to go are those the step
//!    replaced on purpose: the other program's own overwrites and deletes, the user typing over
//!    an unsaved text, and a save over exactly the version the buffer had loaded.
//! 2. **No torn files.** Every file is empty or complete (starts with its token, ends with
//!    `END`); bytes that are not UTF-8 are only ever the ones the test wrote.
//! 3. **Nothing outside the vault** is created, changed or removed (also not the folder beside
//!    it, where a temporary file of a bad path would land).
//! 4. **No temporary files** (`.shale-tmp-*`) are left anywhere.
//! 5. No unsaved buffer is for a note that could not be read.
//!
//! Text files (`.txt`, one of them in Windows-1252) take part (#1369, EDIT-315): typing, text that their character set cannot hold, saving, an
//! outside change, trash and rename, in the same checks. Before the end every buffer that could not be saved as it is gets Save as UTF-8.

use super::*;
use crate::vault::Stamp;
use std::collections::BTreeMap;

/// xorshift64*: small, fixed, no dependency.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            None
        } else {
            Some(&items[self.below(items.len())])
        }
    }
}

const STEMS: [&str; 6] = ["Alpha", "Beta", "Gamma", "Delta", "Ärger", "Plan"];
const FOLDERS: [&str; 4] = ["", "a", "a/b", "c"];

/// The first `<n>` in `bytes`.
fn token(bytes: &[u8]) -> Option<u64> {
    let start = bytes.iter().position(|b| *b == b'<')? + 1;
    let len = bytes[start..].iter().position(|b| *b == b'>')?;
    std::str::from_utf8(&bytes[start..start + len]).ok()?.parse().ok()
}

/// The bytes of a file as the test wrote them: Shale's `created:` and `modified:` (VAULT-045) taken off.
fn plain(bytes: &[u8]) -> Vec<u8> {
    match std::str::from_utf8(bytes) {
        Ok(t) => crate::note_props::unstamped(t).into_bytes(),
        Err(_) => bytes.to_vec(),
    }
}

fn well_formed(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let body = bytes.strip_prefix(b"\xff\xfe").unwrap_or(bytes);
    let t = token(body);
    t.is_some() && body.starts_with(b"<") && body.ends_with(format!("<{}> END\n", t.unwrap()).as_bytes()) && (body.len() == bytes.len() || std::str::from_utf8(bytes).is_err())
}

#[derive(Clone, Debug, PartialEq)]
enum Holder {
    File(PathBuf, Stamp),
    Mem,
}

/// Every file under `root` (the trash and `.shale` too): path and content.
pub(super) fn all_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &Path, rel: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(root.join(rel)).unwrap().map(|e| e.unwrap()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let r = rel.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                walk(root, &r, out);
            } else {
                match crate::fsutil::read(root.join(&r)) {
                    Ok(b) => out.push((r.clone(), b)),
                    Err(e) => {
                        panic!("{e}; type {:?} meta {:?} entries {:?}", e.kind(), std::fs::symlink_metadata(root.join(&r)), std::fs::read_dir(root.join(&r).parent().unwrap()).map(|d| d.map(|e| e.unwrap().file_name()).collect::<Vec<_>>()))
                    }
                }
            }
        }
    }
    let mut out = vec![];
    walk(root, Path::new(""), &mut out);
    out
}

fn holders(app: &ShaleApp, root: &Path) -> BTreeMap<u64, Vec<Holder>> {
    let mut m: BTreeMap<u64, Vec<Holder>> = BTreeMap::new();
    for (p, bytes) in all_files(root) {
        if let Some(t) = token(&plain(&bytes)) {
            m.entry(t).or_default().push(Holder::File(p, Stamp::of_bytes(&bytes)));
        }
    }
    // (a buffer without edits whose file is nowhere is the only holder of its text too, DATA-044)
    let only = |p: &Path| app.vault.as_ref().is_some_and(|v| v.unplaced.contains(p));
    for (_, d) in app.notes.iter().filter(|(p, d)| d.dirty || only(p)) {
        if let Some(t) = token(d.text.as_bytes()) {
            m.entry(t).or_default().push(Holder::Mem);
        }
    }
    for (_, d) in app.text_tabs.iter().filter_map(|(p, t)| Some((p, t.doc.as_ref()?))).filter(|(p, d)| d.dirty || only(p)) {
        if let Some(t) = token(d.text.as_bytes()) {
            m.entry(t).or_default().push(Holder::Mem);
        }
    }
    m
}

struct Sim {
    seed: u64,
    app: ShaleApp,
    sandbox: test_dir::TestDir,
    root: PathBuf,
    rng: Rng,
    next: u64,
    log: Vec<String>,
    locked: Vec<PathBuf>,
}

impl Sim {
    fn new(seed: u64) -> Sim {
        let sandbox = test_dir::TestDir::new(&format!("fuzz-{seed}"));
        let root = sandbox.join("vault");
        for f in FOLDERS {
            std::fs::create_dir_all(root.join(f)).unwrap();
        }
        std::fs::create_dir_all(sandbox.join("outside")).unwrap();
        crate::fsutil::write_atomic(&sandbox.join("outside/sentinel"), b"do not touch\n").unwrap();
        let mut sim = Sim {
            seed,
            app: ShaleApp::build(Options { screenshot: None, vault: Some(root.clone()), view: None, keys: None }, false),
            sandbox,
            root,
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            next: 1,
            log: vec![],
            locked: vec![],
        };
        sim.app.cfg.date_prefix_new_notes = false;
        for stem in STEMS.iter().take(4) {
            let folder = FOLDERS[sim.rng.below(FOLDERS.len())];
            let text = sim.content();
            let p = sim.root.join(folder).join(format!("{stem}.md"));
            crate::fsutil::write_atomic(&p, text.as_bytes()).unwrap();
        }
        // two text files: one UTF-8, one in Windows-1252
        for (name, latin) in [("Text1.txt", false), ("Text2.txt", true)] {
            let folder = FOLDERS[sim.rng.below(FOLDERS.len())];
            let bytes = sim.text_bytes(latin);
            crate::fsutil::write_atomic(&sim.root.join(folder).join(name), &bytes).unwrap();
        }
        sim.app.vault.as_mut().unwrap().rescan();
        sim
    }

    /// The bytes of a text file with a new token; `latin`: with a letter that is one byte in Windows-1252 and no UTF-8.
    fn text_bytes(&mut self, latin: bool) -> Vec<u8> {
        let n = self.next;
        self.next += 1;
        let mut bytes = format!("<{n}> text").into_bytes();
        if latin {
            bytes.extend_from_slice(b" caf\xe9");
        }
        bytes.extend_from_slice(format!("\n<{n}> END\n").as_bytes());
        bytes
    }

    fn texts_on_disk(&self) -> Vec<PathBuf> {
        all_files(&self.root).into_iter().map(|f| f.0).filter(|p| p.extension().is_some_and(|e| e == "txt") && !p.starts_with(".trash") && !p.starts_with(".shale")).collect()
    }

    /// Open the text file `rel` in a tab with its buffer; false when it has none (it is read-only).
    fn open_text(&mut self, rel: &Path) -> bool {
        self.app.open(rel, false);
        let abs = self.root.join(rel);
        let tab = self.app.text_tabs.entry(rel.to_path_buf()).or_default();
        if tab.doc.is_none() {
            tab.take_disk(&abs);
        }
        tab.doc.is_some()
    }

    /// One random step on a text file. Returns the versions it replaces on purpose.
    fn text_step(&mut self) -> Vec<u64> {
        let mut allowed = vec![];
        let texts = self.texts_on_disk();
        let Some(rel) = self.rng.pick(&texts).cloned() else { return allowed };
        match self.rng.below(9) {
            // type something that can be saved, or something that the file's character set cannot hold (it stays unsaved)
            0..=3 => {
                if self.open_text(&rel) {
                    let n = self.next;
                    self.next += 1;
                    let unencodable = self.rng.below(3) == 0;
                    let text = if unencodable { format!("<{n}> \u{141}\n<{n}> END\n") } else { format!("<{n}> typed\n<{n}> END\n") };
                    let doc = self.app.text_tabs.get_mut(&rel).and_then(|t| t.doc.as_mut()).unwrap();
                    if doc.dirty || self.app.vault.as_ref().is_some_and(|v| v.unplaced.contains(&rel)) {
                        allowed.extend(token(doc.text.as_bytes()));
                    }
                    self.log.push(format!("type text {} <{n}>{}", rel.display(), if unencodable { " (Ł)" } else { "" }));
                    doc.text = text;
                    doc.dirty = true;
                    doc.last_edit = Instant::now() - Duration::from_secs(5);
                }
            }
            4 | 5 => {
                self.log.push("autosave".into());
                self.app.autosave();
            }
            // another program writes the file
            6 => {
                let old = crate::fsutil::read(self.root.join(&rel)).ok();
                allowed.extend(old.as_deref().and_then(token));
                let bytes = self.text_bytes(false);
                // another program is not held back by the folder that Shale's write fails in
                self.unlock_all();
                self.log.push(format!("outside write text {}", rel.display()));
                crate::fsutil::write_atomic(&self.root.join(&rel), &bytes).unwrap();
            }
            7 => {
                self.log.push(format!("trash text {}", rel.display()));
                self.app.trash(&rel);
            }
            _ => {
                let name = format!("{}.txt", STEMS[self.rng.below(STEMS.len())]);
                self.log.push(format!("rename text {} -> {name}", rel.display()));
                let _ = self.app.rename(&rel, &name);
            }
        }
        allowed
    }

    fn content(&mut self) -> String {
        let n = self.next;
        self.next += 1;
        let link = STEMS[self.rng.below(STEMS.len())];
        format!("<{n}> note [[{link}]]\n<{n}> END\n")
    }

    fn notes_on_disk(&self) -> Vec<PathBuf> {
        all_files(&self.root).into_iter().map(|f| f.0).filter(|p| p.extension().is_some_and(|e| e == "md") && !p.starts_with(".trash") && !p.starts_with(".shale")).collect()
    }

    fn folders(&self) -> Vec<PathBuf> {
        let mut f = vec![PathBuf::new()];
        f.extend(self.app.vault.as_ref().unwrap().folders.iter().cloned());
        f
    }

    /// Close a folder for writing. Only Unix folders can be closed that way: on Windows a
    /// read-only folder still takes files, so there this operation of the run does nothing.
    fn lock(&mut self, dir: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(self.root.join(dir), std::fs::Permissions::from_mode(0o555)).unwrap();
        }
        self.locked.push(dir.to_path_buf());
    }

    /// Make every folder writable again (a locked folder may have been renamed meanwhile).
    fn unlock_all(&mut self) {
        fn walk(p: &Path) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
            }
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                        walk(&e.path());
                    }
                }
            }
        }
        self.locked.clear();
        walk(&self.root);
    }

    fn open_doc(&mut self, rel: &Path) -> bool {
        if !self.app.notes.contains_key(rel) {
            self.app.open(rel, false);
        }
        self.app.notes.contains_key(rel)
    }

    /// One random step. Returns the versions it replaces on purpose.
    fn step(&mut self) -> Vec<u64> {
        let notes = self.notes_on_disk();
        let mut allowed = vec![];
        let op = self.rng.below(100);
        // some steps run with a read-only folder, so that a write fails
        if self.rng.below(100) < 12 && !(55..=68).contains(&op) {
            let mut dirs = self.folders();
            if self.root.join(".trash").is_dir() {
                dirs.push(PathBuf::from(".trash"));
            }
            let d = dirs[self.rng.below(dirs.len())].clone();
            self.log.push(format!("lock {}", d.display()));
            self.lock(&d);
        }
        if self.rng.below(100) < 25 {
            allowed = self.text_step();
            self.unlock_all();
            return allowed;
        }
        match op {
            // create
            0..=5 => {
                let folder = PathBuf::from(FOLDERS[self.rng.below(FOLDERS.len())]);
                let name = STEMS[self.rng.below(STEMS.len())];
                self.log.push(format!("create {}/{name}", folder.display()));
                if let Some(rel) = self.app.create_note(&folder, name, false) {
                    // the new note gets text the way typing does
                    let t = self.content();
                    let doc = self.app.notes.get_mut(&rel).unwrap();
                    // (the buffer of an open note that lost its file, DATA-044: the person sees its text and types over it)
                    if doc.dirty {
                        allowed.extend(token(doc.text.as_bytes()));
                    }
                    doc.text = t.into();
                    doc.dirty = true;
                    doc.last_edit = Instant::now() - Duration::from_secs(5);
                }
            }
            // open and type
            6..=26 => {
                if let Some(rel) = self.rng.pick(&notes).cloned() {
                    if self.open_doc(&rel) && self.app.notes[&rel].unreadable.is_none() {
                        let t = self.content();
                        let doc = self.app.notes.get_mut(&rel).unwrap();
                        if doc.dirty || self.app.vault.as_ref().is_some_and(|v| v.unplaced.contains(&rel)) {
                            allowed.extend(token(doc.text.as_bytes()));
                        }
                        self.log.push(format!("type {} {}", rel.display(), t.lines().next().unwrap()));
                        doc.text = t.clone().into();
                        doc.dirty = true;
                        doc.last_edit = Instant::now() - Duration::from_secs(5);
                        self.app.vault.as_mut().unwrap().set_note_text(&rel, &t);
                    }
                }
            }
            27..=40 => {
                self.log.push("autosave".into());
                self.app.autosave();
            }
            41..=46 => {
                self.log.push("flush".into());
                let _ = self.app.flush_all();
            }
            47..=54 => {
                self.log.push("rescan".into());
                self.app.rescan();
            }
            // another program writes a note
            55..=62 => {
                let rel = self.rng.pick(&notes).cloned().unwrap_or_else(|| PathBuf::from("New.md"));
                let old = crate::fsutil::read(self.root.join(&rel)).ok();
                allowed.extend(old.as_deref().and_then(token));
                let t = self.content();
                self.log.push(format!("outside write {} {}", rel.display(), t.lines().next().unwrap()));
                crate::fsutil::write_atomic(&self.root.join(&rel), t.as_bytes()).unwrap();
            }
            // another program leaves bytes that are not text
            63..=65 => {
                let rel = self.rng.pick(&notes).cloned().unwrap_or_else(|| PathBuf::from("Bad.md"));
                let old = crate::fsutil::read(self.root.join(&rel)).ok();
                allowed.extend(old.as_deref().and_then(token));
                let n = self.next;
                self.next += 1;
                self.log.push(format!("outside unreadable {} <{n}>", rel.display()));
                let mut bytes = vec![0xff, 0xfe];
                bytes.extend_from_slice(format!("<{n}> x\n<{n}> END\n").as_bytes());
                crate::fsutil::write_atomic(&self.root.join(&rel), &bytes).unwrap();
            }
            66..=68 => {
                if let Some(rel) = self.rng.pick(&notes).cloned() {
                    let old = crate::fsutil::read(self.root.join(&rel)).ok();
                    allowed.extend(old.as_deref().and_then(token));
                    self.log.push(format!("outside delete {}", rel.display()));
                    std::fs::remove_file(self.root.join(&rel)).unwrap();
                }
            }
            // rename (also with names that must be refused)
            69..=80 => {
                if let Some(rel) = self.rng.pick(&notes).cloned() {
                    let hostile = ["../outside/sentinel", "a/b", "..", "/etc/x", "../../x", "  "];
                    let name = if self.rng.below(5) == 0 { hostile[self.rng.below(hostile.len())].to_string() } else { STEMS[self.rng.below(STEMS.len())].to_string() };
                    self.log.push(format!("rename {} -> {name}", rel.display()));
                    let _ = self.app.rename(&rel, &name);
                }
            }
            81..=89 => {
                let target = self.rng.pick(&notes).cloned().or_else(|| self.folders().into_iter().nth(1));
                if let Some(rel) = target {
                    let mut dirs: Vec<String> = self.folders().iter().map(|p| p.to_string_lossy().into_owned()).collect();
                    dirs.push("../outside".into());
                    let into = PathBuf::from(&dirs[self.rng.below(dirs.len())]);
                    self.log.push(format!("move {} -> {}", rel.display(), into.display()));
                    let _ = self.app.move_into(&rel, &into);
                }
            }
            90..=96 => {
                if let Some(rel) = self.rng.pick(&notes).cloned() {
                    self.log.push(format!("trash {}", rel.display()));
                    self.app.trash(&rel);
                }
            }
            // a folder is renamed
            _ => {
                let dirs: Vec<PathBuf> = self.folders().into_iter().filter(|p| !p.as_os_str().is_empty()).collect();
                if let (Some(rel), 0) = (self.rng.pick(&dirs).cloned(), self.rng.below(2)) {
                    self.log.push(format!("trash folder {}", rel.display()));
                    self.app.trash(&rel);
                } else if let Some(rel) = self.rng.pick(&dirs).cloned() {
                    let name = format!("F{}", self.rng.below(3));
                    self.log.push(format!("rename folder {} -> {name}", rel.display()));
                    let _ = self.app.rename(&rel, &name);
                }
            }
        }
        self.unlock_all();
        allowed
    }

    fn check(&self, before: &BTreeMap<u64, Vec<Holder>>, bases: &HashMap<PathBuf, Stamp>, allowed: &[u64]) -> Result<(), String> {
        let after = holders(&self.app, &self.root);
        for (t, hs) in before {
            if after.contains_key(t) || allowed.contains(t) {
                continue;
            }
            // a save over exactly the version the buffer had loaded replaces it on purpose
            let justified = hs.iter().all(|h| matches!(h, Holder::File(p, st) if bases.get(p) == Some(st)));
            if !justified {
                return Err(format!("version <{t}> is lost (held by {hs:?})"));
            }
        }
        let files = all_files(&self.root);
        for (p, bytes) in &files {
            // the manifest of the trashed folders (VAULT-059, `trash::note_folder`) is Shale's own JSON file, not a note
            let manifest = p.file_name().is_some_and(|n| n == crate::trash::MANIFEST) && serde_json::from_slice::<serde_json::Value>(bytes).is_ok_and(|v| v.get("folders").is_some_and(|f| f.is_array()));
            if !manifest && !well_formed(&plain(bytes)) {
                return Err(format!("{} is torn or foreign: {:?}", p.display(), String::from_utf8_lossy(bytes)));
            }
            if p.file_name().is_some_and(|n| n.to_string_lossy().contains(".shale-tmp-")) {
                return Err(format!("temporary file left: {}", p.display()));
            }
        }
        let mut outer: Vec<String> = std::fs::read_dir(&self.sandbox).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        outer.sort();
        if outer != ["outside", "vault"] {
            return Err(format!("something appeared next to the vault: {outer:?}"));
        }
        let outside = all_files(&self.sandbox.join("outside"));
        if outside.len() != 1 || outside[0].1 != b"do not touch\n" {
            return Err("the folder outside the vault changed".into());
        }
        if let Some((p, _)) = self.app.notes.iter().find(|(_, d)| d.dirty && d.unreadable.is_some()) {
            return Err(format!("{} is unreadable and has unsaved edits", p.display()));
        }
        Ok(())
    }

    fn run(&mut self, steps: usize) {
        for i in 0..steps {
            let before = holders(&self.app, &self.root);
            let mut bases: HashMap<PathBuf, Stamp> = self.app.notes.iter().map(|(p, d)| (p.clone(), d.base)).collect();
            bases.extend(self.app.text_tabs.iter().filter_map(|(p, t)| Some((p.clone(), t.doc.as_ref()?.base))));
            let from = self.log.len();
            let unplaced = self.unplaced();
            let allowed = self.step();
            self.log_unplaced(i, &unplaced);
            let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.check(&before, &bases, &allowed)));
            let checked = checked.unwrap_or_else(|_| Err("the check itself failed".into()));
            if let Err(e) = checked {
                let ops = self.log[from.saturating_sub(12)..].join("\n  ");
                panic!("seed {}, step {i}: {e}\nlast operations:\n  {ops}", self.seed);
            }
        }
    }

    /// With every problem gone, one flush must save everything that is still unsaved.
    fn settle(&mut self) {
        self.unlock_all();
        // a text that its character set cannot hold is saved as UTF-8, as the person is offered
        for doc in self.app.text_tabs.values_mut().filter_map(|t| t.doc.as_mut()).filter(|d| d.dirty) {
            doc.use_utf8();
        }
        let first = self.app.flush_all();
        let second = self.app.flush_all();
        // (a buffer without an edit that is the only copy of its text stays unsaved until the person saves it somewhere, DATA-044)
        let edited = |p: &PathBuf| {
            let app = &self.app;
            app.notes.get(p).is_some_and(|d| d.dirty) || app.drawings.get(p).is_some_and(|d| d.dirty) || app.text_tabs.get(p).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty)
        };
        let dirty: Vec<PathBuf> = self.app.dirty_buffers().into_iter().filter(edited).collect();
        assert!(dirty.is_empty(), "{}", self.why_unsaved(&dirty, &format!("{first:?}, then {second:?}")));
        let before = holders(&self.app, &self.root);
        self.check(&before, &HashMap::new(), &[]).unwrap();
    }
}

impl Sim {
    fn unplaced(&self) -> std::collections::HashSet<PathBuf> {
        self.app.vault.as_ref().map(|v| v.unplaced.clone()).unwrap_or_default()
    }

    /// Which buffers step `i` left without a known place, with the last message, so that a failure names the step.
    fn log_unplaced(&mut self, i: usize, before: &std::collections::HashSet<PathBuf>) {
        let mut new: Vec<PathBuf> = self.unplaced().difference(before).cloned().collect();
        new.sort();
        if !new.is_empty() {
            let said: Vec<&String> = self.app.toasts.iter().map(|t| &t.0).collect();
            let line = format!("  (step {i} left without a place: {new:?}; messages {said:?})");
            self.log.push(line);
        }
    }

    /// What a failed [`Sim::settle`] says: which seed, why each buffer was not saved, how it stands to its file, and what happened last.
    fn why_unsaved(&self, dirty: &[PathBuf], flushed: &str) -> String {
        let mut out = format!("seed {}: still unsaved after the problems are gone: {dirty:?}\nflush_all: {flushed}\n", self.seed);
        for rel in dirty {
            let abs = self.root.join(rel);
            let disk = crate::fsutil::read(&abs).map(|b| Stamp::of_bytes(&b)).map_err(|e| e.kind());
            let folder = abs.parent().map(|p| p.is_dir());
            let unplaced = self.app.vault.as_ref().is_some_and(|v| v.unplaced.contains(rel));
            out.push_str(&format!("{}: file on disk {disk:?}, its folder there {folder:?}, unplaced {unplaced}\n", rel.display()));
            // where a file of the same name is, wherever that may be
            let same: Vec<PathBuf> = all_files(&self.root).into_iter().map(|f| f.0).filter(|p| p.file_name() == rel.file_name()).collect();
            out.push_str(&format!("  files of this name: {same:?}\n"));
            if let Some(d) = self.app.notes.get(rel) {
                out.push_str(&format!("  note: save_error {:?}, unreadable {:?}, base {:?}, text {:?}\n", d.save_error, d.unreadable, d.base, *d.text));
            }
            if let Some(d) = self.app.text_tabs.get(rel).and_then(|t| t.doc.as_ref()) {
                out.push_str(&format!("  text file: save_error {:?}, base {:?}, text {:?}\n", d.save_error, d.base, d.text));
            }
        }
        let job = &self.app.move_job;
        out.push_str(&format!("move job running {}, holds the files {}; lock of the files held {}\n", job.running(), job.holds_tree(), self.app.sync.tree.is_held()));
        let said: Vec<&String> = self.app.toasts.iter().map(|t| &t.0).collect();
        out.push_str(&format!("messages: {said:?}\nlast operations:\n  {}", self.log[self.log.len().saturating_sub(40)..].join("\n  ")));
        let marks: Vec<String> = self.log.iter().enumerate().filter(|(_, l)| l.contains("left without a place")).map(|(at, _)| self.log[at.saturating_sub(6)..=at].join("\n  ")).collect();
        out.push_str(&format!("\nsteps that left a buffer without a place:\n  {}", marks.join("\n  ...\n  ")));
        out
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        self.unlock_all();
    }
}

// spec: DATA-002, DATA-003, DATA-004, DATA-008, DATA-009, VAULT-014, VAULT-016, VAULT-018
#[test]
fn random_vault_operations_never_lose_data() {
    // (Running as root, a read-only folder does not stop a write, so the lock steps are plain
    // steps there; the other checks are the same.)
    let mut steps = 0;
    // Windows runs file operations several times slower (a run took over 120 s under nextest there): fewer seeds, the same steps each
    let seeds: u64 = if cfg!(windows) { 4 } else { 12 };
    for seed in 1..=seeds {
        let mut sim = Sim::new(seed);
        sim.run(1000);
        sim.settle();
        steps += 1000;
    }
    assert!(steps >= 1000 * seeds);
}

// spec: DATA-044
#[test]
fn data_044_the_fuzz_check_sees_a_dropped_clean_buffer_without_a_file() {
    let mut sim = Sim::new(1735);
    let rel = sim.app.create_note(Path::new(""), "Zed", false).unwrap();
    let text = sim.content();
    let doc = sim.app.notes.get_mut(&rel).unwrap();
    (doc.text, doc.dirty, doc.last_edit) = (text.into(), true, Instant::now() - Duration::from_secs(5));
    sim.app.flush_all().unwrap();
    std::fs::remove_file(sim.root.join(&rel)).unwrap();
    sim.app.vault.as_mut().unwrap().unplaced.insert(rel.clone());
    let before = holders(&sim.app, &sim.root);
    sim.check(&before, &HashMap::new(), &[]).unwrap();
    sim.app.notes.remove(&rel);
    // break: `|| only(p)` in `holders`
    assert!(sim.check(&before, &HashMap::new(), &[]).is_err());
}
