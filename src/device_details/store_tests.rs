//! Tests of the store over a disk in memory that can fail and be changed from outside.

use super::store::*;
use super::tests::{at, change, device, got, id, text};
use super::*;
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, ErrorKind};
use std::time::{Duration, SystemTime};

#[derive(Default)]
struct Mem {
    /// name → content, time, plain
    files: BTreeMap<File2, (Vec<u8>, u64, bool)>,
    trash: Vec<(String, Vec<u8>)>,
    reads: Cell<usize>,
    clock: u64,
    /// the next writing call of this name fails: `create`, `replace`, `keep`, `trash`
    full: Option<&'static str>,
    /// what another program does, each before one `replace` or `create`
    outside: VecDeque<Act>,
}

/// What another program does.
type Act = Box<dyn FnOnce(&mut Mem)>;

/// The key of a file in memory: its folder and name.
type File2 = (bool, String);

fn key(file: &File) -> File2 {
    (matches!(file, File::Fields | File::FieldsCopy(_)), file.name())
}

impl Mem {
    fn put(&mut self, file: &File, bytes: &str) {
        self.clock += 1;
        self.files.insert(key(file), (bytes.as_bytes().to_vec(), self.clock, true));
    }

    fn text(&self, file: &File) -> Option<String> {
        self.files.get(&key(file)).map(|(b, ..)| String::from_utf8_lossy(b).into_owned())
    }

    fn writes(&mut self, op: &'static str) -> io::Result<()> {
        if self.full == Some(op) {
            self.full = None;
            return Err(ErrorKind::StorageFull.into());
        }
        Ok(())
    }

    fn others(&mut self) {
        if let Some(other) = self.outside.pop_front() {
            other(self);
        }
    }
}

impl Disk for Mem {
    fn list(&self) -> io::Result<Vec<Entry>> {
        let entry = |((state, name), (bytes, time, plain)): (&File2, &(Vec<u8>, u64, bool))| {
            let file = if *state { File::of_state_name(name) } else { File::of_device_name(name) }?;
            Some(Entry { file, len: bytes.len() as u64, modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(*time)), plain: *plain })
        };
        Ok(self.files.iter().filter_map(entry).collect())
    }

    fn read(&self, file: &File, max: u64) -> io::Result<Option<Vec<u8>>> {
        self.reads.set(self.reads.get() + 1);
        match self.files.get(&key(file)) {
            Some((_, _, false)) => Err(ErrorKind::InvalidInput.into()),
            found => Ok(found.map(|(b, ..)| b.iter().take(max as usize + 1).copied().collect())),
        }
    }

    fn create(&mut self, file: &File, new: &[u8]) -> io::Result<Wrote> {
        self.others();
        self.writes("create")?;
        if self.files.contains_key(&key(file)) {
            return Ok(Wrote::Changed);
        }
        self.put(file, std::str::from_utf8(new).unwrap());
        Ok(Wrote::Done)
    }

    fn replace(&mut self, file: &File, read: &[u8], new: &[u8]) -> io::Result<Wrote> {
        self.others();
        self.writes("replace")?;
        match self.files.get(&key(file)) {
            None => Err(ErrorKind::NotFound.into()),
            Some((now, ..)) if now != read => Ok(Wrote::Changed),
            Some(_) => {
                self.put(file, std::str::from_utf8(new).unwrap());
                Ok(Wrote::Done)
            }
        }
    }

    fn keep(&mut self, file: &File, bytes: &[u8]) -> io::Result<()> {
        self.writes("keep")?;
        self.trash.push((file.name(), bytes.to_vec()));
        Ok(())
    }

    fn trash(&mut self, file: &File, read: &[u8]) -> io::Result<Wrote> {
        self.writes("trash")?;
        match self.files.get(&key(file)) {
            None => Err(ErrorKind::NotFound.into()),
            Some((now, ..)) if now != read => Ok(Wrote::Changed),
            Some(_) => {
                let (bytes, ..) = self.files.remove(&key(file)).unwrap();
                self.trash.push((file.name(), bytes));
                Ok(Wrote::Done)
            }
        }
    }
}

