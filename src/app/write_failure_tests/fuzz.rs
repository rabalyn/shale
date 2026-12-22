//! Area 9 of DATA-035: a random test of the writes, after the style of `data_fuzz_tests.rs`. A note, a drawing, text files in UTF-8 and in
//! Windows-1252 and a note with a checkbox are edited, saved, toggled, overwritten by another program, and left and opened again, and any of it
//! with a random fault at a random step of the writes (an error, a full disk, a crash, another program saving at the replacing step). The seeds are
//! fixed: the seed and the step are in every message, with the last operations.
//!
//! After every step: every token that was typed (`<n>`, in a buffer, a file, a conflict copy, the trash or the recovery folder) and was not typed over
//! or overwritten by another program is still in a dirty buffer or whole in a file of the vault or of the recovery folder; every file is whole; and
//! (until a crash has happened, which leaves hidden temporary files) no temporary file is left. A crash loses what is only in memory, and nothing else.
//! At the end every problem is gone, one flush saves everything, and the same holds.

use super::data_fuzz_tests::{all_files, Rng};
use super::texts::open_text;
use super::*;
use std::collections::{BTreeSet, HashMap};

const DOCS: [&str; 6] = ["N1.md", "N2.md", "D.excalidraw", "T1.txt", "T2.txt", "C.md"];

/// The steps of the write functions that a fault is put at.
const STEPS: [Step; 12] = [Step::OpenTemp, Step::Write, Step::ShortWrite, Step::SetMode, Step::CopyAttrs, Step::SyncFile, Step::Rename, Step::Exchange, Step::ReadBack, Step::Verify, Step::SyncDir, Step::ProbeExchange];

struct Sim {
    seed: u64,
    w: World,
    rng: Rng,
    next: u64,
    /// the tokens that must be somewhere
    required: BTreeSet<u64>,
    /// the token typed last into each document
    pend: HashMap<&'static str, u64>,
    log: Vec<String>,
    crashed_ever: bool,
}

/// The text of a document with the token `n`, in the form that the document's kind keeps whole.
fn body(name: &str, n: u64) -> String {
    match name {
        "C.md" => format!("- [ ] one <{n}>\n- [ ] two\n"),
        _ => format!("<{n}> typed\n<{n}> END\n"),
    }
}

/// The bytes another program writes to the document `name`, with the token `n`.
fn outside_bytes(name: &str, n: u64) -> Vec<u8> {
    match name {
        "D.excalidraw" => {
            let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
            s.extra.insert("note".into(), serde_json::Value::from(format!("<{n}>")));
            s.to_json().into_bytes()
        }
        "T2.txt" => {
            // Windows-1252: the letter é is the one byte 0xe9
            let mut v = format!("<{n}> outside caf").into_bytes();
            v.push(0xe9);
            v.extend(format!("\n<{n}> END\n").bytes());
            v
        }
        "C.md" => format!("- [ ] outside <{n}>\n").into_bytes(),
        _ => format!("<{n}> outside\n<{n}> END\n").into_bytes(),
    }
}

/// Every file of the folder that holds `marker`, and whether a dirty buffer does.
fn holders(w: &World, marker: &[u8]) -> (Vec<PathBuf>, bool) {
    let has = |b: &[u8]| b.windows(marker.len()).any(|x| x == marker);
    let mut files = Vec::new();
    for (p, b) in all_files(&w.dir) {
        // (the undo files of `.shale` keep typed text too, but they are no place the person looks)
        // (nor is the hidden file that a cut-off write leaves)
        if p.components().next().is_some_and(|c| c.as_os_str() == ".shale") || p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".shale-")) {
            continue;
        }
        if has(&b) {
            files.push(p);
        }
    }
    let rescued = all_files(&w.rec).iter().any(|(_, b)| has(b));
    let app = &w.app;
    let buffered = app.notes.values().any(|d| d.dirty && has(d.text.as_bytes()))
        || app.drawings.values().any(|d| d.dirty && d.file_text().is_ok_and(|t| has(t.as_bytes())))
        || app.text_tabs.values().filter_map(|t| t.doc.as_ref()).any(|d| d.dirty && has(d.text.as_bytes()));
    (files, buffered || rescued)
}

