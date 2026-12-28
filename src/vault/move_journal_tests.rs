//! VAULT-075 (#1429): the journal of a rename or move and the repair at the next start. An interrupted move is made here by writing
//! the journal as the move does and then moving (part of) the files without rewriting a link.

use super::*;
use crate::git::TreeLock;
use crate::vault::move_claims::Claims;
use shale_fsio::fault::{self, Fault, Step};
use std::sync::{Arc, Mutex};
use test_dir::TestDir;

const LINKS: &str = "[[Old]] and [x](sub/Old.md)\n";

struct Setup {
    vault: TestDir,
    base: TestDir,
}

impl Setup {
    fn new(tag: &str, files: &[(&str, &str)]) -> Setup {
        let s = Setup { vault: TestDir::new(&format!("journal-{tag}")), base: TestDir::new(&format!("journal-base-{tag}")) };
        for (rel, text) in files {
            let p = s.abs(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        s
    }

    fn abs(&self, rel: &str) -> PathBuf {
        self.vault.join(rel)
    }

    fn open(&self) -> Vault {
        Vault::open(&self.vault).unwrap()
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.abs(rel)).unwrap()
    }

    fn journals(&self) -> Vec<PathBuf> {
        journals(&self.base, &self.vault)
    }

    /// The journal of the move `from` to `to`, written as the move writes it; nothing is moved.
    fn planned(&self, from: &str, to: &str) -> PathBuf {
        let vault = self.open();
        let formulas = vault.formulas_of_rename(Path::new(from), Path::new(to), true);
        let record = vault.move_record(Path::new(from), Path::new(to), true, &formulas);
        write_record(&self.base, &self.vault, &record).unwrap()
    }

    fn moved(&self, from: &str, to: &str) {
        fs::create_dir_all(self.abs(to).parent().unwrap()).unwrap();
        fs::rename(self.abs(from), self.abs(to)).unwrap();
    }

    fn recover(&self) -> Recovery {
        let tree = TreeLock::for_vault(&self.vault).hold();
        self.open().recover_moves(&tree, &self.base)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<LinkUpdate> {
        let tree = TreeLock::for_vault(&self.vault).hold();
        self.open().rename_journaled(&tree, &self.base, &[], Path::new(from), Path::new(to), true)
    }
}

/// The move `from` to `to` as the job of the window makes it, with the notes `held` in the window's buffers.
fn rename_holding(s: &Setup, from: &str, to: &str, held: &[&str]) -> (Claims, io::Result<LinkUpdate>) {
    let mut v = s.open();
    let claims = Claims::new(Path::new(from), Path::new(to), s.abs(from).is_dir(), held.iter().map(PathBuf::from));
    v.claims = Some(claims.clone());
    let tree = TreeLock::for_vault(&s.vault).hold();
    let done = v.rename_journaled(&tree, &s.base, &[], Path::new(from), Path::new(to), true);
    (claims, done)
}

// spec: VAULT-072
#[test]
fn vault_072_the_job_does_not_write_a_note_the_window_holds_and_the_journal_finishes_it() {
    let s = Setup::new("claim", &[("a.md", LINKS), ("b.md", LINKS), ("sub/Old.md", "old\n")]);
    let (claims, done) = rename_holding(&s, "sub/Old.md", "sub/New.md", &["a.md"]);
    assert_eq!(done.unwrap().changed, [PathBuf::from("b.md")]);
    assert_eq!(s.text("a.md"), LINKS);
    assert!(s.text("b.md").contains("New"));
    assert!(claims.any_left());
    assert_eq!(s.journals(), [claims.journal().unwrap()]);
    // the program ends before the window has saved the note
    assert_eq!(s.recover().rewritten, [PathBuf::from("a.md")]);
    assert_eq!(s.text("a.md"), s.text("b.md"));
    assert!(s.journals().is_empty());
}

// spec: VAULT-072
#[test]
fn vault_072_a_note_that_moves_and_is_held_is_left_at_its_new_path() {
    let linker = "[t](W/T.md)\n";
    let s = Setup::new("claim-folder", &[("W/L.md", linker), ("W/T.md", "t\n")]);
    let before = s.open();
    let (claims, done) = rename_holding(&s, "W", "V", &["W/L.md"]);
    done.unwrap();
    assert_eq!(s.text("V/L.md"), linker);
    let wanted = before.links_of_open_note(&claims, Path::new("W/L.md"), linker);
    assert_eq!(wanted.values().collect::<Vec<_>>(), [Path::new("V/T.md")]);
    assert_eq!(s.open().rewritten_links(Path::new("V/L.md"), linker, &wanted).unwrap(), "[t](V/T.md)\n");
}

// spec: VAULT-072, VAULT-049
#[test]
fn vault_072_the_formula_follow_leaves_a_held_note_and_tells_the_new_name() {
    let s = Setup::new("claim-formula", &[("Old.md", "![[261125_Old formula 1.svg]]\n"), ("a.md", EMBEDS), (SVG, &formula("Old.md"))]);
    let (claims, done) = rename_holding(&s, "Old.md", "New.md", &["a.md"]);
    assert_eq!(done.unwrap().formulas, [PathBuf::from(SVG_NEW)]);
    assert_eq!(s.text("a.md"), EMBEDS);
    assert_eq!(claims.after(Path::new(SVG)), Path::new(SVG_NEW));
    assert_eq!(s.journals().len(), 1);
    s.recover();
    assert_finished(&s);
}

// spec: VAULT-072, VAULT-075
#[test]
fn vault_072_a_move_with_a_failed_write_keeps_the_journal_from_the_window() {
    let s = Setup::new("claim-fail", &[("a.md", LINKS), ("b.md", LINKS), ("sub/Old.md", "old\n")]);
    // the writes: the journal's own, then b.md
    let armed = fault::arm(Step::Write, 1, Fault::NoSpace);
    let (claims, done) = rename_holding(&s, "sub/Old.md", "sub/New.md", &["a.md"]);
    drop(armed);
    done.unwrap();
    assert_eq!(s.text("b.md"), LINKS);
    assert_eq!(claims.journal(), None, "the window must not remove it");
    assert_eq!(s.journals().len(), 1);
}

// spec: VAULT-075
#[test]
fn vault_075_the_journal_is_there_before_the_file_moves_and_gone_after() {
    let s = Setup::new("before", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    let seen = Arc::new(Mutex::new(None));
    let (into, old, base, root) = (seen.clone(), s.abs("sub/Old.md"), s.base.to_path_buf(), s.vault.to_path_buf());
    // the first rename is the journal's own (it is written beside and put in place), the second is the move
    let armed = fault::arm(Step::Rename, 1, Fault::Run(Box::new(move || *into.lock().unwrap() = Some((journals(&base, &root).len(), old.exists())))));
    s.rename("sub/Old.md", "sub/New.md").unwrap();
    drop(armed);
    assert_eq!(*seen.lock().unwrap(), Some((1, true)), "one journal, and the file not moved yet");
    assert!(s.journals().is_empty());
    assert_eq!(s.text("a.md"), "[[New]] and [x](sub/New.md)\n");
}

// spec: VAULT-075
#[test]
fn vault_075_a_journal_that_cannot_be_written_moves_nothing() {
    let s = Setup::new("unwritable", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    let blocked = s.base.join("a-file");
    fs::write(&blocked, "in the way").unwrap();
    let tree = TreeLock::for_vault(&s.vault).hold();
    let done = s.open().rename_journaled(&tree, &blocked, &[], Path::new("sub/Old.md"), Path::new("sub/New.md"), true);
    assert!(done.is_err());
    assert!(s.abs("sub/Old.md").exists() && !s.abs("sub/New.md").exists());
    assert_eq!(s.text("a.md"), LINKS);
}

// spec: VAULT-075
#[test]
fn vault_075_the_next_start_finishes_the_links_of_an_interrupted_rename() {
    let s = Setup::new("finish", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    s.planned("sub/Old.md", "sub/New.md");
    s.moved("sub/Old.md", "sub/New.md");
    let done = s.recover();
    assert_eq!(s.text("a.md"), "[[New]] and [x](sub/New.md)\n");
    assert_eq!(done.rewritten, [PathBuf::from("a.md")]);
    assert_eq!(done.notices, [Notice::Finished(vec!["a.md".into()])]);
    assert!(s.journals().is_empty());
    assert!(s.recover().notices.is_empty());
}

// spec: VAULT-075
#[test]
fn vault_075_a_move_that_never_happened_changes_nothing() {
    let s = Setup::new("never", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    s.planned("sub/Old.md", "sub/New.md");
    let done = s.recover();
    assert!(done.rewritten.is_empty() && done.notices.is_empty());
    assert_eq!(s.text("a.md"), LINKS);
    assert!(s.journals().is_empty());
}

// spec: VAULT-075
#[test]
fn vault_075_two_copies_are_both_kept_and_named() {
    let s = Setup::new("two", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    s.planned("sub/Old.md", "sub/New.md");
    fs::copy(s.abs("sub/Old.md"), s.abs("sub/New.md")).unwrap();
    let done = s.recover();
    assert_eq!(done.notices, [Notice::Two("sub/Old.md".into(), "sub/New.md".into())]);
    assert_eq!((s.text("sub/Old.md"), s.text("sub/New.md")), ("old\n".into(), "old\n".into()));
    assert_eq!(s.text("a.md"), LINKS);
    assert_eq!(s.journals().len(), 1);
}

// spec: VAULT-075
#[test]
fn vault_075_a_folder_moved_in_part_is_named_and_the_moved_files_keep_their_links() {
    let s = Setup::new("split", &[("a.md", "[one](f/one.md) [two](f/two.md)\n"), ("f/one.md", "1\n"), ("f/two.md", "2\n")]);
    s.planned("f", "g");
    s.moved("f/one.md", "g/one.md");
    let done = s.recover();
    assert!(done.notices.contains(&Notice::Split("f".into(), "g".into())), "{:?}", done.notices);
    assert_eq!(s.text("a.md"), "[one](g/one.md) [two](f/two.md)\n");
    assert_eq!((s.text("g/one.md"), s.text("f/two.md")), ("1\n".into(), "2\n".into()));
}

// spec: VAULT-075
#[test]
fn vault_075_a_damaged_newer_or_foreign_journal_is_told_and_nothing_is_touched() {
    let s = Setup::new("bad", &[("a.md", LINKS), ("sub/New.md", "old\n")]);
    let folder = folder_of(&s.base, &s.vault);
    fs::create_dir_all(&folder).unwrap();
    let record = |vault: String, to: &str| {
        let link = Link { was: "a.md".into(), now: to.into(), written: "Old".into(), want: "sub/New.md".into(), before: 0 };
        let r = Record {
            waiting: Vec::new(),
            version: VERSION,
            vault,
            id: None,
            from: "sub/Old.md".into(),
            to: "sub/New.md".into(),
            files: vec![("sub/Old.md".into(), "sub/New.md".into())],
            links: vec![link],
            formulas: Vec::new(),
            addons_folder: false,
        };
        serde_json::to_string(&r).unwrap()
    };
    let own = s.vault.to_string_lossy().into_owned();
    let bad = ["{\"version\":1,".to_string(), "{\"version\":2,\"something\":\"new\"}".to_string(), record("another".into(), "a.md"), record(own.clone(), "../outside.md"), record(own.clone(), ".git/config"), record(own, "")];
    for (i, text) in bad.iter().enumerate() {
        fs::write(folder.join(format!("{}.json", i + 1)), text).unwrap();
    }
    let done = s.recover();
    let file = |n: u32| folder.join(format!("{n}.json"));
    let expected = [Notice::Damaged(file(1)), Notice::Newer(file(2)), Notice::OtherVault(file(3)), Notice::Damaged(file(4)), Notice::Damaged(file(5)), Notice::Damaged(file(6))];
    assert_eq!(done.notices, expected);
    assert!(done.rewritten.is_empty());
    assert_eq!(s.text("a.md"), LINKS);
    for (i, text) in bad.iter().enumerate() {
        assert_eq!(&fs::read_to_string(file(i as u32 + 1)).unwrap(), text);
    }
    // and a new move never writes over one of them
    s.rename("sub/New.md", "sub/Newer.md").unwrap();
    assert_eq!(&fs::read_to_string(file(1)).unwrap(), &bad[0]);
    assert_eq!(s.journals().len(), bad.len());
}

// spec: VAULT-075
#[test]
fn vault_075_in_a_note_that_changed_since_a_link_that_leads_to_a_moved_file_is_left_alone() {
    let text = "![[f.png]]\n";
    for (before, want) in [(0, "![[f.png]]\n"), (hash(text), "![[x/f.png]]\n")] {
        let s = Setup::new("changed", &[("n.md", text), ("f.png", "root"), ("x/f.png", "x"), ("new.md", "")]);
        let link = |written: &str, want: &str| Link { was: "n.md".into(), now: "n.md".into(), written: written.into(), want: want.into(), before };
        let links = vec![link("f.png", "x/f.png"), link("other", "f.png")];
        let vault = s.vault.to_string_lossy().into_owned();
        let record = Record { waiting: Vec::new(), version: VERSION, vault, id: None, from: "old.md".into(), to: "new.md".into(), files: vec![("old.md".into(), "new.md".into())], links, formulas: Vec::new(), addons_folder: false };
        write_record(&s.base, &s.vault, &record).unwrap();
        s.recover();
        assert_eq!(s.text("n.md"), want, "{before}");
    }
}

// spec: VAULT-075
#[test]
fn vault_075_a_link_that_cannot_be_written_keeps_the_journal_for_the_next_start() {
    let s = Setup::new("failed", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    // the journal is the first write, the note is the second
    let armed = fault::arm(Step::Write, 1, Fault::NoSpace);
    s.rename("sub/Old.md", "sub/New.md").unwrap();
    drop(armed);
    assert_eq!(s.text("a.md"), LINKS);
    assert_eq!(s.journals().len(), 1);
    // the disk is still full at the next start: told, and the journal stays
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    let done = s.recover();
    drop(armed);
    assert!(matches!(done.notices.as_slice(), [Notice::Failed(note, _)] if note == Path::new("a.md")), "{:?}", done.notices);
    assert_eq!((s.text("a.md"), s.journals().len()), (LINKS.into(), 1));
    // and the start after that finishes the links
    assert_eq!(s.recover().rewritten, [PathBuf::from("a.md")]);
    assert_eq!(s.text("a.md"), "[[New]] and [x](sub/New.md)\n");
    assert!(s.journals().is_empty());
}

// spec: VAULT-075, EDIT-190
#[test]
fn vault_075_the_next_start_finishes_the_links_of_a_canvas_and_of_drawings() {
    let scene = crate::drawing::Scene::parse(&crate::drawing::SAMPLE_SCENE.replace("\"Idea\"", "\"see [[Old]]\"")).unwrap();
    let canvas = r#"{"nodes":[{"id":"a","type":"file","file":"sub/Old.md","x":0,"y":0,"width":240,"height":70},{"id":"b","type":"text","text":"[[Old]]","x":0,"y":160,"width":240,"height":70}],"edges":[]}"#;
    let (plain, plugin) = (scene.to_json(), crate::drawing::excalidraw_md::new_file(&scene));
    let s = Setup::new("drawings", &[("sub/Old.md", "old\n"), ("c.canvas", canvas), ("p.excalidraw", &plain), ("q.excalidraw.md", &plugin)]);
    s.planned("sub/Old.md", "sub/New.md");
    s.moved("sub/Old.md", "sub/New.md");
    let done = s.recover();
    assert_eq!(done.rewritten, ["c.canvas", "p.excalidraw", "q.excalidraw.md"].map(PathBuf::from), "{:?}", done.notices);
    assert_eq!(s.text("c.canvas"), canvas.replace("sub/Old.md", "sub/New.md").replace("[[Old]]", "[[New]]"));
    for drawing in ["p.excalidraw", "q.excalidraw.md"] {
        let text = s.text(drawing);
        assert!(text.contains("[[New]]") && !text.contains("[[Old]]"), "{drawing}: {text}");
    }
    assert!(s.journals().is_empty());
}

// spec: VAULT-075
#[test]
fn vault_075_a_journal_whose_files_are_not_found_stays() {
    let s = Setup::new("gone", &[("a.md", LINKS), ("sub/Old.md", "old\n")]);
    s.planned("sub/Old.md", "sub/New.md");
    // neither where it was nor where it was to go, as with a folder that is not mounted now
    fs::remove_file(s.abs("sub/Old.md")).unwrap();
    let done = s.recover();
    assert!(done.rewritten.is_empty() && done.notices.is_empty());
    assert_eq!(s.text("a.md"), LINKS);
    assert_eq!(s.journals().len(), 1);
}

const SVG: &str = "z_media/261125_Old formula 1.svg";
const SVG_NEW: &str = "z_media/261125_New formula 1.svg";
/// the two ways a link names the formula: by its name alone and by its path
const EMBEDS: &str = "![[261125_Old formula 1.svg]] ![x](z_media/261125_Old%20formula%201.svg)\n";
const EMBEDS_NEW: &str = "![[261125_New formula 1.svg]] ![x](z_media/261125_New%20formula%201.svg)\n";

fn formula(source: &str) -> String {
    String::from_utf8(crate::math::svg::write("x^2", false, source).unwrap()).unwrap()
}

/// A vault with the note `Old.md`, its formula and `a.md` that embeds it, and the journal of the rename to `New.md`, the note moved.
fn interrupted_formula(tag: &str) -> Setup {
    let s = Setup::new(tag, &[("Old.md", "![[261125_Old formula 1.svg]]\n"), ("a.md", EMBEDS), (SVG, &formula("Old.md"))]);
    s.planned("Old.md", "New.md");
    s.moved("Old.md", "New.md");
    s
}

fn source_in(s: &Setup, svg: &str) -> String {
    crate::math::svg::read(&fs::read(s.abs(svg)).unwrap()).unwrap().source
}

fn assert_finished(s: &Setup) {
    assert!(!s.abs(SVG).exists(), "the old name is gone");
    assert_eq!(source_in(s, SVG_NEW), "New.md");
    assert_eq!(s.text("a.md"), EMBEDS_NEW);
    assert_eq!(s.text("New.md"), "![[261125_New formula 1.svg]]\n");
    assert!(s.journals().is_empty());
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_formula_not_yet_renamed_gets_its_name_links_and_source_at_the_next_start() {
    let s = interrupted_formula("formula-before");
    let done = s.recover();
    assert_finished(&s);
    assert!(done.notices.iter().all(|n| matches!(n, Notice::Finished(_))), "{:?}", done.notices);
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_renamed_formula_gets_its_links_and_source_at_the_next_start() {
    let s = interrupted_formula("formula-renamed");
    s.moved(SVG, SVG_NEW);
    s.recover();
    assert_finished(&s);
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_renamed_formula_whose_links_are_done_gets_its_source_at_the_next_start() {
    let s = interrupted_formula("formula-source");
    s.moved(SVG, SVG_NEW);
    fs::write(s.abs("a.md"), EMBEDS_NEW).unwrap();
    fs::write(s.abs("New.md"), "![[261125_New formula 1.svg]]\n").unwrap();
    s.recover();
    assert_finished(&s);
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_path_link_that_the_move_of_a_folder_rewrote_follows_the_formula() {
    // the formula lies in the folder that moved: the first step left a path to its old name in the new folder
    let s = Setup::new("formula-folder", &[("W/Old.md", "x\n"), ("a.md", "[[W/261125_Old formula 1.svg]]\n"), ("W/261125_Old formula 1.svg", &formula("W/Old.md"))]);
    let journal = Record {
        formulas: vec![Formula { at: "J/261125_Old formula 1.svg".into(), to: "J/261125_New formula 1.svg".into(), old_note: "W/Old.md".into(), new_note: "J/Old.md".into() }],
        ..s.open().move_record(Path::new("W"), Path::new("J"), true, &[])
    };
    write_record(&s.base, &s.vault, &journal).unwrap();
    s.moved("W/Old.md", "J/Old.md");
    s.moved("W/261125_Old formula 1.svg", "J/261125_New formula 1.svg");
    fs::write(s.abs("a.md"), "[[J/261125_Old formula 1.svg]]\n").unwrap();
    s.recover();
    assert_eq!(s.text("a.md"), "[[J/261125_New formula 1.svg]]\n");
    assert_eq!(source_in(&s, "J/261125_New formula 1.svg"), "J/Old.md");
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_formula_under_both_names_is_kept_twice_and_told() {
    let s = interrupted_formula("formula-two");
    fs::copy(s.abs(SVG), s.abs(SVG_NEW)).unwrap();
    let done = s.recover();
    assert!(done.notices.iter().any(|n| matches!(n, Notice::Formula(p, ..) if p == Path::new(SVG))), "{:?}", done.notices);
    assert_eq!((source_in(&s, SVG), source_in(&s, SVG_NEW)), ("Old.md".into(), "Old.md".into()));
    assert_eq!(s.journals().len(), 1);
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_formula_changed_meanwhile_is_left_and_told() {
    let s = interrupted_formula("formula-changed");
    let other = formula("Somewhere else.md");
    fs::write(s.abs(SVG), &other).unwrap();
    let done = s.recover();
    assert!(done.notices.iter().any(|n| matches!(n, Notice::Formula(..))), "{:?}", done.notices);
    assert_eq!(s.text(SVG), other);
    assert!(!s.abs(SVG_NEW).exists());
    assert_eq!(s.journals().len(), 1);
}

/// The rename of `Old.md` to `New.md` with `fault` at the `skip`th hit of `step`; then the next start.
fn formula_rename_with_fault(tag: &str, step: Step, skip: usize, fault: Fault) -> (Setup, Result<LinkUpdate, io::Error>) {
    let s = Setup::new(tag, &[("Old.md", "![[261125_Old formula 1.svg]]\n"), ("a.md", EMBEDS), (SVG, &formula("Old.md"))]);
    let armed = fault::arm(step, skip, fault);
    let done = s.rename("Old.md", "New.md");
    drop(armed);
    (s, done)
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_crash_before_the_formula_is_renamed_is_finished_at_the_next_start() {
    // the renames: the journal's own, the note, then the formula
    let (s, _) = formula_rename_with_fault("formula-crash", Step::Rename, 2, Fault::Crash);
    assert!(s.abs("New.md").exists() && s.abs(SVG).exists(), "the note moved, the formula did not");
    assert_eq!(s.journals().len(), 1);
    s.recover();
    assert_finished(&s);
}

// spec: VAULT-075, VAULT-049
#[test]
fn vault_075_a_source_that_cannot_be_written_keeps_the_journal_for_the_next_start() {
    let s = Setup::new("formula-write", &[("Old.md", "x\n"), (SVG, &formula("Old.md"))]);
    // with no link there is one file to write: the formula
    let armed = fault::arm(Step::Write, 1, Fault::NoSpace);
    let done = s.rename("Old.md", "New.md").unwrap();
    drop(armed);
    assert_eq!(done.formula_failures.len(), 1, "{:?}", done.formula_failures);
    assert_eq!(source_in(&s, SVG_NEW), "Old.md");
    assert_eq!(s.journals().len(), 1);
    s.recover();
    assert_eq!(source_in(&s, SVG_NEW), "New.md");
    assert!(s.journals().is_empty());
}

// spec: VAULT-075
#[cfg(unix)] // a link to a folder needs no right there; Windows asks for one
#[test]
fn vault_075_a_journal_is_found_whatever_spelling_of_the_vaults_path_opened_it() {
    for (tag, through_the_link) in [("link-wrote", true), ("link-reads", false)] {
        let s = Setup::new(tag, &[("a.md", "see [[Old]]\n"), ("Old.md", "1\n")]);
        let link = s.base.join("way-in");
        crate::fsutil::must_link(&s.vault, &link);
        let real = crate::known_vaults::canonical(&s.vault);
        let (writes, reads) = if through_the_link { (&link, &real) } else { (&real, &link) };
        let vault = Vault::open(writes).unwrap();
        let record = vault.move_record(Path::new("Old.md"), Path::new("New.md"), true, &[]);
        write_record(&s.base, writes, &record).unwrap();
        s.moved("Old.md", "New.md");
        let tree = TreeLock::for_vault(reads).hold();
        let done = Vault::open(reads).unwrap().recover_moves(&tree, &s.base);
        assert_eq!(s.text("a.md"), "see [[New]]\n", "{tag}: {:?}", done.notices);
        assert!(s.journals().is_empty(), "{tag}: {:?}", done.notices);
    }
}
