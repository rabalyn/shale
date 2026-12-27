//! The waiting values of address books follow an interrupted move (PPL-067, #1630). The move is stopped with a fault at each of its steps.

use super::*;
use crate::git::TreeLock;
use crate::people::waiting::store::{self, Kind, Record as Value};
use shale_fsio::fault::{self, Fault, Step};
use test_dir::TestDir;

const ANNA: &str = "Book/Anna.md";
const NEW: &str = "Book/Anne.md";
const TEXT: &str = "---\ntype: person\ncity: Kiel\n---\n\n# Anna\n";

struct Setup {
    vault: TestDir,
    base: TestDir,
}

fn books() -> Vec<String> {
    vec!["Book".into(), "Other".into()]
}

impl Setup {
    fn new(tag: &str) -> Setup {
        let s = Setup { vault: TestDir::new(&format!("journal-wait-{tag}")), base: TestDir::new(&format!("journal-wait-base-{tag}")) };
        s.write(ANNA, TEXT);
        fs::create_dir_all(s.abs("Other")).unwrap();
        s.wait(ANNA);
        s
    }

    fn abs(&self, rel: &str) -> PathBuf {
        self.vault.join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        fs::create_dir_all(self.abs(rel).parent().unwrap()).unwrap();
        fs::write(self.abs(rel), text).unwrap();
    }

    /// Does the folder list `rel` under exactly this name? `exists` says yes to `Anna.md` for `anna.md` where letter case is ignored (Windows,
    /// macOS), also when nothing was renamed (DEV-049).
    fn listed(&self, rel: &str) -> bool {
        let at = self.abs(rel);
        let (folder, name) = (at.parent().unwrap(), at.file_name().unwrap());
        fs::read_dir(folder).is_ok_and(|d| d.flatten().any(|e| e.file_name() == name))
    }

    fn open(&self) -> Vault {
        Vault::open(&self.vault).unwrap()
    }

    fn wait(&self, note: &str) -> PathBuf {
        let kind = Kind::Field { value: "Bonn".into(), against: "Kiel".into() };
        let record = Value { note: note.into(), identities: vec![], field: "city".into(), source: "laptop".into(), day: "2026-12-01".into(), kind };
        let tree = TreeLock::for_vault(&self.vault).hold();
        store::add(&tree, &self.vault, &store::book_of(Path::new(note), &books()).unwrap(), &record).unwrap().0
    }

