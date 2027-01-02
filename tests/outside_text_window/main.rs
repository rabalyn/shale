//! Text that another program writes into an open note is still somewhere after the person undoes it and types on, in the window of the
//! finished program (DATA-047, DEV-254, #1875). A window of the file history is a normal one, so the other program's write is the test's
//! own, made when Shale's save is on disk, and the script waits for the text to show.
#![cfg(target_os = "linux")]

mod harness;

use harness::{window, write_whole, Case, Window};
use std::path::{Path, PathBuf};

const NOTE: &str = "---\ncreated: 2026-01-02T03:04:05+00:00\nmodified: 2026-01-02T03:04:05+00:00\n---\n# Alpha\n\nFirst line.\n";
const THEIRS: &[u8] = b"---\ncreated: 2026-01-02T03:04:05+00:00\nmodified: 2026-01-02T03:04:05+00:00\n---\n# Alpha\n\nOUTSIDETEXT written elsewhere.\n";
const HISTORY_OFF: &str = "version = 4\n\n[history]\nenabled = false\n\n[updates]\nrelease_notes = false\n";

/// The undo history of `Alpha.md`, as a path in the vault (EDIT-022: named by a hash of the note's path).
const UNDO_FILE: &str = ".shale/undo/db06b87149efd716.json";
/// The steps after the other program's text is on screen: it is undone, and the person types on.
const UNDO_AND_TYPE: &str = "key:ctrl+z|expect-file:Alpha.md~Mine.|focus-end|text:Typed.|expect-file:Alpha.md~Typed.|key:ctrl+q";

fn case(tag: &str) -> Case {
    let case = Case::new(tag);
    std::fs::write(case.vault().join("Alpha.md"), NOTE).expect("a note");
    std::fs::write(case.vault().join("Beta.md"), b"Beta\n").expect("a note");
    case
}

fn history_off(case: &Case) {
    std::fs::create_dir_all(case.path("config/shale")).expect("the settings folder");
    std::fs::write(case.path("config/shale/config.toml"), HISTORY_OFF).expect("the settings");
}

fn git(case: &Case, args: &[&str]) {
    let status = case.command("git").arg("-C").arg(case.vault()).args(args).status().expect("git");
    assert!(status.success(), "git {args:?}");
}

/// A window in which the person types and another program writes while it is open. `before` is what the script does before the note is
/// there. The other program waits until the undo history file holds what was typed, which is written well after the save is done and
/// known to the index; with `in_history` it waits for the file history too, so that no later snapshot of Shale's takes the other program's
/// text on its own. The window goes on with `after` once it shows that text.
fn other_program_writes(case: &Case, in_history: bool, before: &str, after: &str) -> Window {
    let note = case.vault().join("Alpha.md");
    let mut run = window(case, "Alpha.md", &format!("{before}waitfor:@Tab 1|focus-end|text:Mine.|waitfor:@OUTSIDETEXT|{after}"));
    run.until("the undo history of what was typed", || undo_holds(case, "Mine."));
    if in_history {
        run.until("the version of what was typed", || head_holds(case, "Mine."));
    }
    write_whole(&note, THEIRS);
    run
}

/// [`other_program_writes`] in a window that the script closes.
fn outside_while_open(case: &Case, in_history: bool, before: &str, after: &str) {
    other_program_writes(case, in_history, before, after).ends();
}

/// The person leaves Shale while it shows the other program's text and has saved nothing over it: by `ctrl+q`, or `killed`. A redo with
/// nothing to redo is what makes the undo history end with that text, so that the next start cannot tell it from the file.
fn left_with_outside_text(case: &Case, in_history: bool, before: &str, killed: bool) {
    let end = if killed { "wait:100" } else { "key:ctrl+q" };
    let mut run = other_program_writes(case, in_history, before, &format!("key:ctrl+y|expect-file:{UNDO_FILE}~OUTSIDETEXT|{end}"));
    if killed {
        run.until("the undo history of the other program's text", || undo_holds(case, "OUTSIDETEXT"));
        drop(run);
    } else {
        run.ends();
    }
}

/// The next start: undo takes the other program's text out, and the person types on.
fn started_again_and_undone(case: &Case) {
    window(case, "Alpha.md", &format!("waitfor:@OUTSIDETEXT|focus-end|{UNDO_AND_TYPE}")).ends();
}

