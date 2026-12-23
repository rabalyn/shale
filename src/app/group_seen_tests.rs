//! The changes that do not come from a save (PPL-047 to PPL-056, #1442), through the whole window: notes rewritten on disk as a sync, another
//! program or an add-on does, and two computers over a bare remote. Work is counted and days are pinned; nothing is timed (DEV-130).

use super::group_update_tests::{MEETING, W};
use crate::app::{Options, ShaleApp};
use crate::git::Git;
use crate::people::groups::seen;
use crate::ui_test_support::Headless;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const ANNA: &str = "Adressbuch/Anna.md";
const TEAM: &str = "Adressbuch/Team A.md";
const RECORD: &str = ".shale/groups-seen.json";

fn changed(name: &str, day: &str) -> String {
    format!("> - <mark style=\"background: #ffeb9c;\">[[{name}]] (changed {day})</mark>")
}

/// A person note with a phone number.
fn person(name: &str, phone: &str) -> String {
    format!("---\ntype: person\nphone: \"{phone}\"\n---\n\n# {name}\n")
}

fn settle(w: &mut W) {
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    w.hl.settle(&mut w.app);
}

/// Another program writes or removes the notes, and the scan finds them.
fn elsewhere(w: &mut W, notes: &[(&str, Option<&str>)]) {
    for (rel, text) in notes {
        let path = w.dir.join(Path::new(rel));
        match text {
            Some(text) => std::fs::write(path, text).unwrap(),
            None => std::fs::remove_file(path).unwrap(),
        }
    }
    w.app.vault.as_mut().unwrap().rescan();
    settle(w);
}

/// The window on the same vault again, as at the next start.
fn reopen(w: &mut W) {
    w.app = ShaleApp::build(Options { screenshot: None, vault: Some(w.dir.to_path_buf()), view: None, keys: None }, false);
    w.hl = Headless::new_held();
    settle(w);
}

fn record(w: &W) -> seen::File {
    crate::vault_state::parse::<seen::File>(&std::fs::read(w.dir.join(Path::new(RECORD))).unwrap()).unwrap().0
}

// spec: PPL-047
#[test]
fn ppl_047_a_note_rewritten_on_disk_marks_as_a_save_does() {
    let mut w = W::new("seen-disk");
    elsewhere(&mut w, &[(ANNA, Some(&person("Anna", "123")))]);
    for rel in ["Meeting.md", "Plan.md"] {
        assert!(w.read(rel).contains(&changed("Anna", &w.day)), "{rel}: {}", w.read(rel));
    }
    assert_eq!(w.read("Unrelated.md"), "No group here.\n");
}

// spec: PPL-047
#[test]
fn ppl_047_a_save_and_the_scan_that_finds_it_mark_once() {
    let mut w = W::new("seen-once");
    w.app.open(Path::new(ANNA), false);
    let new = person("Anna", "123");
    let doc = w.app.notes.get_mut(Path::new(ANNA)).unwrap();
    doc.text = new.clone().into();
    doc.dirty = true;
    w.app.vault.as_mut().unwrap().set_note_text(Path::new(ANNA), &new);
    let tree = w.app.sync.tree.try_hold().unwrap();
    w.app.save_note(&tree, Path::new(ANNA));
    w.app.groups_saved(&tree);
    drop(tree);
    settle(&mut w);
    assert!(w.read("Meeting.md").contains(&changed("Anna", &w.day)));
    let (read, written) = (w.app.history.groups.totals.read, w.app.history.groups.totals.written);
    assert_eq!(written, 2);
    let saved = record(&w);
    assert_eq!(saved.known(ANNA).map(|r| r.hash.clone()), Some(seen::state_of(&new).hash), "the save records what it wrote");
    w.app.vault.as_mut().unwrap().index_written(Path::new(ANNA), &new);
    settle(&mut w);
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (read, written), "no note was read again");
    assert_eq!(record(&w), saved);
    // a day later the scan still finds nothing new: the lines keep the day of the save
    let marked = w.read("Meeting.md");
    let _tomorrow = crate::time::pin_now(crate::time::days_from_civil(2026, 12, 15) * 86_400 + 12 * 3600);
    w.app.vault.as_mut().unwrap().index_written(Path::new(ANNA), &new);
    settle(&mut w);
    assert_eq!(w.read("Meeting.md"), marked);
}