const A: &str = "format = 1\nname = \"A\"\n";

fn main_file() -> File {
    File::Device(id(1))
}

fn copy_file() -> File {
    File::Copy(id(1), format!("{} (conflict 2026-12-30 1200).toml", id(1).as_hex()))
}

fn mem(content: &str) -> Mem {
    let mut m = Mem::default();
    m.put(&main_file(), content);
    m
}

fn rename(to: &str) -> Vec<Change> {
    vec![change(at("name"), text("A"), text(to))]
}

// spec: SHAPE-084
#[test]
fn shape_084_a_save_without_a_change_writes_nothing() {
    let hand = "# mine\nname   =   'A'\n";
    let mut m = mem(hand);
    let loaded = write(&mut m, &id(1), &rename("A")).unwrap();
    assert_eq!(loaded.bytes, hand.as_bytes());
    assert_eq!(m.text(&main_file()).as_deref(), Some(hand));
    assert!(m.trash.is_empty());
}

// spec: SHAPE-084
#[test]
fn shape_084_comments_are_kept_in_the_trash_before_a_file_is_rewritten() {
    let hand = "# mine\nname = 'A'\n";
    let mut m = mem(hand);
    write(&mut m, &id(1), &rename("B")).unwrap();
    assert_eq!(m.text(&main_file()).as_deref(), Some("format = 1\nname = \"B\"\n"));
    assert_eq!(m.trash, vec![(main_file().name(), hand.as_bytes().to_vec())]);
    // a file in Shale's own form keeps nothing
    write(&mut m, &id(1), &[change(at("name"), text("B"), text("C"))]).unwrap();
    assert_eq!(m.trash.len(), 1);
    // the old text cannot be kept: nothing is written
    let mut m = mem(hand);
    m.full = Some("keep");
    assert!(matches!(write(&mut m, &id(1), &rename("B")), Err(Refusal::Io(ErrorKind::StorageFull))));
    assert_eq!(m.text(&main_file()).as_deref(), Some(hand));
}

// spec: SHAPE-084
#[test]
fn shape_084_a_failed_write_leaves_the_file_as_it_was() {
    let mut m = mem(A);
    m.full = Some("replace");
    assert!(matches!(write(&mut m, &id(1), &rename("B")), Err(Refusal::Io(ErrorKind::StorageFull))));
    assert_eq!(m.text(&main_file()).as_deref(), Some(A));
    let mut m = Mem { full: Some("create"), ..Mem::default() };
    assert!(matches!(create(&mut m, &id(1), &device(A)), Err(Refusal::Io(ErrorKind::StorageFull))));
    assert!(m.files.is_empty());
    let mut m = mem(A);
    let seen = load(&m, &id(1)).unwrap().unwrap();
    m.full = Some("trash");
    assert!(matches!(remove(&mut m, &id(1), &seen), Err(Refusal::Io(ErrorKind::StorageFull))));
    assert_eq!(m.text(&main_file()).as_deref(), Some(A));
}

// spec: SHAPE-084
#[test]
fn shape_084_an_outside_change_is_read_again_and_never_overwritten() {
    // another field changed: both stay
    let mut m = mem(A);
    m.outside.push_back(Box::new(|m| m.put(&main_file(), "format = 1\nname = \"A\"\nrole = \"theirs\"\n")));
    let loaded = write(&mut m, &id(1), &rename("B")).unwrap();
    assert_eq!((got(&loaded.device, &at("name")), got(&loaded.device, &at("role"))), ("B".to_string(), "theirs".to_string()));
    assert_eq!(m.text(&main_file()).unwrap().as_bytes(), loaded.bytes);
    // the same field changed: nothing of ours is written
    let mut m = mem(A);
    m.outside.push_back(Box::new(|m| m.put(&main_file(), "format = 1\nname = \"T\"\n")));
    let Err(Refusal::Changed(conflicts)) = write(&mut m, &id(1), &rename("B")) else { panic!("a conflict") };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(m.text(&main_file()).as_deref(), Some("format = 1\nname = \"T\"\n"));
    // a file that changes every time: given up, theirs stays
    let mut m = mem(A);
    for n in 0..4 {
        m.outside.push_back(Box::new(move |m| m.put(&main_file(), &format!("format = 1\nname = \"A\"\nrole = \"{n}\"\n"))));
    }
    assert!(matches!(write(&mut m, &id(1), &rename("B")), Err(Refusal::Busy)));
    assert!(m.text(&main_file()).unwrap().contains("role = \"2\""));
}

