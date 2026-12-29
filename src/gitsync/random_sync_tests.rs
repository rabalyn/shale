//! A randomised check of the git sync (SYNC-127, part of #1392): three devices over one bare remote, a seeded run of edits,
//! renames, deletions, files that git ignores (some shared with `add -f`), a local ignored file where another device's folder comes and
//! a local ignored folder where another device's file comes, merges that are cut off, syncs, and one purge of a deleted chat message in
//! the middle. At the end every typed line is in a file, a conflict copy or the history, no file has conflict markers, all devices
//! stand on the remote's commit, and the purged text is in no object of any device or of the remote.
//!
//! The run is counted, not timed: a fixed number of steps per seed and a fixed list of seeds (DEV-130); a failure names the
//! seed and the step, and the same seed replays the same run.

use super::purge_sync_tests::{gc, objects, red, secret_note, NOTE, PIC, SECRET};
use crate::git::history;
use crate::git::purge::{self, Consent, Outcome};
use crate::git::tests::{assert_no_markers, read, write, Env};
use crate::git::*;
use std::fs;
use std::path::{Path, PathBuf};

/// Steps of one run (each is one edit, rename, deletion, ignored file or sync).
const STEPS: usize = 30;
/// The seeds, one run each.
const SEEDS: [u64; 4] = [11, 22, 33, 44];
const DEVICES: usize = 3;

/// A small deterministic generator (xorshift): the same seed, the same run.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1)
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

struct Run {
    seed: u64,
    env: Env,
    remote: PathBuf,
    devs: Vec<PathBuf>,
    rng: Rng,
    /// Every line a device typed, each one text that is no part of another.
    typed: Vec<String>,
    /// What was done, in order, for the message of a failure.
    log: Vec<String>,
    purged: bool,
}

/// The files of a working tree, vault-relative with `/`, without `.git/` and (unless `all`) the folder git ignores.
fn tree_files(root: &Path, all: bool) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, all: bool, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let path = e.path();
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            let name = rel.to_string_lossy().into_owned();
            if name == ".git" || (!all && rel == Path::new("Ignored")) {
                continue;
            }
            if e.file_type().unwrap().is_dir() {
                walk(root, &path, all, out);
            } else {
                out.push(crate::vault::rel_to_string(&rel));
            }
        }
    }
    let mut out = vec![];
    walk(root, root, all, &mut out);
    out.sort();
    out
}

impl Run {
    fn new(seed: u64) -> Run {
        let env = Env::new(&format!("random-{seed}"));
        let remote = env.bare();
        let devs: Vec<PathBuf> = (0..DEVICES).map(|i| env.vault(&format!("d{i}"), &remote)).collect();
        // a shared start: three notes, a chat note with a message that is deleted later, and a rule that ignores a folder
        write(&devs[0], ".gitignore", "/Ignored/\n/p[0-9]*\n");
        write(&devs[0], "A.md", "A\n");
        write(&devs[0], "B.md", "B\n");
        write(&devs[0], "dir/C.md", "C\n");
        write(&devs[0], NOTE, &secret_note());
        write(&devs[0], PIC, "picture of a password");
        env.sync(&devs[0]);
        for d in &devs[1..] {
            env.sync(d);
        }
        // the message is deleted on d0 (the text and the file), and that reaches the remote: its history holds the text
        purge::scrub_tree(crate::git::TreeGuard::shared_test(), &devs[0], &[red()]).unwrap();
        env.sync(&devs[0]);
        Run { seed, env, remote, devs, rng: Rng::new(seed), typed: vec![], log: vec![], purged: false }
    }

    fn line(&mut self) -> String {
        let l = format!("[t{}-{:04}]", self.seed, self.typed.len());
        self.typed.push(l.clone());
        l
    }

    fn sync(&mut self, d: usize) {
        self.env.sync(&self.devs[d]);
        assert_no_markers(&self.devs[d]);
    }

    /// A note of the working tree that the random steps may change (never the chat note of the purge, never `.gitignore`).
    fn pick(&mut self, d: usize) -> Option<String> {
        // (not the files of the clash steps: `p<step>`, ignored and local to a device)
        let clash = |f: &str| f.starts_with('p') && f[1..].starts_with(|c: char| c.is_ascii_digit());
        let files: Vec<String> = tree_files(&self.devs[d], false).into_iter().filter(|f| f != NOTE && f != PIC && f != ".gitignore" && f.ends_with(".md") && !clash(f)).collect();
        (!files.is_empty()).then(|| files[self.rng.below(files.len())].clone())
    }

