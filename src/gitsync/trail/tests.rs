//! The trail over a sync: real git, a bare remote and two vaults (SYNC-215 to SYNC-224).

use super::*;
use crate::git::tests::{read, write, Env};
use crate::git::trail_file::FOLDER;
use crate::gitsync::{sync, Report};

const SETTINGS: &str = r#"{"address_books":[{"name":"People","folder":"People","kind":"own"}]}"#;
const ADA: &str = "---\ntype: person\n---\nAda\n";

/// A vault with the remote, an ignored address book and one contact in it.
fn vault(env: &Env, name: &str, remote: &Path) -> PathBuf {
    let v = env.vault(name, remote);
    write(&v, ".gitignore", "People/\n");
    write(&v, ".shale/settings.json", SETTINGS);
    write(&v, "People/Ada.md", ADA);
    v
}

fn sync_trail(env: &Env, v: &Path, host: &str) -> Report {
    sync(&env.git, v, &env.opts(host), &TreeLock::for_vault(v)).unwrap()
}

fn files(v: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(store::folder(v)).map(|d| d.map(|e| e.unwrap().file_name().into_string().unwrap()).collect()).unwrap_or_default();
    names.sort();
    names
}

fn view(v: &Path) -> View {
    let text = crate::fsutil::read(v.join("People").join("Ada.md")).ok();
    Reading::open(v).unwrap().unwrap().view(Path::new("People/Ada.md"), text.as_deref())
}

// spec: SYNC-215
#[test]
fn sync_215_a_sync_without_a_key_writes_no_trail() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-off");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    let r = sync_trail(&env, &v, "one");
    assert!(r.pushed && r.trail_problem.is_none());
    assert!(files(&v).is_empty() && !v.join(".shale").join("trail").exists());
}

// spec: SYNC-217, SYNC-220, SYNC-221, SYNC-223, SYNC-224
#[test]
fn sync_220_two_devices_see_each_others_changes_and_no_note_changes() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-two");
    let remote = env.bare();
    let one = vault(&env, "one", &remote);
    let (code, kept) = create(&one, &TreeLock::for_vault(&one)).unwrap();
    assert_eq!(kept, Kept::Keyring);
    assert!(sync_trail(&env, &one, "one").pushed);
    assert_eq!(files(&one).len(), 1);
    // the second computer: the same vault from the remote, the note carried over by hand
    let two = env.vault("two", &remote);
    sync_trail(&env, &two, "two");
    write(&two, "People/Ada.md", ADA);
    let tree = TreeLock::for_vault(&two);
    assert_eq!(adopt(&two, "nonsense", &tree), Err(Refused::Code(CodeError::Length)));
    assert_eq!(adopt(&two, &code::show(&[7; 32]), &tree), Err(Refused::WrongKey));
    adopt(&two, &code, &tree).unwrap();
    sync_trail(&env, &two, "two");
    sync_trail(&env, &one, "one");
    assert_eq!(view(&one).others, vec![("two".to_string(), Verdict::Same)]);
    write(&two, "People/Ada.md", "---\ntype: person\n---\nAda, new\n");
    sync_trail(&env, &two, "two");
    sync_trail(&env, &one, "one");
    assert_eq!(view(&one).others, vec![("two".to_string(), Verdict::Theirs)]);
    assert_eq!(view(&two).others, vec![("one".to_string(), Verdict::Mine)]);
    let found = differing(&one).unwrap().unwrap();
    assert_eq!(found.notes, vec![(std::path::PathBuf::from("People").join("Ada.md"), "two".to_string(), Verdict::Theirs)]);
    assert_eq!(found.elsewhere, 0);
    assert!(status(&one).unwrap() == Status { on: true, newer_key: false, files: true });
    assert_eq!(read(&one, "People/Ada.md"), ADA, "the trail changes no note");
    stop(&one, &TreeLock::for_vault(&one), true).unwrap();
    assert!(code_of(&one).unwrap().is_none());
    assert_eq!(files(&one).len(), 1, "the other device's file stays");
}

// spec: SYNC-220
#[test]
fn sync_220_a_sync_with_nothing_new_does_not_write_the_file_again() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-quiet");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    create(&v, &TreeLock::for_vault(&v)).unwrap();
    sync_trail(&env, &v, "one");
    let name = files(&v).remove(0);
    let before = crate::fsutil::read(store::folder(&v).join(&name)).unwrap();
    let r = sync_trail(&env, &v, "one");
    assert_eq!(r.committed, 0);
    assert_eq!(crate::fsutil::read(store::folder(&v).join(&name)).unwrap(), before);
}

// spec: SYNC-217
#[test]
fn sync_217_an_own_file_that_does_not_open_is_left_and_a_new_id_is_taken() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-damaged");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    create(&v, &TreeLock::for_vault(&v)).unwrap();
    sync_trail(&env, &v, "one");
    let name = files(&v).remove(0);
    write(&v, &format!("{FOLDER}/{name}"), "damaged");
    sync_trail(&env, &v, "one");
    assert_eq!(files(&v).len(), 2);
    assert_eq!(read(&v, &format!("{FOLDER}/{name}")), "damaged");
}

// spec: SYNC-217
#[test]
fn sync_217_an_older_key_writes_nothing_and_says_so() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-stale");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    let (old, _) = create(&v, &TreeLock::for_vault(&v)).unwrap();
    sync_trail(&env, &v, "one");
    create(&v, &TreeLock::for_vault(&v)).unwrap();
    sync_trail(&env, &v, "one");
    // a device that was not told of the new key
    let id = crate::git::history::vault_id(&v).unwrap();
    let place = Place::of(id, &v);
    let mut local = Local::load(&place.state).unwrap();
    local.generation = 1;
    local.save(&place.state).unwrap();
    keep::save(&place.id, &place.keys, &old).unwrap();
    let before = files(&v);
    write(&v, "People/Ada.md", "changed\n");
    assert!(sync_trail(&env, &v, "one").trail_stale);
    assert_eq!(files(&v), before);
}