// spec: PPL-047
#[test]
fn ppl_047_a_scan_of_500_unchanged_notes_reads_no_file_and_hashes_nothing_on_the_window() {
    let mut w = W::new("seen-500");
    let notes: Vec<(String, String)> = (0..500).map(|i| (format!("Adressbuch/P{i}.md"), person(&format!("P{i}"), "1"))).collect();
    for (rel, text) in &notes {
        std::fs::write(w.dir.join(Path::new(rel)), text).unwrap();
    }
    w.app.vault.as_mut().unwrap().rescan();
    settle(&mut w);
    let looked = w.app.history.groups.seen.looked;
    seen::HASHED.set(0);
    // written again with the same text: the scan finds other times, and nothing is to be looked at
    for (rel, _) in &notes {
        let file = std::fs::File::options().write(true).open(w.dir.join(Path::new(rel))).unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)).unwrap();
    }
    w.app.vault.as_mut().unwrap().rescan();
    settle(&mut w);
    assert_eq!(w.app.history.groups.seen.looked, looked, "no note says something else");
    // all of them changed: each is looked at, and the hashes are made by the job
    for (i, (rel, _)) in notes.iter().enumerate() {
        std::fs::write(w.dir.join(Path::new(rel)), person(&format!("P{i}"), "2")).unwrap();
    }
    w.app.vault.as_mut().unwrap().rescan();
    settle(&mut w);
    assert!(w.app.history.groups.seen.looked >= looked + 500, "the scan found them: {looked} {}", w.app.history.groups.seen.looked);
    assert_eq!(seen::HASHED.get(), 0, "nothing was hashed on the window's thread");
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (0, 0));
}

// spec: PPL-048
#[test]
fn ppl_048_the_record_holds_no_word_of_a_note_and_nothing_of_a_deleted_or_anonymized_person() {
    let ben = "---\ntype: person\nphone: \"0170-5551234\"\n---\n\n# Ben\n\nRaises rabbits.\n";
    let cara = "---\ntype: person\n---\n\n# Cara\n";
    let group = "---\ntype: group\nmembers:\n  - \"[[Anna]]\"\n  - \"[[Ben]]\"\n  - \"[[Cara]]\"\n---\n\n# Team A\n";
    let mut w = W::with("seen-record", &[("Adressbuch/Ben.md", ben), ("Adressbuch/Cara.md", cara), (TEAM, group)]);
    let bytes = w.read(RECORD);
    for word in ["rabbits", "Raises", "0170", "5551234", "[["] {
        assert!(!bytes.contains(word), "{word} in {bytes}");
    }
    assert!(bytes.contains("Adressbuch/Ben.md") && bytes.contains("Adressbuch/Cara.md"));
    let anonymized = "---\ntype: person\nzammad-anonymized: true\n---\n";
    elsewhere(&mut w, &[("Adressbuch/Cara.md", None), ("Adressbuch/Ben.md", Some(anonymized))]);
    let bytes = w.read(RECORD);
    assert!(!bytes.contains("Cara.md") && !bytes.contains("Ben.md"), "{bytes}");
    reopen(&mut w);
    let bytes = w.read(RECORD);
    assert!(!bytes.contains("Cara.md") && !bytes.contains("Ben.md"), "{bytes}");
}