// spec: SHAPE-084
#[test]
fn shape_084_a_deleted_file_is_not_made_again() {
    let mut m = mem(A);
    m.outside.push_back(Box::new(|m| {
        m.files.clear();
    }));
    assert!(matches!(write(&mut m, &id(1), &rename("B")), Err(Refusal::Gone)));
    assert!(m.files.is_empty());
    assert!(matches!(write(&mut m, &id(1), &rename("B")), Err(Refusal::Gone)));
    assert!(load(&m, &id(1)).unwrap().is_none());
}

// spec: SHAPE-084
#[test]
fn shape_084_a_broken_newer_or_linked_file_is_never_written() {
    for content in ["name = ", "format = 9\nname = \"A\"\n"] {
        let mut m = mem(content);
        assert!(matches!(write(&mut m, &id(1), &rename("B")), Err(Refusal::Broken(Broken::Syntax { .. } | Broken::Newer { .. }))), "{content}");
        assert!(matches!(create(&mut m, &id(1), &device(A)), Err(Refusal::Exists)));
        assert_eq!(m.text(&main_file()).as_deref(), Some(content));
        assert!(m.trash.is_empty());
    }
    let mut m = mem(A);
    m.files.get_mut(&key(&main_file())).unwrap().2 = false;
    let index = scan(&m, None).unwrap();
    assert_eq!(index.rows[0].state.as_ref().err(), Some(&Broken::NotAFile));
    assert_eq!(m.reads.get(), 0, "a link is not opened");
    assert!(write(&mut m, &id(1), &rename("B")).is_err());
    assert_eq!(m.text(&main_file()).as_deref(), Some(A));
}

// spec: SHAPE-081, SHAPE-084
#[test]
fn shape_084_a_new_file_never_replaces_one_and_the_vault_has_a_limit() {
    let mut m = Mem::default();
    create(&mut m, &id(1), &device(A)).unwrap();
    create(&mut m, &id(1), &device(A)).unwrap();
    assert!(matches!(create(&mut m, &id(1), &device("name = \"B\"\n")), Err(Refusal::Exists)));
    assert_eq!(m.text(&main_file()).as_deref(), Some(A));
    for n in 0..MAX_DEVICES {
        m.files.insert((false, format!("{:032x}.toml", n + 1000)), (A.as_bytes().to_vec(), 1, true));
    }
    assert!(matches!(create(&mut m, &id(2), &device(A)), Err(Refusal::Full)));
    create(&mut m, &id(1), &device(A)).unwrap();
    let index = scan(&m, None).unwrap();
    assert_eq!((index.rows.len(), index.left_out), (MAX_DEVICES, 1));
}

// spec: SHAPE-084
#[test]
fn shape_092_details_are_deleted_only_as_they_were_seen() {
    let mut m = mem(A);
    let seen = load(&m, &id(1)).unwrap().unwrap();
    m.put(&main_file(), "format = 1\nname = \"T\"\n");
    assert!(matches!(remove(&mut m, &id(1), &seen), Err(Refusal::Changed(_))));
    assert!(m.text(&main_file()).is_some());
    let seen = load(&m, &id(1)).unwrap().unwrap();
    remove(&mut m, &id(1), &seen).unwrap();
    assert_eq!(m.trash, vec![(main_file().name(), seen.bytes.clone())]);
    assert!(matches!(remove(&mut m, &id(1), &seen), Err(Refusal::Gone)));
}