impl Sim {
    fn new(seed: u64) -> Sim {
        let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json();
        let latin = b"<1> start caf\xe9\n<1> END\n";
        let files: [(&str, &[u8]); 6] =
            [("N1.md", b"<1> start\n<1> END\n"), ("N2.md", b"<1> start\n<1> END\n"), ("D.excalidraw", scene.as_bytes()), ("T1.txt", b"<1> start\n<1> END\n"), ("T2.txt", latin), ("C.md", b"- [ ] one <1>\n- [ ] two\n")];
        let mut w = world(&format!("fuzz-{seed}"), &files);
        w.app.cfg.date_prefix_new_notes = false;
        Sim { seed, w, rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), next: 2, required: BTreeSet::new(), pend: HashMap::new(), log: vec![], crashed_ever: false }
    }

    fn token(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn ensure_open(&mut self, name: &str) -> bool {
        let rel = Path::new(name);
        if name.ends_with(".txt") {
            open_text(&mut self.w.app, name);
            return self.w.app.text_tabs.get(rel).is_some_and(|t| t.doc.is_some());
        }
        if !self.w.app.notes.contains_key(rel) && !self.w.app.drawings.contains_key(rel) {
            self.w.app.open(rel, false);
        }
        self.w.app.notes.get(rel).is_some_and(|d| d.unreadable.is_none()) || self.w.app.drawings.get(rel).is_some_and(|d| d.error.is_none())
    }

    /// The person types a new text with a new token into the document; what was typed before in it and not saved is typed over on purpose.
    fn type_into_doc(&mut self, name: &'static str) {
        if self.w.app.vault.is_none() || !self.ensure_open(name) {
            return;
        }
        let n = self.token();
        self.log.push(format!("type {name} <{n}>"));
        let rel = Path::new(name);
        let app = &mut self.w.app;
        if name == "D.excalidraw" {
            let d = app.drawings.get_mut(rel).unwrap();
            d.scene.extra.insert("note".into(), serde_json::Value::from(format!("<{n}>")));
            d.dirty = true;
            d.last_edit = Instant::now() - Duration::from_secs(5);
        } else if name.ends_with(".txt") {
            let d = app.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()).unwrap();
            d.text = if name == "T2.txt" { format!("<{n}> typed caf\u{e9}\n<{n}> END\n") } else { body(name, n) };
            d.dirty = true;
            d.last_edit = Instant::now() - Duration::from_secs(5);
        } else {
            crate::app::data_tests::type_text(app, name, &body(name, n));
        }
        if let Some(old) = self.pend.insert(name, n) {
            self.required.remove(&old);
        }
        self.required.insert(n);
    }

    /// Another program overwrites the document: the tokens that only that file held are overwritten on purpose.
    fn outside_write(&mut self, name: &'static str) {
        let n = self.token();
        self.log.push(format!("outside write {name} <{n}>"));
        self.release(name);
        let _ = crate::fsutil::write_atomic(&self.w.dir.join(name), &outside_bytes(name, n));
    }

    /// The tokens held by no buffer and by no file but `name` are no longer required: that file is about to be replaced by another program.
    fn release(&mut self, name: &str) {
        let gone: Vec<u64> = self
            .required
            .iter()
            .copied()
            .filter(|t| {
                let (files, buffered) = holders(&self.w, format!("<{t}>").as_bytes());
                !buffered && !files.is_empty() && files.iter().all(|p| p == Path::new(name))
            })
            .collect();
        for t in gone {
            self.required.remove(&t);
        }
    }

    fn operate(&mut self) {
        let kind = self.rng.below(100);
        let name = DOCS[self.rng.below(DOCS.len())];
        // a fault for this operation: an error, a full disk, a crash, or another program saving at the replace
        let fault = if self.rng.below(100) < 55 {
            let step = STEPS[self.rng.below(STEPS.len())];
            let nth = self.rng.below(4);
            let pick = self.rng.below(10);
            Some((step, nth, pick))
        } else {
            None
        };
        let mut outside: Option<&'static str> = None;
        let armed = fault.map(|(step, nth, pick)| {
            self.log.push(format!("fault {step:?} #{nth} kind {pick}"));
            match pick {
                0..=3 => fault::arm(step, nth, Fault::Error),
                4..=6 => fault::arm(step, nth, Fault::NoSpace),
                7 => fault::arm(step, nth, Fault::Crash),
                _ => {
                    // another program, at the first replacing step: before every save of the operation
                    let target = DOCS[self.rng.below(DOCS.len())];
                    outside = Some(target);
                    let (path, n) = (self.w.dir.join(target), self.next + 1000);
                    fault::arm(if pick == 8 { Step::Exchange } else { Step::Rename }, 0, Fault::Run(Box::new(move || drop(crate::fsutil::write_atomic(&path, &outside_bytes(target, n))))))
                }
            }
        });
        if let Some(target) = outside {
            self.release(target);
            self.next += 1000;
        }
        // what a file holds now must still be in one after a crash (another program's target was released above)
        let on_disk: Vec<u64> = self.required.iter().copied().filter(|t| !holders(&self.w, format!("<{t}>").as_bytes()).0.is_empty()).collect();
        match kind {
            0..=29 => {
                if armed.is_some() && self.rng.below(2) == 0 {
                    self.log.push("autosave".into());
                    self.w.app.autosave();
                } else {
                    self.log.push("flush".into());
                    let _ = self.w.app.flush_all();
                }
            }
            30..=49 => {
                self.log.push("toggle C.md".into());
                if self.w.app.vault.is_some() {
                    self.w.app.toggle_task(Path::new("C.md"), 3);
                }
            }
            50..=64 => {
                self.log.push("leave and open again".into());
                let root = self.w.dir.to_path_buf();
                self.w.app.leave_open_vault();
                if self.w.app.vault.is_none() {
                    self.w.app.open_vault(&root);
                }
            }
            _ => {
                self.log.push(format!("rescan after {name}"));
                self.w.app.rescan();
            }
        }
        let crashed = fault::crashed();
        drop(armed);
        if crashed {
            self.crash(&on_disk);
        }
    }

    /// The process is gone: no `on_exit`, a new window on the folder, and what only the memory held is gone; `on_disk`, the tokens that a file held
    /// before the operation, are all still in one.
    fn crash(&mut self, on_disk: &[u64]) {
        self.log.push("crash".into());
        self.crashed_ever = true;
        let World { app, dir, rec } = std::mem::replace(&mut self.w, world("fuzz-spare", &[]));
        drop(app);
        let mut next = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        next.cfg.date_prefix_new_notes = false;
        next.recovery.root = rec.join("recovery");
        self.w = World { app: next, dir, rec };
        // (`pend` stays: a text that was saved before the crash is still typed over by the next one)
        let gone = |t: &u64| {
            let (files, kept) = holders(&self.w, format!("<{t}>").as_bytes());
            files.is_empty() && !kept
        };
        let lost: Vec<u64> = self.required.iter().copied().filter(gone).collect();
        for t in lost {
            assert!(!on_disk.contains(&t), "seed {}: the crash lost <{t}>, which a file held before it\nlast operations:\n  {}", self.seed, self.log[self.log.len().saturating_sub(10)..].join("\n  "));
            self.required.remove(&t);
        }
    }

    /// Every typed token is somewhere, every file is whole, and no temporary file is left (before a crash).
    fn check(&self) -> Result<(), String> {
        for t in &self.required {
            let (files, buffered) = holders(&self.w, format!("<{t}>").as_bytes());
            if files.is_empty() && !buffered {
                return Err(format!("the text <{t}> is in no buffer and in no file"));
            }
        }
        for (p, b) in all_files(&self.w.dir) {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name.starts_with(".shale-") {
                if !self.crashed_ever {
                    return Err(format!("a temporary file is left: {}", p.display()));
                }
                continue;
            }
            if p.components().any(|c| c.as_os_str().to_string_lossy().starts_with(".shale")) {
                continue;
            }
            let whole = match p.extension().map(|e| e.to_string_lossy().into_owned()).as_deref() {
                Some("excalidraw") => crate::drawing::Scene::parse(&String::from_utf8_lossy(&b)).is_ok(),
                Some("md") | Some("txt") => {
                    let text = match String::from_utf8(b.clone()) {
                        Ok(t) => t,
                        Err(_) => crate::encoding::Charset::Windows1252.decode_single(&b),
                    };
                    let text = crate::note_props::unstamped(&text);
                    if name.starts_with('C') {
                        text.starts_with("- [") && text.ends_with('\n')
                    } else {
                        text.ends_with("END\n") && text.starts_with('<')
                    }
                }
                _ => true,
            };
            if !whole {
                return Err(format!("{} is torn or foreign: {:?}", p.display(), String::from_utf8_lossy(&b)));
            }
        }
        Ok(())
    }

    fn run(&mut self, steps: usize) {
        for i in 0..steps {
            let from = self.log.len();
            match self.rng.below(100) {
                0..=44 => {
                    let name = DOCS[self.rng.below(DOCS.len())];
                    self.type_into_doc(name);
                }
                45..=52 => {
                    let name = DOCS[self.rng.below(DOCS.len())];
                    self.outside_write(name);
                }
                _ => self.operate(),
            }
            if let Err(e) = self.check() {
                let ops = self.log[from.saturating_sub(10)..].join("\n  ");
                panic!("seed {}, step {i}: {e}\nlast operations:\n  {ops}", self.seed);
            }
        }
    }

    /// With every problem gone one flush saves everything that is still unsaved.
    fn settle(&mut self) {
        let _ = self.w.app.flush_all();
        let _ = self.w.app.flush_all();
        let dirty = self.w.app.dirty_buffers();
        assert!(dirty.is_empty(), "seed {}: still unsaved after the problems are gone: {dirty:?}", self.seed);
        if let Err(e) = self.check() {
            panic!("seed {} at the end: {e}", self.seed);
        }
    }
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::save_note: in the `Err(e)` arm add `doc.dirty = false;` (a failed save calls the buffer clean and its text is in no file); or crates/shale-fsio/src/lib.rs,
// replace_by_exchange: `Some(Err(e)) => Err(named(path, e))` becomes `Some(Err(_)) => Ok(Replaced::Done)` (a failed exchange is called done)
#[test]
fn data_035_random_edits_with_random_faults_and_outside_writes_never_lose_a_typed_text() {
    // Windows runs file operations several times slower: fewer seeds, the same steps each
    let seeds: u64 = if cfg!(windows) { 2 } else { 6 };
    for seed in 1..=seeds {
        let mut sim = Sim::new(seed);
        sim.run(120);
        sim.settle();
    }
}
