//! EXT-138: what a sink writes back, checked and kept per vault.

use super::writeback::{state_path, status_path, take, Scope, MAX_STATE, STATE_NAME, STATUS_NAME};
use crate::push_status::model::{Status, MAX_FILE, MAX_ORPHANS};
use std::collections::HashSet;
use std::path::Path;

fn keys(list: &[&str]) -> HashSet<String> {
    list.iter().map(|k| k.to_string()).collect()
}

fn run(vault: &Path, out: &Path, plan: &HashSet<String>) -> super::writeback::Taken {
    let secrets = vec!["password".to_string(), "cookie".to_string()];
    // the state as the run was given it
    let given = std::fs::read(state_path(vault, "xwiki", "push")).ok();
    take(out, &Scope { vault, addon: "xwiki", sink: "push", keys: plan, only: None, secret_fields: &secrets, given: given.as_deref() })
}

fn setup(tag: &str) -> (test_dir::TestDir, std::path::PathBuf, std::path::PathBuf) {
    let d = test_dir::TestDir::new(tag);
    let (vault, out) = (d.join("vault"), d.join("out"));
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    (d, vault, out)
}

fn hash(c: char) -> String {
    c.to_string().repeat(64)
}

fn status_json(entries: &[(&str, &str, Option<&str>)]) -> String {
    let list: Vec<_> = entries.iter().map(|(k, s, sent)| serde_json::json!({"entry": k, "state": s, "sent": sent, "text": "t"})).collect();
    serde_json::json!({"at": 1_700_000_000, "entries": list}).to_string()
}