// spec: SHAPE-082, SHAPE-084
#[test]
fn shape_082_other_files_of_an_id_are_versions_and_no_devices() {
    let name = id(1).as_hex();
    for copy in [format!("{name} (conflict 2026-12-30 1200).toml"), format!("{name}.sync-conflict-20261230.toml"), format!("{name}-PC.toml")] {
        assert_eq!(File::of_device_name(&copy), Some(File::Copy(id(1), copy.clone())), "{copy}");
    }
    for other in [format!(".{name}.toml"), format!("{name}.txt"), "notes.toml".to_string(), format!("x {name}.toml")] {
        assert_eq!(File::of_device_name(&other), None, "{other}");
    }
    assert_eq!(File::of_state_name("device-fields.toml"), Some(File::Fields));
    assert!(matches!(File::of_state_name("device-fields (1).toml"), Some(File::FieldsCopy(_))));
    assert_eq!(File::of_state_name("state.json"), None);
    let mut m = mem(A);
    m.put(&copy_file(), "name = \"B\"\n");
    m.put(&File::Copy(id(2), format!("{}-old.toml", id(2).as_hex())), "name = \"C\"\n");
    let index = scan(&m, None).unwrap();
    assert_eq!(index.rows.iter().map(|r| (r.id, r.main, r.copies.len())).collect::<Vec<_>>(), vec![(id(1), true, 1), (id(2), false, 1)]);
    assert_eq!(got(index.rows[1].state.as_ref().unwrap(), &at("name")), "C");
    for n in 0..MAX_COPIES + 2 {
        m.put(&File::Copy(id(1), format!("{name} {n}.toml")), "");
    }
    let index = scan(&m, None).unwrap();
    assert_eq!((index.rows[0].copies.len(), index.left_out), (MAX_COPIES, 3));
}

/// What `versions` gave, as `settle` takes it.
fn seen(m: &Mem) -> Vec<(File, Vec<u8>)> {
    versions(m, &id(1)).unwrap().into_iter().map(|(f, l)| (f, l.unwrap().bytes)).collect()
}

// spec: SHAPE-082
#[test]
fn shape_082_settling_writes_the_picks_first_and_trashes_only_what_was_seen() {
    let two = || {
        let mut m = mem(A);
        m.put(&copy_file(), "name = \"B\"\n");
        m
    };
    let mut m = two();
    assert_eq!(seen(&m).iter().map(|(f, _)| f.clone()).collect::<Vec<_>>(), vec![main_file(), copy_file()]);
    let before = seen(&m);
    let picked = settle(&mut m, &id(1), &rename("B"), &before).unwrap();
    assert_eq!(got(&picked.device, &at("name")), "B");
    assert_eq!(m.trash, vec![(copy_file().name(), b"name = \"B\"\n".to_vec())]);
    assert!(m.text(&copy_file()).is_none());
    // the picks cannot be written: both versions stay
    let mut m = two();
    let before = seen(&m);
    m.full = Some("replace");
    assert!(settle(&mut m, &id(1), &rename("B"), &before).is_err());
    assert!(m.text(&copy_file()).is_some() && m.text(&main_file()).as_deref() == Some(A));
    // a copy that changed since stays
    let mut m = two();
    let before = seen(&m);
    m.put(&copy_file(), "name = \"new\"\n");
    assert!(matches!(settle(&mut m, &id(1), &[], &before), Err(Refusal::Changed(_))));
    assert_eq!(m.text(&copy_file()).as_deref(), Some("name = \"new\"\n"));
}