// spec: PPL-049
#[test]
fn ppl_049_without_a_record_nobody_is_marked_and_only_a_later_change_is() {
    let notes: Vec<(String, String)> = (0..300).map(|i| (format!("Adressbuch/P{i}.md"), person(&format!("P{i}"), "1"))).collect();
    let group = format!("---\ntype: group\nmembers:\n{}---\n", (0..300).map(|i| format!("  - \"[[P{i}]]\"\n")).collect::<String>());
    let block = format!("> [!group] [[Team A]]\n{}", (0..300).map(|i| format!("> - [[P{i}]]\n")).collect::<String>());
    let mut files: Vec<(&str, &str)> = notes.iter().map(|(r, t)| (r.as_str(), t.as_str())).collect();
    files.push((TEAM, &group));
    files.push(("Big.md", &block));
    let mut w = W::with("seen-first", &files);
    assert_eq!(w.read("Big.md"), block);
    assert_eq!(w.app.history.groups.totals.written, 0);
    let bytes = w.read(RECORD);
    reopen(&mut w);
    assert_eq!(w.read(RECORD), bytes);
    elsewhere(&mut w, &[("Adressbuch/P7.md", Some(&person("P7", "2")))]);
    let expected = block.replace("> - [[P7]]", &changed("P7", &w.day));
    assert_eq!(w.read("Big.md"), expected);
}

// spec: PPL-049, DATA-038
#[test]
fn ppl_049_an_empty_or_damaged_record_is_set_aside_and_marks_nobody() {
    for bad in ["", "{ not json"] {
        let w = W::with("seen-damaged", &[(RECORD, bad)]);
        assert_eq!(w.read("Meeting.md"), MEETING, "{bad:?}");
        assert_eq!(w.app.history.groups.totals.written, 0);
        let aside = std::fs::read_dir(w.dir.join(".shale")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("groups-seen.json.broken-"));
        assert!(aside, "{bad:?} was kept");
        assert!(record(&w).notes.contains_key(ANNA), "and a new record was made");
    }
}

// spec: PPL-050
#[test]
fn ppl_050_a_run_that_was_cut_off_is_finished_with_the_day_it_was_recorded_with() {
    let new = person("Anna", "123");
    // what a run without a break writes
    let mut whole = W::new("seen-whole");
    elsewhere(&mut whole, &[(ANNA, Some(&new))]);
    let done = whole.read("Meeting.md").replace(&whole.day, "2026-12-10");
    // the same run, cut off after the first of the two notes
    let mut w = W::new("seen-cut");
    let mut file = record(&w);
    let team = PathBuf::from(TEAM);
    let change = crate::people::groups::Change { group: team, changed: vec![PathBuf::from(ANNA)], day: Some("2026-12-10".into()), ..Default::default() };
    let mut after = file.known(ANNA).unwrap().clone();
    after.hash = seen::state_of(&new).hash;
    after.marked = Some("2026-12-10".into());
    file.wait(vec![change], [(ANNA.to_string(), Some(after))].into());
    std::fs::write(w.dir.join(Path::new(RECORD)), crate::vault_state::to_bytes(&file)).unwrap();
    std::fs::write(w.dir.join(Path::new(ANNA)), &new).unwrap();
    std::fs::write(w.dir.join("Meeting.md"), &done).unwrap();
    reopen(&mut w);
    assert_eq!(w.read("Meeting.md"), done, "the written note keeps its bytes");
    assert!(w.read("Plan.md").contains(&changed("Anna", "2026-12-10")), "{}", w.read("Plan.md"));
    assert_eq!(w.app.history.groups.totals.written, 1);
    assert!(record(&w).pending.is_empty());
}

// spec: PPL-050
#[test]
fn ppl_050_no_note_is_written_when_the_run_cannot_be_recorded_first() {
    let mut w = W::new("seen-nosave");
    let path = w.dir.join(Path::new(RECORD));
    std::fs::remove_file(&path).unwrap();
    // nothing can be written where a folder is
    std::fs::create_dir_all(path.join("in-the-way")).unwrap();
    elsewhere(&mut w, &[(ANNA, Some(&person("Anna", "123")))]);
    assert_eq!(w.read("Meeting.md"), MEETING);
    assert_eq!(w.app.history.groups.totals.written, 0);
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("could not be saved")), "{:?}", w.app.toasts);
}