/// Whether the undo history file of `Alpha.md` holds `text`.
fn undo_holds(case: &Case, text: &str) -> bool {
    std::fs::read_to_string(case.vault().join(UNDO_FILE)).is_ok_and(|t| t.contains(text))
}

/// The git folders Shale could have kept a version in: the histories outside the vault, and the vault's own.
fn repositories(case: &Case) -> Vec<PathBuf> {
    let outside = std::fs::read_dir(case.path("data/shale/history")).into_iter().flatten().flatten().map(|e| e.path());
    outside.chain([case.vault().join(".git")]).filter(|g| g.join("HEAD").is_file()).collect()
}

/// Whether the newest version of Alpha.md in a history holds `text`.
fn head_holds(case: &Case, text: &str) -> bool {
    repositories(case).iter().any(|repo| {
        let shown = case.command("git").arg("--git-dir").arg(repo).args(["cat-file", "blob", "HEAD:Alpha.md"]).output().expect("git").stdout;
        String::from_utf8_lossy(&shown).contains(text)
    })
}

/// Whether a file of a history holds exactly these bytes.
fn in_history(case: &Case, bytes: &[u8]) -> bool {
    repositories(case).iter().any(|repo| {
        let git = |args: &[&str]| case.command("git").arg("--git-dir").arg(repo).args(args).output().expect("git").stdout;
        let objects = String::from_utf8(git(&["cat-file", "--batch-all-objects", "--batch-check"])).expect("the objects");
        objects.lines().filter(|l| l.contains(" blob ")).any(|l| git(&["cat-file", "blob", l.split(' ').next().expect("an id")]) == bytes)
    })
}

/// The files of the vault folder `rel` and below that hold exactly these bytes.
fn holding(case: &Case, rel: &str, bytes: &[u8]) -> Vec<PathBuf> {
    fn walk(folder: &Path, bytes: &[u8], found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.path() {
                p if p.is_dir() => walk(&p, bytes, found),
                p => found.extend(std::fs::read(&p).is_ok_and(|b| b == bytes).then_some(p)),
            }
        }
    }
    let mut found = Vec::new();
    walk(&case.vault().join(rel), bytes, &mut found);
    found
}

// spec: DATA-047
// the break: src/app/history.rs, keep_outside_of_note: remove `self.keep_outside_in_history(tree, rel);` (the version goes to the trash, the
// history never holds it); src/app/rescan.rs, apply_outcome: remove `v.outside.taken(&rel, was, doc.base);` (it is nowhere)
#[test]
fn data_047_undone_outside_text_is_in_the_file_history() {
    let case = case("outside-history");
    outside_while_open(&case, true, "", UNDO_AND_TYPE);
    // the history has it, so one copy is enough
    assert!(holding(&case, ".trash", THEIRS).is_empty());
    assert!(in_history(&case, THEIRS));
}

// spec: DATA-047
// the break: src/vault.rs, save_checked_as: remove `self.keep_outside(tree, rel, disk.as_deref(), &bytes)?;` (it is nowhere)
#[test]
fn data_047_undone_outside_text_is_in_the_trash_when_the_history_is_off() {
    let case = case("outside-off");
    history_off(&case);
    outside_while_open(&case, false, "", UNDO_AND_TYPE);
    assert_eq!(holding(&case, ".trash", THEIRS).len(), 1);
}

// spec: DATA-047
// the break: src/app/rescan.rs, apply_outcome: remove `v.outside.taken(&rel, was, doc.base);` (it is nowhere)
#[test]
fn data_047_undone_outside_text_is_kept_in_a_vault_with_its_own_repository() {
    let case = case("outside-repo");
    git(&case, &["init", "--quiet"]);
    outside_while_open(&case, true, "waitfor:@Use git sync|click:@Use git sync|", UNDO_AND_TYPE);
    // both are right (DATA-047): the history takes it, but a repository that is busy, or a check that leaves the note out of it (SYNC-246),
    // sends it to the trash instead
    assert!(in_history(&case, THEIRS) || holding(&case, ".trash", THEIRS).len() == 1);
}

// "Don't sync" (SYNC-032, CFG-066: no git runs in the repository) with the history switched off: the trash is all that is left.
// spec: DATA-047
// the break: src/vault.rs, save_checked_as: remove `self.keep_outside(tree, rel, disk.as_deref(), &bytes)?;` (it is nowhere)
#[test]
fn data_047_undone_outside_text_is_in_the_trash_of_a_repository_that_shale_is_told_not_to_use() {
    let case = case("outside-unused-repo");
    git(&case, &["init", "--quiet"]);
    history_off(&case);
    outside_while_open(&case, false, "waitfor:@Don't sync|click:@Don't sync|", UNDO_AND_TYPE);
    assert_eq!(holding(&case, ".trash", THEIRS).len(), 1);
}