// spec: SHAPE-082
#[test]
fn shape_082_settling_takes_an_entry_of_the_other_version_as_it_is() {
    let (one, other) = ("tags = [\"a\"]\n", "tags = [\"two\\nlines\"]\n");
    let later = File::Copy(id(1), format!("{} (conflict 2026-12-30 1300).toml", id(1).as_hex()));
    let tags = |toml: &str| device(toml).get(&at("tags"));
    // with the device's own file, and with two copies alone
    for first in [main_file(), copy_file()] {
        let mut m = Mem::default();
        m.put(&first, one);
        m.put(&later, other);
        let before = seen(&m);
        let settled = settle(&mut m, &id(1), &[change(at("tags"), tags(one), tags(other))], &before).unwrap();
        assert_eq!(got(&settled.device, &at("tags")), "two\nlines", "{}", first.name());
    }
}

// spec: SHAPE-082
#[test]
fn shape_082_a_copy_without_its_file_makes_the_file_first() {
    let mut m = Mem::default();
    m.put(&copy_file(), "name = \"A\"\n");
    let before = seen(&m);
    let mut failing = Mem::default();
    failing.put(&copy_file(), "name = \"A\"\n");
    failing.full = Some("create");
    assert!(settle(&mut failing, &id(1), &[], &before).is_err());
    assert!(failing.text(&copy_file()).is_some());
    let made = settle(&mut m, &id(1), &rename("B"), &before).unwrap();
    assert_eq!(got(&made.device, &at("name")), "B");
    assert!(m.text(&copy_file()).is_none() && m.trash.len() == 1);
}

// spec: SHAPE-084
#[test]
fn shape_084_a_scan_reads_only_what_changed_and_the_stamp_says_that_it_did() {
    let mut m = mem(A);
    m.put(&File::Device(id(2)), A);
    let first = scan(&m, None).unwrap();
    assert_eq!(m.reads.get(), 2);
    let again = scan(&m, Some(&first)).unwrap();
    assert_eq!((m.reads.get(), again.stamp, stamp(&m).unwrap()), (2, first.stamp, first.stamp));
    m.put(&main_file(), "name = \"Z\"\n");
    assert_ne!(stamp(&m).unwrap(), first.stamp);
    let changed = scan(&m, Some(&again)).unwrap();
    assert_eq!(m.reads.get(), 3);
    assert_eq!(got(changed.rows[0].state.as_ref().unwrap(), &at("name")), "Z");
    m.put(&File::Device(id(3)), &"#".repeat(MAX_FILE_BYTES + 1));
    let big = scan(&m, Some(&changed)).unwrap();
    assert_eq!(big.rows[2].state.as_ref().err(), Some(&Broken::TooBig));
    assert_eq!(m.reads.get(), 3, "a file over the limit is not opened");
}

fn own(id: &str) -> OwnField {
    OwnField { id: id.to_string(), label: id.to_string(), sort: Sort::Choice, choices: vec!["x".to_string()], unique: false }
}

const HAND_FIELDS: &str = "# mine\nformat = 1\nextra = 1\n[[field]]\nid = \"a\"\nlabel = \"a\"\nkind = \"choice\"\nchoices = [\"x\"]\nhint = \"h\"\n[[field]]\nid = \"later\"\nlabel = \"l\"\nkind = \"colour\"\n";

// spec: SHAPE-086
#[test]
fn shape_086_saving_the_own_fields_keeps_what_shale_does_not_know() {
    let mut m = Mem::default();
    assert_eq!(load_fields(&m).unwrap(), (Vec::new(), None));
    save_fields(&mut m, None, &[]).unwrap();
    assert!(m.files.is_empty());
    save_fields(&mut m, None, &[own("a")]).unwrap();
    assert_eq!(m.text(&File::Fields).unwrap(), "format = 1\n[[field]]\nid = \"a\"\nlabel = \"a\"\nkind = \"choice\"\nchoices = [\n  \"x\",\n]\nunique = false\n");
    m.put(&File::Fields, HAND_FIELDS);
    let (fields, read) = load_fields(&m).unwrap();
    assert_eq!(fields, vec![own("a")]);
    save_fields(&mut m, read.as_deref(), &fields).unwrap();
    assert_eq!(m.text(&File::Fields).as_deref(), Some(HAND_FIELDS), "no change, no write");
    save_fields(&mut m, read.as_deref(), &[own("b"), own("a")]).unwrap();
    let now = m.text(&File::Fields).unwrap();
    assert!(now.contains("extra = 1") && now.contains("hint = \"h\"") && now.contains("kind = \"colour\""), "{now}");
    assert_eq!(load_fields(&m).unwrap().0, vec![own("b"), own("a")]);
    assert_eq!(m.trash, vec![(File::Fields.name(), HAND_FIELDS.as_bytes().to_vec())]);
}