// spec: EXT-138
#[test]
fn ext_138_state_is_taken_after_a_failed_or_cancelled_run_and_is_given_back_read_only() {
    let (_d, vault, out) = setup("sinks-wb-state");
    std::fs::write(out.join(STATE_NAME), br#"{"pages": {"A": {"version": "1.1"}}}"#).unwrap();
    // the run itself failed or was cancelled: the host takes the files all the same, it does not look at the outcome
    let taken = run(&vault, &out, &keys(&["A.md"]));
    assert!(taken.state && taken.lines.is_empty(), "{taken:?}");
    let path = state_path(&vault, "xwiki", "push");
    assert!(path.ends_with(Path::new(".shale").join("sinks").join("xwiki").join("push.json")));
    assert_eq!(std::fs::read(&path).unwrap(), br#"{"pages": {"A": {"version": "1.1"}}}"#, "kept as it is, the host does not read it");
    // the next run is handed this path and nothing else; a run with no output keeps it
    let again = run(&vault, &out.join("nothing-here"), &keys(&[]));
    assert!(!again.state && again.lines.is_empty());
    assert!(path.exists());
}

// spec: EXT-138, EXT-134
#[test]
fn ext_138_the_state_of_a_plan_of_20000_entries_fits_and_one_a_byte_over_the_cap_does_not() {
    let (_d, vault, out) = setup("sinks-wb-state-big");
    // an entry as the XWiki add-on keeps it: the version, two hashes, the note's path and a sent attachment with its version
    let pages: serde_json::Map<String, serde_json::Value> = (0..20_000)
        .map(|n| {
            let entry = serde_json::json!({"version": "12.34", "hash": hash('a'), "note": format!("Some folder/Another folder/Note number {n:05}.md"), "sent": hash('b'), "attachments": {"picture-of-the-note.png": hash('c')}, "attachment_versions": {"picture-of-the-note.png": "1.1"}});
            (format!("Space.Some folder.Another folder.Note number {n:05}.WebHome"), entry)
        })
        .collect();
    let bytes = serde_json::to_vec(&serde_json::json!({"version": 1, "server": "https://wiki.example.test", "wiki": "xwiki", "pages": pages})).unwrap();
    assert!(bytes.len() as u64 > 4 << 20 && bytes.len() as u64 <= MAX_STATE, "{} bytes: more than the old cap, within the new one", bytes.len());
    std::fs::write(out.join(STATE_NAME), &bytes).unwrap();
    assert!(run(&vault, &out, &keys(&[])).state, "20 000 entries are taken");
    assert_eq!(std::fs::read(state_path(&vault, "xwiki", "push")).unwrap(), bytes);
    let mut over = serde_json::to_vec(&serde_json::json!({"pad": "x"})).unwrap();
    over.resize(MAX_STATE as usize + 1, b' ');
    std::fs::write(out.join(STATE_NAME), &over).unwrap();
    assert!(!run(&vault, &out, &keys(&[])).state, "a byte over the cap is dropped");
}

// spec: EXT-138
#[test]
fn ext_138_a_state_over_16_mb_or_not_json_or_with_a_secret_key_is_dropped_and_the_old_stays() {
    let (_d, vault, out) = setup("sinks-wb-bad-state");
    std::fs::write(out.join(STATE_NAME), br#"{"v": 1}"#).unwrap();
    assert!(run(&vault, &out, &keys(&[])).state);
    let old = std::fs::read(state_path(&vault, "xwiki", "push")).unwrap();
    for (what, bytes) in [("not json", b"nope".to_vec()), ("not an object", b"[1, 2]".to_vec()), ("a secret key", br#"{"a": [{"Password": "x"}]}"#.to_vec()), ("over 16 MB", vec![b' '; MAX_STATE as usize + 1])] {
        std::fs::write(out.join(STATE_NAME), &bytes).unwrap();
        let taken = run(&vault, &out, &keys(&[]));
        assert!(!taken.state, "{what}");
        assert_eq!(taken.lines.len(), 1, "{what}: {:?}", taken.lines);
        assert_eq!(std::fs::read(state_path(&vault, "xwiki", "push")).unwrap(), old, "{what}: the old one stays");
    }
}

// spec: EXT-138
#[test]
fn ext_138_an_in_sync_entry_without_sent_is_dropped() {
    let (_d, vault, out) = setup("sinks-wb-nosent");
    std::fs::write(out.join(STATUS_NAME), status_json(&[("A.md", "in_sync", None), ("B.md", "in_sync", Some(&hash('b'))), ("C.md", "failed", None)])).unwrap();
    let taken = run(&vault, &out, &keys(&["A.md", "B.md", "C.md"]));
    assert!(taken.status);
    assert_eq!(taken.lines.len(), 1, "{:?}", taken.lines);
    let (status, _) = crate::push_status::model::read(&status_path(&vault, "xwiki", "push")).unwrap().unwrap();
    assert_eq!(status.entries.iter().map(|e| e.entry.as_str()).collect::<Vec<_>>(), ["B.md", "C.md"]);
}

// spec: EXT-138
#[test]
fn ext_138_any_other_key_outside_the_plan_is_dropped() {
    let (_d, vault, out) = setup("sinks-wb-outside");
    std::fs::write(out.join(STATUS_NAME), status_json(&[("A.md", "failed", None), ("Other.md", "failed", None), ("Gone.md", "orphan", None)])).unwrap();
    let taken = run(&vault, &out, &keys(&["A.md"]));
    assert_eq!(taken.lines.len(), 1);
    let (status, _) = crate::push_status::model::read(&status_path(&vault, "xwiki", "push")).unwrap().unwrap();
    assert_eq!(status.entries.iter().map(|e| e.entry.as_str()).collect::<Vec<_>>(), ["A.md", "Gone.md"], "an orphan may name a former path, anything else must be in the plan");
}

// spec: EXT-138
#[test]
fn ext_138_an_orphan_key_that_escapes_or_is_not_portable_is_dropped_and_is_never_opened() {
    let (d, vault, out) = setup("sinks-wb-escape");
    let outside = d.join("secret.md");
    std::fs::write(&outside, "x").unwrap();
    let bad = ["../secret.md", "/abs/x.md", "a\\b.md", "C:/x.md", "a/./b.md", "con.md", ".shale/x.md"];
    let entries: Vec<_> = bad.iter().map(|k| (*k, "orphan", None)).chain([("Former/Place.md", "orphan", None)]).collect();
    std::fs::write(out.join(STATUS_NAME), status_json(&entries)).unwrap();
    let taken = run(&vault, &out, &keys(&[]));
    assert!(taken.status);
    let (status, _) = crate::push_status::model::read(&status_path(&vault, "xwiki", "push")).unwrap().unwrap();
    let kept: Vec<_> = status.entries.iter().map(|e| e.entry.as_str()).collect();
    assert_eq!(kept, ["Former/Place.md"], "{taken:?}");
    assert!(!vault.join("Former").exists(), "an orphan key creates no folder and opens no file");
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "x");
}

// spec: EXT-138
#[test]
fn ext_138_orphans_over_2000_are_counted_in_one_result_line() {
    let (_d, vault, out) = setup("sinks-wb-orphans");
    let names: Vec<String> = (0..MAX_ORPHANS + 7).map(|i| format!("Old/n{i}.md")).collect();
    let entries: Vec<_> = names.iter().map(|n| (n.as_str(), "orphan", None)).collect();
    std::fs::write(out.join(STATUS_NAME), status_json(&entries)).unwrap();
    let taken = run(&vault, &out, &keys(&[]));
    assert_eq!(taken.lines.len(), 1, "{:?}", taken.lines);
    assert!(taken.lines[0].starts_with("7 more"), "{}", taken.lines[0]);
    let (status, _) = crate::push_status::model::read(&status_path(&vault, "xwiki", "push")).unwrap().unwrap();
    assert_eq!(status.entries.len(), MAX_ORPHANS);
}

// spec: EXT-138
#[test]
fn ext_138_status_is_kept_per_vault_beside_the_state_and_at_is_shown() {
    let (_d, vault, out) = setup("sinks-wb-status");
    std::fs::write(out.join(STATE_NAME), b"{}").unwrap();
    std::fs::write(out.join(STATUS_NAME), status_json(&[("A.md", "refused", Some(&hash('a')))])).unwrap();
    let taken = run(&vault, &out, &keys(&["A.md"]));
    assert!(taken.state && taken.status);
    let (state, status) = (state_path(&vault, "xwiki", "push"), status_path(&vault, "xwiki", "push"));
    assert_eq!(state.parent(), status.parent(), "beside the state, below the vault's .shale");
    assert!(status.file_name().is_some_and(|n| n == "push.status.json"));
    let (read, _) = crate::push_status::model::read(&status).unwrap().unwrap();
    assert_eq!(read.at, 1_700_000_000);
    // the next run replaces it
    std::fs::write(out.join(STATUS_NAME), Status { at: 1_800_000_000, entries: vec![] }.to_bytes()).unwrap();
    run(&vault, &out, &keys(&[]));
    assert_eq!(crate::push_status::model::read(&status).unwrap().unwrap().0.at, 1_800_000_000);
    // a status over its limit or not JSON is dropped with a line and the old stays
    std::fs::write(out.join(STATUS_NAME), vec![b' '; MAX_FILE as usize + 1]).unwrap();
    let taken = run(&vault, &out, &keys(&[]));
    assert!(!taken.status && taken.lines.len() == 1);
    assert_eq!(crate::push_status::model::read(&status).unwrap().unwrap().0.at, 1_800_000_000);
}

// spec: EXT-138
#[cfg(unix)]
#[test]
fn ext_138_the_helper_cannot_write_a_note_a_file_or_a_setting() {
    // the host takes only the two named files of the output folder, and never follows a link in their place
    let (d, vault, out) = setup("sinks-wb-link");
    let target = d.join("elsewhere.json");
    std::fs::write(&target, b"{}").unwrap();
    std::os::unix::fs::symlink(&target, out.join(STATE_NAME)).unwrap();
    std::fs::write(out.join("note.md"), "a note written by the helper").unwrap();
    std::fs::write(out.join("settings.json"), "{}").unwrap();
    let taken = run(&vault, &out, &keys(&[]));
    assert!(!taken.state && taken.lines.len() == 1, "{taken:?}");
    assert!(!state_path(&vault, "xwiki", "push").exists());
    let files: Vec<_> = std::fs::read_dir(&vault).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(files.iter().all(|n| n == ".shale"), "nothing but .shale was written in the vault: {files:?}");
}

// spec: EXT-151
#[test]
fn ext_151_an_only_status_replaces_the_chosen_keys_and_keeps_the_marks_of_the_others() {
    let (_d, vault, out) = setup("sinks-wb-only");
    let plan = keys(&["A.md", "B.md", "C.md"]);
    // a full run left A in sync, B refused, and a ghost row for a gone note
    std::fs::write(out.join(STATUS_NAME), status_json(&[("A.md", "in_sync", Some(&hash('a'))), ("B.md", "refused", Some(&hash('b'))), ("Gone.md", "orphan", None)])).unwrap();
    run(&vault, &out, &plan);
    // a run of only A and C: A is now failed, C in sync; it also names B (which it did not write), which is dropped with a line
    std::fs::write(out.join(STATUS_NAME), status_json(&[("A.md", "failed", Some(&hash('x'))), ("B.md", "in_sync", Some(&hash('z'))), ("C.md", "in_sync", Some(&hash('c')))])).unwrap();
    let only = vec!["A.md".to_string(), "C.md".to_string()];
    let secrets: Vec<String> = Vec::new();
    let given = std::fs::read(state_path(&vault, "xwiki", "push")).ok();
    let taken = take(&out, &Scope { vault: &vault, addon: "xwiki", sink: "push", keys: &plan, only: Some(&only), secret_fields: &secrets, given: given.as_deref() });
    assert!(taken.status, "{taken:?}");
    assert_eq!(taken.lines.len(), 1, "{:?}", taken.lines);
    let (read, _) = crate::push_status::model::read(&status_path(&vault, "xwiki", "push")).unwrap().unwrap();
    let state_of = |k: &str| read.get(k).map(|e| format!("{:?}", e.state));
    assert_eq!(read.entries.len(), 4);
    assert_eq!((state_of("A.md").as_deref(), state_of("C.md").as_deref()), (Some("Failed"), Some("InSync")), "the chosen keys are replaced");
    assert_eq!(read.get("B.md").and_then(|e| e.sent.clone()), Some(hash('b')), "B keeps its mark");
    assert_eq!(state_of("B.md").as_deref(), Some("Refused"));
    assert_eq!(state_of("Gone.md").as_deref(), Some("Orphan"), "a ghost row stays");
}

// spec: EXT-138, EXT-288
#[test]
fn ext_138_the_host_sets_a_damaged_state_aside_before_the_run_and_leaves_an_unreadable_one_alone() {
    let d = test_dir::TestDir::new("ext-138-settle");
    let path = state_path(&d, "xwiki", "push");
    assert_eq!(super::writeback::settle_state(&path), Ok(None), "no file: the first push");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, br#"{"pages": {}}"#).unwrap();
    assert_eq!(super::writeback::settle_state(&path), Ok(None));
    assert!(path.is_file());
    std::fs::write(&path, b"[1, 2]").unwrap();
    let said = super::writeback::settle_state(&path).unwrap().expect("said");
    assert!(said.contains(".broken-") && !path.exists(), "{said}");
    let kept = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains(".broken-")).unwrap();
    assert_eq!(std::fs::read(kept.path()).unwrap(), b"[1, 2]");
    // a folder where the file should be: left alone, the push does not start
    std::fs::create_dir_all(&path).unwrap();
    assert!(super::writeback::settle_state(&path).unwrap_err().contains("nothing was pushed") && path.is_dir());
}

// ----- the state file changes while the push runs (DATA-032, EXT-138, #1433) -----

/// The conflict copies of the state file in `vault`, by text.
fn state_copies(vault: &Path) -> Vec<String> {
    let dir = state_path(vault, "xwiki", "push").parent().unwrap().to_path_buf();
    let mut texts: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("(conflict ")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    texts.sort();
    texts
}

/// `take` with the state file as the run was given it: `given` (`None`: it was not there).
fn take_given(vault: &Path, out: &Path, given: Option<&[u8]>) -> super::writeback::Taken {
    let secrets: Vec<String> = Vec::new();
    take(out, &Scope { vault, addon: "xwiki", sink: "push", keys: &keys(&[]), only: None, secret_fields: &secrets, given })
}

// spec: DATA-032, EXT-138
#[test]
fn data_032_a_state_that_a_sync_replaced_while_the_push_ran_is_kept_as_a_copy_and_the_state_of_the_run_is_written() {
    let (_d, vault, out) = setup("sinks-wb-sync");
    let path = state_path(&vault, "xwiki", "push");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"pages": {"A": {"version": "1"}}}"#).unwrap();
    let given = std::fs::read(&path).unwrap();
    // a sync brings another device's state while the run is pushing (a plain edit, no fault needed)
    std::fs::write(&path, r#"{"pages": {"A": {"version": "2"}}}"#).unwrap();
    std::fs::write(out.join(STATE_NAME), r#"{"pages": {"A": {"version": "3"}}}"#).unwrap();
    // the break: in `write_state` skip the `write_conflict_copy` call (the other version is overwritten and kept nowhere)
    let taken = take_given(&vault, &out, Some(given.as_slice()));
    assert!(taken.state, "{taken:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"pages": {"A": {"version": "3"}}}"#, "the state of this run");
    assert_eq!(state_copies(&vault), [r#"{"pages": {"A": {"version": "2"}}}"#.to_string()], "the other version is kept");
    assert!(taken.lines.len() == 1 && taken.lines[0].contains("(conflict "), "the line names the copy: {:?}", taken.lines);
    // not changed: no copy, no line
    let given = std::fs::read(&path).unwrap();
    std::fs::write(out.join(STATE_NAME), r#"{"pages": {"A": {"version": "4"}}}"#).unwrap();
    let taken = take_given(&vault, &out, Some(given.as_slice()));
    assert!(taken.state && taken.lines.is_empty(), "{taken:?}");
    assert_eq!(state_copies(&vault).len(), 1, "no new copy");
    // a file that was not there when the run began and is there now is another version too
    let (_d2, vault2, out2) = setup("sinks-wb-new");
    let path2 = state_path(&vault2, "xwiki", "push");
    std::fs::create_dir_all(path2.parent().unwrap()).unwrap();
    std::fs::write(&path2, r#"{"pages": {}}"#).unwrap();
    std::fs::write(out2.join(STATE_NAME), r#"{"pages": {"B": {}}}"#).unwrap();
    let taken = take_given(&vault2, &out2, None);
    assert!(taken.state && taken.lines.len() == 1, "{taken:?}");
    assert_eq!(state_copies(&vault2), [r#"{"pages": {}}"#.to_string()]);
    // deleted while the push ran: nothing of anyone's is there, the state is written without a copy
    let (_d3, vault3, out3) = setup("sinks-wb-gone");
    std::fs::write(out3.join(STATE_NAME), r#"{"pages": {"C": {}}}"#).unwrap();
    let taken = take_given(&vault3, &out3, Some(&br#"{"pages": {}}"#[..]));
    assert!(taken.state && taken.lines.is_empty(), "{taken:?}");
    assert!(state_copies(&vault3).is_empty());
}

// spec: DATA-032, EXT-138
#[test]
fn data_032_a_state_saved_between_the_look_and_the_replace_is_kept_as_a_copy_too_and_nothing_is_left_hidden() {
    use crate::vault::race_tests::{hidden_in, saves, their_moments};
    for plain in [false, true] {
        let (_d, vault, out) = setup(&format!("sinks-wb-race-{plain}"));
        let path = state_path(&vault, "xwiki", "push");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if !plain && !shale_fsio::exchange_supported(path.parent().unwrap()) {
            continue;
        }
        std::fs::write(&path, r#"{"pages": {"A": "1"}}"#).unwrap();
        let given = std::fs::read(&path).unwrap();
        std::fs::write(out.join(STATE_NAME), r#"{"pages": {"A": "3"}}"#).unwrap();
        // the break: in `write_state` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic(&path, bytes)?` (answer `Written`, the unchecked write): "2" is gone
        let armed = their_moments(&path, &[saves(r#"{"pages": {"A": "2"}}"#)], plain, 0);
        let taken = take_given(&vault, &out, Some(given.as_slice()));
        drop(armed);
        assert!(taken.state, "{taken:?}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"pages": {"A": "3"}}"#, "plain {plain}");
        assert_eq!(state_copies(&vault), [r#"{"pages": {"A": "2"}}"#.to_string()], "the version saved in that moment is kept, plain {plain}");
        assert!(hidden_in(path.parent().unwrap()).is_empty());
    }
}