// spec: PPL-052
#[test]
fn ppl_052_changed_then_removed_the_same_day_ends_removed() {
    let mut w = W::new("seen-latest");
    elsewhere(&mut w, &[(ANNA, Some(&person("Anna", "123")))]);
    assert!(w.read("Plan.md").contains(&changed("Anna", &w.day)));
    let without = "---\ntype: group\nmembers:\n  - \"[[Ben]]\"\n---\n\n# Team A\n";
    elsewhere(&mut w, &[(TEAM, Some(without))]);
    let removed = format!("> - ~~[[Anna]]~~ (removed {})", w.day);
    assert!(w.read("Plan.md").contains(&removed), "{}", w.read("Plan.md"));
}

// spec: PPL-053
#[test]
fn ppl_053_a_person_note_that_is_only_missing_here_and_a_name_that_resolves_later_mark_nothing() {
    let group = "---\ntype: group\nmembers:\n  - \"[[Anna]]\"\n  - \"[[Ben]]\"\n  - \"[[Dora]]\"\n---\n\n# Team A\n";
    let plan = "> [!group] [[Team A]]\n> - [[Anna]]\n> - [[Ben]]\n> - [[Dora]]\n";
    let mut w = W::with("seen-missing", &[(TEAM, group), ("Plan.md", plan)]);
    elsewhere(&mut w, &[(ANNA, None)]);
    assert_eq!((w.read("Plan.md"), w.read("Meeting.md")), (plan.to_string(), MEETING.to_string()));
    // the list is written again while Anna is missing, and Dora's note arrives
    elsewhere(&mut w, &[(TEAM, Some(&format!("{group}\nA text.\n")))]);
    elsewhere(&mut w, &[("Adressbuch/Dora.md", Some("---\ntype: person\n---\n\n# Dora\n")), (ANNA, Some("---\ntype: person\n---\n\n# Anna\n"))]);
    elsewhere(&mut w, &[(TEAM, Some(&format!("{group}\nAnother text.\n")))]);
    assert_eq!((w.read("Plan.md"), w.read("Meeting.md")), (plan.to_string(), MEETING.to_string()));
    assert_eq!(w.app.history.groups.totals.written, 0);
}

// spec: PPL-054
#[test]
fn ppl_054_a_renamed_person_is_neither_removed_nor_added() {
    let mut w = W::new("seen-rename");
    let anna = w.read(ANNA);
    let renamed = w.read(TEAM).replace("[[Anna]]", "[[Anna Neu]]");
    let meeting = MEETING.replace("[[Anna]]", "[[Anna Neu]]");
    elsewhere(&mut w, &[(ANNA, None), ("Adressbuch/Anna Neu.md", Some(&anna)), (TEAM, Some(&renamed)), ("Meeting.md", Some(&meeting))]);
    assert_eq!(w.read("Meeting.md"), meeting);
    assert_eq!(w.app.history.groups.totals.written, 0);
    let record = record(&w);
    assert!(record.notes.contains_key("Adressbuch/Anna Neu.md") && !record.notes.contains_key(ANNA), "{record:?}");
}

// spec: PPL-054
#[test]
fn ppl_054_a_renamed_and_edited_person_with_a_shared_identity_is_marked_changed() {
    let before = "---\ntype: person\nidentities:\n  - account: forge\n    id: \"7\"\n---\n\n# Anna\n";
    let after = "---\ntype: person\nphone: \"1\"\nidentities:\n  - account: forge\n    id: \"7\"\n---\n\n# Anna\n";
    let mut w = W::with("seen-identity", &[(ANNA, before)]);
    let team = w.read(TEAM).replace("[[Anna]]", "[[Anna Neu]]");
    let meeting = MEETING.replace("[[Anna]]", "[[Anna Neu]]");
    elsewhere(&mut w, &[(ANNA, None), ("Adressbuch/Anna Neu.md", Some(after)), (TEAM, Some(&team)), ("Meeting.md", Some(&meeting))]);
    assert_eq!(w.read("Meeting.md"), meeting.replace("> - [[Anna Neu]]", &changed("Anna Neu", &w.day)));
}