    /// The notes the waiting files name, sorted; a file that cannot be read fails the test.
    fn waiting(&self) -> Vec<PathBuf> {
        let found = store::read_all(&self.vault, &books());
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        let mut notes: Vec<PathBuf> = found.stored.into_iter().map(|s| s.record.note).collect();
        notes.sort();
        notes
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<LinkUpdate> {
        let tree = TreeLock::for_vault(&self.vault).hold();
        self.open().rename_journaled(&tree, &self.base, &books(), Path::new(from), Path::new(to), true)
    }

    fn recover(&self) -> Recovery {
        let tree = TreeLock::for_vault(&self.vault).hold();
        self.open().recover_moves(&tree, &self.base)
    }

    /// The journal of the move as the move writes it; nothing is moved.
    fn planned(&self, from: &str, to: &str) -> PathBuf {
        let vault = self.open();
        let mut record = vault.move_record(Path::new(from), Path::new(to), true, &[]);
        record.waiting = vault.waiting_record(&books(), Path::new(from), Path::new(to));
        assert!(!record.waiting.is_empty());
        write_record(&self.base, &self.vault, &record).unwrap()
    }

    fn moved(&self, from: &str, to: &str) {
        fs::create_dir_all(self.abs(to).parent().unwrap()).unwrap();
        fs::rename(self.abs(from), self.abs(to)).unwrap();
    }

    fn journals(&self) -> Vec<PathBuf> {
        journals(&self.base, &self.vault)
    }
}

/// Stop the move `ANNA` to `to` at every step, then start again twice. Returns how often the next start had to move the value.
fn stop_everywhere(tag: &str, to: &str) -> usize {
    let mut finished_later = 0;
    for step in [Step::Write, Step::Rename] {
        for skip in 0..8 {
            let s = Setup::new(&format!("{tag}-{step:?}-{skip}"));
            let armed = fault::arm(step, skip, Fault::Crash);
            let _ = s.rename(ANNA, to);
            drop(armed);
            let moved = s.listed(to);
            let behind = moved && store::read_all(&s.vault, &books()).stored.iter().any(|w| w.record.note == Path::new(ANNA));
            for turn in 0..2 {
                s.recover();
                let want = PathBuf::from(if moved { to } else { ANNA });
                let found = s.waiting();
                // (between the new file and the removal of the old one, a stop leaves both until the next start)
                assert_eq!(found, vec![want], "{step:?} {skip} {turn}");
            }
            finished_later += usize::from(behind);
        }
    }
    finished_later
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_stop_at_every_step_of_a_rename_leaves_the_value_with_its_note() {
    assert!(stop_everywhere("same", NEW) > 0, "no stop fell between the rename and the waiting file");
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_stop_at_every_step_of_a_move_into_another_book_leaves_one_value() {
    assert!(stop_everywhere("cross", "Other/Anna.md") > 0, "no stop fell between the rename and the waiting file");
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_stop_after_a_change_of_letter_case_leaves_the_value_with_its_note() {
    assert!(stop_everywhere("case", "Book/anna.md") > 0 || cfg!(not(target_os = "linux")));
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_waiting_file_that_cannot_be_written_keeps_the_journal() {
    let s = Setup::new("unwritable");
    s.planned(ANNA, NEW);
    s.moved(ANNA, NEW);
    let armed = fault::arm(Step::Write, 0, Fault::NoSpace);
    let done = s.recover();
    drop(armed);
    assert!(done.notices.iter().any(|n| matches!(n, Notice::Waiting(note, _) if note == Path::new(NEW))), "{:?}", done.notices);
    assert_eq!((s.waiting(), s.journals().len()), (vec![PathBuf::from(ANNA)], 1));
    s.recover();
    assert_eq!((s.waiting(), s.journals().len()), (vec![PathBuf::from(NEW)], 0));
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_waiting_file_that_cannot_be_read_keeps_the_journal() {
    let s = Setup::new("unreadable");
    s.planned(ANNA, NEW);
    s.moved(ANNA, NEW);
    let file = s.vault.join(store::read_all(&s.vault, &books()).stored[0].file.clone());
    let bytes = fs::read(&file).unwrap();
    let kept = |done: Recovery| assert!(done.notices.iter().any(|n| matches!(n, Notice::Waiting(note, _) if note == Path::new(NEW))), "{:?}", done.notices);
    fs::write(&file, b"{").unwrap();
    kept(s.recover());
    assert_eq!(s.journals().len(), 1);
    #[cfg(unix)]
    {
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(s.vault.join("nothing"), &file).unwrap();
        kept(s.recover());
        assert_eq!(s.journals().len(), 1);
        fs::remove_file(&file).unwrap();
    }
    fs::write(&file, &bytes).unwrap();
    s.recover();
    assert_eq!((s.waiting(), s.journals().len()), (vec![PathBuf::from(NEW)], 0));
}

// spec: VAULT-075
#[test]
fn vault_075_a_journal_written_without_waiting_files_is_still_read() {
    let s = Setup::new("old-journal");
    let journal = s.planned(ANNA, NEW);
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    assert!(value.as_object_mut().unwrap().remove("waiting").is_some());
    fs::write(&journal, serde_json::to_vec(&value).unwrap()).unwrap();
    s.moved(ANNA, NEW);
    let done = s.recover();
    assert!(done.notices.is_empty(), "{:?}", done.notices);
    assert_eq!(s.journals().len(), 0);
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_another_note_at_the_old_path_gets_no_value_of_the_moved_one() {
    let s = Setup::new("taken");
    s.planned(ANNA, NEW);
    s.moved(ANNA, NEW);
    s.write(ANNA, "---\ntype: person\n---\n\n# Somebody else\n");
    let later = s.wait(ANNA);
    s.recover();
    assert_eq!(s.waiting(), vec![PathBuf::from(ANNA), PathBuf::from(NEW)]);
    assert_eq!(store::read_all(&s.vault, &books()).stored.iter().find(|w| w.file == later).unwrap().record.note, Path::new(ANNA), "the value of the new note stays");
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_two_copies_of_the_moved_note_keep_the_value_with_the_old_one() {
    let s = Setup::new("copies");
    s.planned(ANNA, NEW);
    s.write(NEW, TEXT);
    s.recover();
    assert_eq!(s.waiting(), vec![PathBuf::from(ANNA)]);
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_the_next_move_takes_along_what_an_interrupted_one_left() {
    let s = Setup::new("chain");
    s.planned(ANNA, NEW);
    s.moved(ANNA, NEW);
    s.rename(NEW, "Book/Anni.md").unwrap();
    assert_eq!(s.waiting(), vec![PathBuf::from("Book/Anni.md")]);
    s.recover();
    assert_eq!(s.waiting(), vec![PathBuf::from("Book/Anni.md")]);
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_folder_takes_the_value_of_a_missing_note_along() {
    let s = Setup::new("folder");
    s.write("Book/sub/Here.md", "here\n");
    s.wait("Book/sub/Gone.md");
    s.planned("Book/sub", "Book/moved");
    s.moved("Book/sub", "Book/moved");
    s.recover();
    assert_eq!(s.waiting(), vec![PathBuf::from(ANNA), PathBuf::from("Book/moved/Gone.md")]);
}

// spec: VAULT-075, SEC-047
#[test]
fn vault_075_a_journal_that_names_no_waiting_file_as_one_is_left_alone() {
    let s = Setup::new("hostile");
    let journal = s.planned(ANNA, NEW);
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    value["waiting"][0]["to_file"] = "Book/Anna.md".into();
    fs::write(&journal, serde_json::to_vec(&value).unwrap()).unwrap();
    s.moved(ANNA, NEW);
    let done = s.recover();
    assert!(done.notices.iter().any(|n| matches!(n, Notice::Damaged(_))), "{:?}", done.notices);
    assert_eq!(s.waiting(), vec![PathBuf::from(ANNA)]);
}

// spec: PPL-067, VAULT-075
#[test]
fn ppl_067_a_waiting_file_that_names_another_note_by_now_is_left() {
    let s = Setup::new("renamed-since");
    s.planned(ANNA, NEW);
    s.moved(ANNA, NEW);
    let file = store::read_all(&s.vault, &books()).stored[0].file.clone();
    let text = fs::read_to_string(s.vault.join(&file)).unwrap().replace("Anna.md", "Ben.md");
    fs::write(s.vault.join(&file), text).unwrap();
    s.recover();
    assert_eq!(s.waiting(), vec![PathBuf::from("Book/Ben.md")]);
}