// spec: SHAPE-086, SHAPE-084
#[test]
fn shape_086_the_own_fields_are_never_written_over_another_version() {
    let start = || {
        let mut m = Mem::default();
        save_fields(&mut m, None, &[own("a")]).unwrap();
        let read = load_fields(&m).unwrap().1.unwrap();
        (m, read, m_text())
    };
    fn m_text() -> &'static str {
        "format = 1\n[[field]]\nid = \"t\"\nlabel = \"t\"\nkind = \"text\"\n"
    }
    // changed since it was read
    let (mut m, read, theirs) = start();
    m.put(&File::Fields, theirs);
    assert!(matches!(save_fields(&mut m, Some(&read), &[own("b")]), Err(Refusal::Changed(_))));
    assert_eq!(m.text(&File::Fields).as_deref(), Some(theirs));
    // made by another program in the meantime
    assert!(matches!(save_fields(&mut m, None, &[own("b")]), Err(Refusal::Changed(_))));
    assert_eq!(m.text(&File::Fields).as_deref(), Some(theirs));
    // deleted
    m.files.clear();
    assert!(matches!(save_fields(&mut m, Some(&read), &[own("b")]), Err(Refusal::Gone)));
    assert!(m.files.is_empty());
    // disk full
    let (mut m, read, _) = start();
    m.full = Some("replace");
    assert!(save_fields(&mut m, Some(&read), &[own("b")]).is_err());
    assert_eq!(m.files[&key(&File::Fields)].0, read);
    // broken, newer, a link
    for content in ["x = ", "format = 2\n"] {
        m.put(&File::Fields, content);
        assert!(matches!(load_fields(&m), Err(Refusal::Broken(_))));
        assert!(matches!(save_fields(&mut m, Some(content.as_bytes()), &[own("b")]), Err(Refusal::Broken(_))));
        assert_eq!(m.text(&File::Fields).as_deref(), Some(content));
    }
    m.files.get_mut(&key(&File::Fields)).unwrap().2 = false;
    assert!(load_fields(&m).is_err());
}

// spec: SHAPE-086
#[test]
fn shape_086_definitions_that_cannot_be_read_back_are_refused() {
    let mut m = Mem::default();
    let mut bad = own("a");
    bad.id = "a b".to_string();
    assert!(save_fields(&mut m, None, &[bad]).is_err());
    assert!(matches!(save_fields(&mut m, None, &[own("a"), own("a")]), Err(Refusal::BadField(_))));
    let mut wrong = own("a");
    wrong.sort = Sort::Mac;
    assert!(matches!(save_fields(&mut m, None, &[wrong]), Err(Refusal::BadField(_))));
    let mut hidden = own("a");
    hidden.label = "a\u{202e}".to_string();
    assert!(matches!(save_fields(&mut m, None, &[hidden]), Err(Refusal::NotPlain(_))));
    let many: Vec<OwnField> = (0..=MAX_OWN_FIELDS).map(|n| own(&format!("f{n}"))).collect();
    assert!(matches!(save_fields(&mut m, None, &many), Err(Refusal::Full)));
    let mut long = own("a");
    long.choices = vec!["x".to_string(); MAX_CHOICES + 1];
    assert!(matches!(save_fields(&mut m, None, &[long]), Err(Refusal::TooBig)));
    assert!(m.files.is_empty());
}