// spec: PPL-055
#[test]
fn ppl_055_40_changed_people_of_one_group_write_each_of_3_notes_once() {
    let names: Vec<String> = (0..40).map(|i| format!("Q{i}")).collect();
    let notes: Vec<(String, String)> = names.iter().map(|n| (format!("Adressbuch/{n}.md"), person(n, "1"))).collect();
    let group = format!("---\ntype: group\nmembers:\n{}---\n", names.iter().map(|n| format!("  - \"[[{n}]]\"\n")).collect::<String>());
    let block = format!("> [!group] [[Team A]]\n{}", names.iter().map(|n| format!("> - [[{n}]]\n")).collect::<String>());
    let mut files: Vec<(&str, &str)> = notes.iter().map(|(r, t)| (r.as_str(), t.as_str())).collect();
    files.extend([(TEAM, group.as_str()), ("Meeting.md", block.as_str()), ("Plan.md", block.as_str()), ("Third.md", block.as_str())]);
    let mut w = W::with("seen-40", &files);
    let new: Vec<(String, String)> = names.iter().map(|n| (format!("Adressbuch/{n}.md"), person(n, "2"))).collect();
    let writes: Vec<(&str, Option<&str>)> = new.iter().map(|(r, t)| (r.as_str(), Some(t.as_str()))).collect();
    elsewhere(&mut w, &writes);
    assert_eq!((w.app.history.groups.totals.read, w.app.history.groups.totals.written), (3, 3));
    assert_eq!(w.read("Third.md").matches("(changed ").count(), 40);
}

// spec: PPL-056
#[test]
fn ppl_056_the_keys_a_source_keeps_for_itself_mark_nothing() {
    let before = "---\ntype: person\nzammad-hash: a\nforge-hash: b\n---\n\n# Anna\n";
    let after = "---\ntype: person\nzammad-hash: c\nzammad-account: x\nforge-hash: d\nown-contact-match: e\n---\n\n# Anna\n";
    let mut w = W::with("seen-hash", &[(ANNA, before)]);
    elsewhere(&mut w, &[(ANNA, Some(after))]);
    assert_eq!(w.read("Meeting.md"), MEETING);
    assert_eq!(w.app.history.groups.totals.read, 0);
}

// spec: PPL-056
#[test]
fn ppl_056_a_change_of_a_linked_source_contact_counts_for_the_own_note() {
    let source = |phone: &str, link: &str| format!("---\ntype: person\nphone: \"{phone}\"\n{link}---\n\n# Anna Z\n");
    let linked = "own-contact: \"[[Anna]]\"\n";
    let unlinked = "own-contact: none\n";
    let mut w = W::with("seen-linked", &[("Adressbuch/Anna Z.md", &source("1", unlinked))]);
    elsewhere(&mut w, &[("Adressbuch/Anna Z.md", Some(&source("2", unlinked)))]);
    assert_eq!(w.read("Meeting.md"), MEETING);
    elsewhere(&mut w, &[("Adressbuch/Anna Z.md", Some(&source("2", linked)))]);
    elsewhere(&mut w, &[("Adressbuch/Anna Z.md", Some(&source("3", linked)))]);
    assert_eq!(w.read("Meeting.md"), MEETING.replace("> - [[Anna]]", &changed("Anna", &w.day)));
}

/// Git without the settings of the computer.
fn hermetic() -> Git {
    let env = [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "init.defaultBranch"),
        ("GIT_CONFIG_VALUE_0", "main"),
        ("GIT_AUTHOR_NAME", "test"),
        ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
        ("GIT_COMMITTER_NAME", "test"),
        ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
    ];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}

fn git_run(git: &Git, dir: &Path, args: &[&str]) -> String {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).envs(git.env.iter().cloned()).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn sync(w: &mut W) {
    w.app.sync.git = hermetic();
    w.app.start_sync();
    settle(w);
    // the notes of the address book wait for the check once; the person shares them
    let held = w.app.sync.last_report.as_ref().map(|r| r.blocked.clone()).unwrap_or_default();
    if !held.is_empty() {
        crate::git::guard::approve(crate::git::TreeGuard::shared_test(), &w.dir, &held).unwrap();
        w.app.start_sync();
        settle(w);
    }
    assert!(w.app.sync.last_report.as_ref().is_some_and(|r| r.blocked.is_empty()), "{:?} {:?}", w.app.sync.last, w.app.sync.last_report);
}

