//! How long the parts of a move off the window's thread take in a vault of 10,000 notes (VAULT-072, #1429). Not a test of a
//! time (DEV-130): it asserts that the moves happen and prints what each part took. Run it alone, in a release build:
//!
//! `cargo nextest run --release --features bench --run-ignored only --no-capture -E 'test(vault_072_measure)'`
//!
//! `detach` is the window's work before the job starts; `job` runs on the job's thread; `swap`, `after_move` and `replay`
//! (a key typed during the move) are the window's follow, which should fit into a frame. The old index is dropped on a
//! thread of its own (`drop`), which the window only starts (`hand over`).

use super::*;
use crate::bench::{alloc, vault_gen};
use std::time::Instant;

const NOTES: usize = 10_000;
const ROUNDS: usize = 5;
const OPEN_NOTES: usize = 10;

/// What the parts took, each round.
#[derive(Default)]
struct Took(Vec<(&'static str, Vec<u128>)>);

impl Took {
    fn of<T>(&mut self, part: &'static str, f: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        let out = f();
        let us = began.elapsed().as_micros();
        self.add(part, us);
        out
    }

    fn add(&mut self, part: &'static str, us: u128) {
        match self.0.iter_mut().find(|(p, _)| *p == part) {
            Some((_, all)) => all.push(us),
            None => self.0.push((part, vec![us])),
        }
    }

    fn print(&mut self, what: &str) {
        for (part, all) in &mut self.0 {
            all.sort_unstable();
            println!("{what:<14} {part:<11} median {:>9} µs  max {:>9} µs", all[all.len() / 2], all[all.len() - 1]);
        }
    }
}

/// A window on the vault at `root` with `OPEN_NOTES` notes open in tabs.
fn window_on(root: &Path) -> ShaleApp {
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    let mut open: Vec<PathBuf> = app.vault.as_ref().expect("the vault is read").notes.keys().cloned().collect();
    open.sort();
    for rel in open.into_iter().take(OPEN_NOTES) {
        app.open(&rel, true);
        app.ensure_buffer(&rel);
    }
    app
}

/// Rename `a` to `b` and back, `ROUNDS` times, in the parts of the design, and print what each took.
fn measure(app: &mut ShaleApp, what: &str, a: &Path, b: &Path) {
    let mut took = Took::default();
    let (mut from, mut to) = (a.to_path_buf(), b.to_path_buf());
    let (mut rewritten, mut held) = (0, 0);
    for _ in 0..ROUNDS {
        let guard = app.hold_sync_tree().expect("the lock is free");
        let v = app.vault.as_ref().expect("the vault is open");
        let is_dir = v.abs(&from).is_dir();
        let before = alloc::snapshot().live;
        let mut job = took.of("detach", || v.detached());
        held = alloc::snapshot().live.saturating_sub(before);
        let done = took.of("job", || job.rename(&guard, &from, &to, true)).expect("the rename is done");
        rewritten = done.changed.len();
        let v = app.vault.as_mut().expect("the vault is open");
        let old = took.of("swap", || v.take_over(job));
        took.of("after_move", || app.after_move(&from, &to, is_dir, &done.changed));
        // a key typed into an open note during the move goes into the new index again
        let v = app.vault.as_mut().expect("the vault is open");
        let note = app.notes.keys().next().expect("a note is open").clone();
        let text = format!("{}x", v.notes.get(&note).map_or("", |n| n.text.as_str()));
        took.of("replay", || v.set_note_text(&note, &text));
        // the old index goes to a thread of its own, which the window does not wait for
        let dropper = took.of("hand over", || {
            std::thread::spawn(move || {
                let began = Instant::now();
                drop(old);
                began.elapsed().as_micros()
            })
        });
        took.add("drop", dropper.join().expect("the old index is dropped"));
        let v = app.vault.as_ref().expect("the vault is open");
        assert!(v.abs(&to).exists() && !v.abs(&from).exists(), "{what}: moved");
        std::mem::swap(&mut from, &mut to);
    }
    println!("{what:<14} notes rewritten {rewritten}, the detached index holds {} KiB", held / 1024);
    took.print(what);
}

// spec: VAULT-072
#[test]
#[ignore = "a measurement: it writes a vault of 10,000 notes and prints times; see the module"]
fn vault_072_measure_the_detached_index_and_the_follow_with_10000_notes() {
    let d = test_dir::TestDir::new("move-measure");
    let g = vault_gen::generate(&d, NOTES, 1, 100).expect("the vault is written");
    let mut app = window_on(&d);
    assert!(app.vault.as_ref().expect("the vault is read").notes.len() >= NOTES);
    // a folder of 200 notes, and one note that many notes link to
    measure(&mut app, "folder", Path::new("Area 00"), Path::new("Moved"));
    let renamed = g.popular.with_file_name("Renamed popular note.md");
    measure(&mut app, "popular note", &g.popular, &renamed);
}