    fn step(&mut self, step: usize) {
        let d = self.rng.below(DEVICES);
        let kind = self.rng.below(12);
        self.log.push(format!("step {step}: device {d}, kind {kind}, next line {}", self.typed.len()));
        match kind {
            0..=3 => {
                // a line typed into an existing note, or into a new one
                let rel = match self.pick(d).filter(|_| self.rng.below(4) != 0) {
                    Some(r) => r,
                    None => format!("N{step}.md"),
                };
                let old = fs::read_to_string(self.devs[d].join(&rel)).unwrap_or_default();
                let l = self.line();
                write(&self.devs[d], &rel, &format!("{old}{l}\n"));
            }
            4 | 5 => self.sync(d),
            6 => {
                // a rename (after a sync, so what was typed is in a commit before the old name is gone)
                self.sync(d);
                if let Some(rel) = self.pick(d) {
                    let to = format!("R{step}.md");
                    fs::rename(self.devs[d].join(&rel), self.devs[d].join(&to)).unwrap();
                }
            }
            7 => {
                // a deletion (after a sync, for the same reason)
                self.sync(d);
                if let Some(rel) = self.pick(d) {
                    fs::remove_file(self.devs[d].join(&rel)).unwrap();
                }
            }
            9 => self.clash(step, d),
            10 => self.cut_off(d),
            _ => {
                // a file of the ignored folder, now and then shared with `add -f` (then another device's own file there meets it)
                let rel = format!("Ignored/P{}.md", self.rng.below(2));
                let old = fs::read_to_string(self.devs[d].join(&rel)).unwrap_or_default();
                let l = self.line();
                write(&self.devs[d], &rel, &format!("{old}{l}\n"));
                if self.rng.below(2) == 0 {
                    self.env.git(&self.devs[d], &["add", "-f", rel.as_str()]);
                }
            }
        }
    }

    /// A local ignored file where another device's folder comes, or a local ignored folder where its file comes (`add -f` makes the other
    /// device's path tracked). Nothing of the local one may be lost.
    fn clash(&mut self, step: usize, d: usize) {
        let e = (d + 1) % DEVICES;
        let name = format!("p{step}");
        let (l1, l2) = (self.line(), self.line());
        let (here, there) = if self.rng.below(2) == 0 { (name.clone(), format!("{name}/a.md")) } else { (format!("{name}/x.md"), name.clone()) };
        write(&self.devs[d], &here, &format!("{l1}\n"));
        write(&self.devs[e], &there, &format!("{l2}\n"));
        self.env.git(&self.devs[e], &["add", "-f", there.as_str()]);
    }