/// Computer A with the notes and a bare remote, and computer B cloned from it after the first sync.
fn two(tag: &str) -> (W, W, test_dir::TestDir) {
    let root = test_dir::TestDir::new(&format!("group-seen-remote-{tag}"));
    let git = hermetic();
    let remote = root.join("remote.git");
    std::fs::create_dir_all(&remote).unwrap();
    git_run(&git, &remote, &["init", "--quiet", "--bare"]);
    let mut a = W::new(&format!("{tag}-a"));
    crate::gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &a.dir, &remote.to_string_lossy()).unwrap();
    reopen(&mut a);
    sync(&mut a);
    let mut b = W::new(&format!("{tag}-b"));
    std::fs::remove_dir_all(&*b.dir).unwrap();
    git_run(&git, &root, &["clone", "--quiet", &remote.to_string_lossy(), &b.dir.to_string_lossy()]);
    crate::git::known::trust(&b.dir).unwrap();
    reopen(&mut b);
    (a, b, root)
}

// spec: PPL-047, PPL-048, PPL-052
#[test]
fn ppl_052_what_one_computer_marked_the_other_does_not_mark_again_and_the_record_never_travels() {
    let (mut a, mut b, root) = two("marked");
    assert!(a.dir.join(Path::new(RECORD)).is_file());
    a.app.open(Path::new(ANNA), false);
    let new = person("Anna", "123");
    elsewhere(&mut a, &[(ANNA, Some(&new))]);
    sync(&mut a);
    let marked = a.read("Meeting.md");
    assert!(marked.contains(&changed("Anna", &a.day)));
    sync(&mut b);
    assert_eq!(b.read("Meeting.md"), marked);
    assert_eq!(b.app.history.groups.totals.written, 0, "B writes no note");
    let remote = root.join("remote.git");
    let head = git_run(&hermetic(), &remote, &["rev-parse", "main"]);
    sync(&mut b);
    assert_eq!(git_run(&hermetic(), &remote, &["rev-parse", "main"]), head, "B's second sync pushes nothing");
    let tracked = git_run(&hermetic(), &remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(!tracked.contains("groups-seen"), "{tracked}");
}

// spec: PPL-051
#[test]
fn ppl_051_a_change_that_comes_with_a_sync_gets_the_day_of_its_commit() {
    let (a, mut b, _root) = two("day");
    // A's change, committed by hand with a day of its own, without the markers
    std::fs::write(a.dir.join(Path::new(ANNA)), person("Anna", "123")).unwrap();
    let mut git = hermetic();
    git.env.push(("GIT_AUTHOR_DATE".into(), "2026-12-09T23:30:00 -0800".into()));
    git_run(&git, &a.dir, &["commit", "--quiet", "-am", "phone"]);
    git_run(&git, &a.dir, &["push", "--quiet", "origin", "HEAD:main"]);
    sync(&mut b);
    assert!(b.read("Meeting.md").contains(&changed("Anna", "2026-12-09")), "{}", b.read("Meeting.md"));
}

// spec: PPL-052
#[test]
fn ppl_052_a_changed_marker_and_the_removal_that_come_with_one_sync_end_removed() {
    let (a, mut b, _root) = two("removed");
    let day = a.day.clone();
    let marked = MEETING.replace("> - [[Anna]]", &changed("Anna", &day));
    std::fs::write(a.dir.join("Meeting.md"), &marked).unwrap();
    std::fs::write(a.dir.join(Path::new(TEAM)), "---\ntype: group\nmembers:\n  - \"[[Ben]]\"\n---\n\n# Team A\n").unwrap();
    let mut git = hermetic();
    git.env.push(("GIT_AUTHOR_DATE".into(), format!("{day}T12:00:00 +0000").into()));
    git_run(&git, &a.dir, &["commit", "--quiet", "-am", "left the team"]);
    git_run(&git, &a.dir, &["push", "--quiet", "origin", "HEAD:main"]);
    sync(&mut b);
    assert_eq!(b.read("Meeting.md"), MEETING.replace("> - [[Anna]]", &format!("> - ~~[[Anna]]~~ (removed {day})")));
}