// The history is off, so that only what the undo history says about the file (EDIT-022) can tell that Shale did not write it.
// spec: DATA-047
// the break: src/undo/disk.rs, read: remove `h.started_from = h.known.as_deref().map(|k| (crate::vault::Stamp::of(k), unkept));` (it is nowhere)
#[test]
fn data_047_text_written_while_shale_was_closed_is_kept_when_it_is_undone() {
    let case = case("outside-closed");
    history_off(&case);
    window(&case, "Alpha.md", &format!("waitfor:@Tab 1|focus-end|text:Mine.|expect-file:Alpha.md~Mine.|expect-file:{UNDO_FILE}~Mine.|key:ctrl+q")).ends();
    write_whole(&case.vault().join("Alpha.md"), THEIRS);
    window(&case, "Alpha.md", &format!("waitfor:@OUTSIDETEXT|focus-end|{UNDO_AND_TYPE}")).ends();
    assert_eq!(holding(&case, ".trash", THEIRS).len(), 1);
}

// spec: DATA-047
// the break: src/app/history.rs, keep_outside_of_note: remove `self.keep_outside_in_history(tree, rel);` (the version of the save that
// undid it goes to the trash, the history never holds it)
#[test]
fn data_047_outside_text_undone_before_a_restart_is_in_the_file_history() {
    let case = case("outside-restart");
    outside_while_open(&case, true, "", "key:ctrl+z|expect-file:Alpha.md~Mine.|key:ctrl+q");
    window(&case, "Alpha.md", "waitfor:@Tab 1|focus-end|text:Typed.|expect-file:Alpha.md~Typed.|key:ctrl+q").ends();
    assert!(in_history(&case, THEIRS));
}

// spec: DATA-047
// the break: src/vault.rs, keep_outside: replace the write of the conflict copy and what follows by `return Ok(());` (it is nowhere)
#[test]
fn data_047_outside_text_that_the_trash_cannot_take_becomes_a_conflict_copy() {
    let case = case("outside-no-trash");
    history_off(&case);
    std::fs::write(case.vault().join(".trash"), b"a file, so no folder can be made here").expect("the file");
    outside_while_open(&case, false, "", "key:ctrl+z|expect-file:Alpha.md~Mine.|focus-end|text:Typed.|expect-file:Alpha.md~Typed.|key:ctrl+q");
    let copies = holding(&case, "", THEIRS);
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(copies[0].to_string_lossy().contains("(conflict"), "{copies:?}");
}

// spec: DATA-047
// the break: src/undo/disk.rs, read: replace `f.outside.unwrap_or(!h.is_empty())` by `false` (the mark does not survive the restart, and the
// file is the text the history ends with)
#[test]
fn data_047_outside_text_shown_before_a_restart_is_in_the_file_history() {
    let case = case("outside-left");
    left_with_outside_text(&case, true, "", false);
    assert!(!in_history(&case, THEIRS), "nothing was saved over it yet");
    started_again_and_undone(&case);
    assert!(in_history(&case, THEIRS));
}

// spec: DATA-047
// the break: src/undo.rs, Histories::flush: replace `self.outside.is_marked(rel) || h.start_unkept()` by `false` (the file of the history
// does not say that the version is not kept)
#[test]
fn data_047_outside_text_shown_before_shale_is_killed_is_in_the_trash_when_the_history_is_off() {
    let case = case("outside-killed");
    history_off(&case);
    left_with_outside_text(&case, false, "", true);
    started_again_and_undone(&case);
    assert_eq!(holding(&case, ".trash", THEIRS).len(), 1);
}

// spec: DATA-047
// the break: src/app.rs, finish_open_vault: remove `self.undo.set_outside(v.outside.clone());` (the histories never hear of a mark)
#[test]
fn data_047_outside_text_shown_before_a_restart_is_in_the_trash_of_a_repository_that_shale_is_told_not_to_use() {
    let case = case("outside-left-own-repo");
    git(&case, &["init", "-q"]);
    history_off(&case);
    left_with_outside_text(&case, false, "waitfor:@Don't sync|click:@Don't sync|", false);
    started_again_and_undone(&case);
    assert_eq!(holding(&case, ".trash", THEIRS).len(), 1);
}