// spec: SYNC-226
#[test]
fn sync_226_a_text_file_below_the_trail_is_held_and_cannot_be_approved() {
    let env = Env::new("trail-guard");
    let remote = env.bare();
    let v = env.vault("one", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, ".shale/trail/0123456789abcdef.trail", "text\n");
    write(&v, ".shale/trail/readme.md", "text\n");
    let tree = TreeLock::for_vault(&v);
    let r = sync(&env.git, &v, &env.opts("one"), &tree).unwrap();
    assert!(r.pushed);
    assert_eq!(r.blocked.len(), 2);
    assert!(r.blocked.iter().all(|f| f.why == crate::git::guard::Why::NotATrail && !crate::git::guard::excludable(f)));
    crate::git::guard::approve(&tree.hold(), &v, &r.blocked).unwrap();
    assert_eq!(sync(&env.git, &v, &env.opts("one"), &tree).unwrap().blocked.len(), 2, "it cannot be approved");
}

// spec: SYNC-226
#[test]
fn sync_226_a_trail_that_fails_does_not_stop_the_sync() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-fails");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    create(&v, &TreeLock::for_vault(&v)).unwrap();
    // a file where the folder should be
    write(&v, ".shale/trail", "x");
    write(&v, "Note.md", "a note\n");
    let r = sync_trail(&env, &v, "one");
    assert!(r.trail_problem.is_some_and(|p| !p.contains("Ada")));
    assert!(r.committed > 0);
}

// spec: SYNC-217
#[test]
fn sync_217_a_key_that_could_not_be_kept_changes_neither_the_file_nor_the_generation() {
    let _keyring = crate::secrets::isolated_keyring();
    crate::secrets::pretend_no_keyring(true);
    let env = Env::new("trail-unkept");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    let tree = TreeLock::for_vault(&v);
    create(&v, &tree).unwrap();
    sync_trail(&env, &v, "one");
    let name = files(&v).remove(0);
    let before = crate::fsutil::read(store::folder(&v).join(&name)).unwrap();
    // the key file cannot be replaced: a folder is in its place while the new key is kept
    let key_file = Place::existing(&v).unwrap().keys.join("key");
    let old = crate::fsutil::read(&key_file).unwrap();
    // (the state is written first, then the key)
    let armed = shale_fsio::fault::arm(shale_fsio::fault::Step::Rename, 1, shale_fsio::fault::Fault::Error);
    let made = create(&v, &tree);
    drop(armed);
    assert!(made.is_err());
    assert_eq!(crate::fsutil::read(&key_file).unwrap(), old);
    assert_eq!(crate::fsutil::read(store::folder(&v).join(&name)).unwrap(), before, "the file is still under the key that is kept");
    write(&v, "People/Ada.md", "---\ntype: person\n---\nAda, later\n");
    let r = sync_trail(&env, &v, "one");
    assert!(!r.trail_stale && r.trail_problem.is_none(), "{r:?}");
    assert_eq!(status(&v).unwrap(), Status { on: true, newer_key: false, files: true });
    assert_eq!(files(&v).len(), 1);
    let kept = keys_of(code_of(&v).unwrap().unwrap().expose()).ok().unwrap();
    assert_eq!(store::read(&v, &kept).unwrap().newest(), 1, "the generation did not run ahead of the key");
    crate::secrets::pretend_no_keyring(false);
}

// spec: SYNC-217
#[test]
fn sync_217_a_new_key_whose_file_was_not_written_heals_at_the_next_sync() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-half");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    let tree = TreeLock::for_vault(&v);
    create(&v, &tree).unwrap();
    sync_trail(&env, &v, "one");
    let name = files(&v).remove(0);
    let path = store::folder(&v).join(&name);
    let old = crate::fsutil::read(&path).unwrap();
    // as if stopped between keeping the new key and writing the file
    create(&v, &tree).unwrap();
    crate::fsutil::write_atomic(&path, &old).unwrap();
    sync_trail(&env, &v, "one");
    assert_eq!(view(&v).lines.iter().map(|l| l.first).collect::<Vec<_>>(), [true], "listed again under the new key");
    assert!(!status(&v).unwrap().newer_key);
}

// spec: SYNC-217
#[test]
fn sync_217_an_own_file_that_is_gone_or_damaged_lists_every_note_again() {
    let _keyring = crate::secrets::isolated_keyring();
    let env = Env::new("trail-again");
    let remote = env.bare();
    let v = vault(&env, "one", &remote);
    create(&v, &TreeLock::for_vault(&v)).unwrap();
    sync_trail(&env, &v, "one");
    for damage in [false, true] {
        let name = files(&v).into_iter().find(|n| view_of_file(&v, n)).unwrap();
        let path = store::folder(&v).join(&name);
        match damage {
            false => std::fs::remove_file(&path).unwrap(),
            true => crate::fsutil::write_atomic(&path, b"damaged").unwrap(),
        }
        sync_trail(&env, &v, "one");
        assert_eq!(view(&v).lines.iter().map(|l| l.first).collect::<Vec<_>>(), [true], "damage: {damage}");
    }
}

/// The file opens (a damaged one that was left has no shape).
fn view_of_file(v: &Path, name: &str) -> bool {
    crate::fsutil::read(store::folder(v).join(name)).is_ok_and(|b| crate::git::trail_file::shaped(&b))
}