    /// A merge that is cut off: d has a commit of its own on a note, e pushes a change of the same note, d fetches and starts the merge
    /// as the sync does (with its note) and "dies" there; the next sync of d must undo it and lose nothing, also what is typed meanwhile.
    fn cut_off(&mut self, d: usize) {
        let e = (d + 1) % DEVICES;
        self.sync(d);
        self.sync(e);
        let Some(rel) = self.pick(d) else { return };
        if !self.devs[e].join(&rel).exists() {
            return;
        }
        let (l1, l2) = (self.line(), self.line());
        let old = fs::read_to_string(self.devs[d].join(&rel)).unwrap_or_default();
        write(&self.devs[d], &rel, &format!("{old}{l1}\n"));
        self.env.git(&self.devs[d], &["add", "-A"]);
        self.env.git(&self.devs[d], &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "local"]);
        let old = fs::read_to_string(self.devs[e].join(&rel)).unwrap_or_default();
        write(&self.devs[e], &rel, &format!("{old}{l2}\n"));
        self.sync(e);
        self.env.git(&self.devs[d], &["fetch", "-q", "origin"]);
        let ours = self.env.git(&self.devs[d], &["rev-parse", "HEAD"]);
        let theirs = self.env.git(&self.devs[d], &["rev-parse", "refs/remotes/origin/main"]);
        super::interrupted::begin(&self.env.git, &self.devs[d], &ours, &theirs, &[], &[]).unwrap();
        let m = self
            .env
            .git
            .run(
                &self.devs[d],
                &[
                    std::ffi::OsStr::new("-c"),
                    std::ffi::OsStr::new("user.name=t"),
                    std::ffi::OsStr::new("-c"),
                    std::ffi::OsStr::new("user.email=t@example.org"),
                    std::ffi::OsStr::new("merge"),
                    std::ffi::OsStr::new("--no-ff"),
                    std::ffi::OsStr::new("--no-edit"),
                    std::ffi::OsStr::new(&theirs),
                ],
            )
            .unwrap();
        if m.ok {
            super::interrupted::end(&self.env.git, &self.devs[d]).unwrap();
        } else if self.rng.below(2) == 0 {
            // the person goes on typing before the next start
            if let Some(other) = self.pick(d) {
                let l = self.line();
                let old = fs::read_to_string(self.devs[d].join(&other)).unwrap_or_default();
                write(&self.devs[d], &other, &format!("{old}{l}\n"));
                // the next sync of d undoes the merge; what was typed meanwhile must be somewhere at once
                let had_markers = old.contains("<<<<<<<");
                self.sync(d);
                let here = self.everything_of(d);
                assert!(
                    here.contains(l.as_str()),
                    "seed {}: {l}, typed into {other} (the conflicted note was {rel}, markers in it: {had_markers}) while the merge was cut off, is lost by the next sync; what was done:\n{}",
                    self.seed,
                    self.log.join("\n")
                );
            }
        }
    }

    /// All the text device `d` holds: its files (ignored ones too), the kept marker texts of the git folder and its history.
    fn everything_of(&self, d: usize) -> String {
        let dev = &self.devs[d];
        let mut all = String::new();
        for f in tree_files(dev, true) {
            if let Ok(t) = crate::fsutil::read_to_string(dev.join(&f)) {
                all.push_str(&t);
            }
        }
        let shelf = dev.join(".git").join("shale-recovered");
        for f in tree_files(&shelf, true) {
            if let Ok(t) = crate::fsutil::read_to_string(shelf.join(&f)) {
                all.push_str(&t);
            }
        }
        all.push_str(&self.env.git(dev, &["log", "--all", "-p", "--format=", "--no-color"]));
        all
    }

    /// d0 takes the deleted message out of the synced history (consent given), as the settings do.
    fn purge(&mut self) {
        self.sync(0);
        let repo = history::locate(&self.env.git, &self.devs[0], &self.env.folder("data/history")).unwrap();
        let opts = self.env.opts("d0");
        let reds = [red()];
        match purge::run(&repo, &opts, &TreeLock::default(), &reds, &Consent::No).unwrap() {
            Outcome::NeedsConsent(a) => {
                let done = purge::run(&repo, &opts, &TreeLock::default(), &reds, &Consent::Given { tip: a.tip.unwrap() }).unwrap();
                assert!(matches!(done, Outcome::Purged { pushed: true, .. }), "seed {}: {done:?}", self.seed);
                self.purged = true;
            }
            other => panic!("seed {}: the history of the remote holds the text, so the purge asks first: {other:?}", self.seed),
        }
    }

    fn finish(&mut self) {
        // converge: every device syncs, three rounds (a merge on one device is taken in by the others in the next round)
        for _ in 0..3 {
            for d in 0..DEVICES {
                self.sync(d);
            }
        }
        let tip = self.env.git(&self.remote, &["rev-parse", "main"]);
        for (i, d) in self.devs.iter().enumerate() {
            assert_eq!(self.env.git(d, &["rev-parse", "HEAD"]), tip, "seed {}: device {i} is on the remote's commit", self.seed);
            assert_eq!(self.env.git(d, &["status", "--porcelain"]), "", "seed {}: device {i} has nothing uncommitted", self.seed);
            assert_no_markers(d);
        }
        // every typed line is in a file (a note, a conflict copy, a file of the ignored folder) or in the history of some repository
        let mut universe = String::new();
        for d in &self.devs {
            for f in tree_files(d, true) {
                if let Ok(t) = crate::fsutil::read_to_string(d.join(&f)) {
                    universe.push_str(&t);
                }
            }
            universe.push_str(&self.env.git(d, &["log", "--all", "-p", "--format=", "--no-color"]));
        }
        universe.push_str(&self.env.git(&self.remote, &["log", "--all", "-p", "--format=", "--no-color"]));
        // text with markers that a cut-off merge left is kept in the git folder (and reported), outside the vault
        for d in &self.devs {
            let shelf = d.join(".git").join("shale-recovered");
            for f in tree_files(&shelf, true) {
                if let Ok(t) = crate::fsutil::read_to_string(shelf.join(&f)) {
                    universe.push_str(&t);
                }
            }
        }
        for l in &self.typed {
            if !universe.contains(l.as_str()) {
                let held: Vec<String> =
                    self.devs.iter().map(|d| format!("{}: in an object {}, reflog {}", d.display(), objects(&self.env, d).contains(l.as_str()), self.env.git(d, &["reflog", "--all", "-p", "--no-color"]).contains(l.as_str()))).collect();
                eprintln!("{}", held.join("\n"));
            }
            assert!(universe.contains(l.as_str()), "seed {}: the typed line {l} is lost; what was done:\n{}", self.seed, self.log.join("\n"));
        }
        // the purged text is in no file and in no object of any device or of the remote
        if self.purged {
            for d in &self.devs {
                for f in tree_files(d, true) {
                    assert!(!read(d, &f).contains(SECRET), "seed {}: {f} holds the purged text", self.seed);
                }
                gc(&self.env, d);
                assert!(!objects(&self.env, d).contains(SECRET), "seed {}: a device holds the purged text", self.seed);
            }
            gc(&self.env, &self.remote);
            assert!(!objects(&self.env, &self.remote).contains(SECRET), "seed {}: the remote holds the purged text", self.seed);
        }
    }
}

// spec: SYNC-127, SYNC-120, SYNC-121, SYNC-122, SYNC-123, SYNC-125, CHAT-449
#[test]
fn three_devices_with_random_edits_renames_deletions_ignored_files_and_a_purge_lose_no_typed_line_and_get_no_marker() {
    for seed in SEEDS {
        let mut run = Run::new(seed);
        let purge_at = STEPS / 4 + run.rng.below(STEPS / 2);
        for step in 0..STEPS {
            run.step(step);
            if step == purge_at {
                run.purge();
            }
        }
        run.finish();
    }
}
