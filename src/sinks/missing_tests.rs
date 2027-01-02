//! XWIKI-193: a file that a note still shows and that is away (its folder is empty, the file cannot be read) is told to the helper as one that stays, so
//! that it is never deleted on the target, and the result names it.

use super::choose::{build_with, Built, Docs};
use super::choose_tests::{decl, keys, no_render, rules, vault_of};
use super::plan::HashCache;
use crate::git::drives::{self, testing as drive};
use crate::vault::unread_folders::testing;
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use serde_json::json;
use shale_source_protocol::{EntryKind, SinkHeld};
use test_dir::TestDir;

const NOTE: &str = "# A\n\n![[z_media/plan.pdf]]\n\n![a picture](z_media/pic.png)\n\n[[Not written yet]] [[Version 1.2]] [web](https://example.org/x.png)\n";

fn plan_of(vault: &Vault, blocks: bool) -> Built {
    let d = if blocks { json!({ "note_form": "blocks" }) } else { json!({}) };
    let docs = Docs { make: Some(&crate::sink_doc::make_json), render_version: "", overlay: None };
    build_with(vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(d), &no_render, docs, &mut HashCache::default()).unwrap()
}

fn held(note: &str, files: &[&str]) -> SinkHeld {
    SinkHeld { note: note.into(), files: files.iter().map(|f| (*f).to_string()).collect() }
}

// spec: XWIKI-193, EXT-200
// the break: in `build_pass` (choose.rs) leave out the loop over `missing`: nothing is held, and the helper deletes both files on the server
#[test]
fn xwiki_193_the_files_of_a_folder_that_is_away_are_told_as_files_that_stay_and_a_link_to_no_file_is_not() {
    let dir = TestDir::new("sinks-missing");
    let vault = vault_of(&dir, &[("A.md", NOTE), ("z_media/plan.pdf", "pdf"), ("z_media/pic.png", "png")]);
    for blocks in [true, false] {
        let there = plan_of(&vault, blocks);
        assert_eq!((keys(&there).len(), there.plan.held.len()), (3, 0), "blocks {blocks}: {:?}", there.warnings);
    }
    // the drive with the media is away: an empty folder is at its place
    std::fs::remove_dir_all(dir.join("z_media")).unwrap();
    std::fs::create_dir(dir.join("z_media")).unwrap();
    let vault = Vault::open(&dir).unwrap();
    for blocks in [true, false] {
        let away = plan_of(&vault, blocks);
        assert_eq!(keys(&away), [("A.md".to_string(), EntryKind::Note)], "blocks {blocks}");
        assert_eq!(away.plan.held, [held("A.md", &["z_media/pic.png", "z_media/plan.pdf"])], "blocks {blocks}");
        for file in ["pic.png", "plan.pdf"] {
            let said = format!("A.md: z_media/{file} is not sent: it is not in the vault now");
            assert_eq!(away.warnings.iter().filter(|w| **w == said).count(), 1, "blocks {blocks}: {:?}", away.warnings);
        }
        assert!(away.warnings.iter().all(|w| !w.contains("Version") && !w.contains("written yet") && !w.contains("example.org")), "{:?}", away.warnings);
    }
}

// spec: XWIKI-193
// the break: in `file_entries` (choose.rs) leave out `seen.remove(target)`: the file is held for the first note only, and deleted on the page of the second
#[test]
fn xwiki_193_a_file_that_goes_before_it_is_read_stays_on_the_page_of_every_note_that_shows_it() {
    let dir = TestDir::new("sinks-missing-read");
    let vault = vault_of(&dir, &[("A.md", "![[pic.png]]\n![[f.svg]]\n![[pic.png]]\n"), ("B.md", "![[pic.png]]\n![[f.svg]]\n"), ("pic.png", "png"), ("f.svg", "<svg/>")]);
    // the index still has it
    std::fs::remove_file(dir.join("pic.png")).unwrap();
    std::fs::remove_file(dir.join("f.svg")).unwrap();
    for blocks in [true, false] {
        let built = plan_of(&vault, blocks);
        assert_eq!(built.plan.held, [held("A.md", &["f.svg", "pic.png"]), held("B.md", &["f.svg", "pic.png"])], "blocks {blocks}: {:?}", built.warnings);
        for file in ["f.svg", "pic.png"] {
            assert_eq!(built.warnings.iter().filter(|w| w.contains(&format!("{file} is not sent: "))).count(), 2, "{:?}", built.warnings);
        }
    }
}

// spec: XWIKI-193
// the break: let `names_a_file` (missing.rs) take endings of at most five letters again: the `.drawio` file is not held, and the helper deletes it
#[test]
fn xwiki_193_a_missing_file_with_a_long_ending_is_held_and_a_link_without_an_ending_is_not() {
    let dir = TestDir::new("sinks-missing-long-ending");
    let note = "![[z_media/net.drawio]]\n[[Version 1.2]] [[Not written yet]] [[z_media/LICENSE]]\n";
    let vault = vault_of(&dir, &[("A.md", note), ("z_media/net.drawio", "<mxfile/>")]);
    for blocks in [true, false] {
        let there = plan_of(&vault, blocks);
        assert_eq!((keys(&there).len(), there.plan.held.len()), (2, 0), "blocks {blocks}: {:?}", there.warnings);
    }
    std::fs::remove_file(dir.join("z_media/net.drawio")).unwrap();
    let vault = Vault::open(&dir).unwrap();
    for blocks in [true, false] {
        let away = plan_of(&vault, blocks);
        assert_eq!(away.plan.held, [held("A.md", &["z_media/net.drawio"])], "blocks {blocks}: {:?}", away.warnings);
        let said = "A.md: z_media/net.drawio is not sent: it is not in the vault now";
        assert_eq!(away.warnings.iter().filter(|w| *w == said).count(), 1, "blocks {blocks}: {:?}", away.warnings);
    }
}

// spec: DATA-063
// the break: take `unread_folders::refuse` out of `build_with` (choose.rs): the plan is made without the notes of `Team`
#[test]
fn data_063_no_plan_is_made_while_a_folder_of_the_vault_cannot_be_read() {
    let dir = TestDir::new("sinks-unread-folder");
    let vault = vault_of(&dir, &[("A.md", "a\n"), ("Team/B.md", "b\n")]);
    let build = || build_with(&vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(json!({})), &no_render, Docs::default(), &mut HashCache::default());
    testing::fail(Some((&dir.join("Team"), std::io::ErrorKind::TimedOut)));
    let stopped = build().err();
    testing::fail(Some((&dir.join("Team"), std::io::ErrorKind::PermissionDenied)));
    let said = build().unwrap().warnings;
    testing::fail(None);
    assert!(stopped.unwrap().contains("the folder \"Team\" cannot be read now"));
    assert!(said.iter().any(|w| w.contains("the folder \"Team\" may not be read")), "{said:?}");
    build().unwrap();
}

// spec: XWIKI-193, SYNC-264
// the break: take `drives::check` out of `build_with` (choose.rs): the plan is made without the note of `Team`
#[test]
fn xwiki_193_no_plan_is_made_while_a_drive_inside_the_vault_is_away() {
    let dir = TestDir::new("sinks-drive-away");
    let vault = vault_of(&dir, &[("A.md", "a\n"), ("Team/B.md", "b\n")]);
    let team = dir.join("Team");
    drive::mount(&team);
    drives::note_listed(&dir, || Ok(b"A.md\0Team/B.md\0".to_vec())).unwrap();
    let build = || build_with(&vault, &VaultSettings::default(), &rules(|r| r.all_notes = true), &decl(json!({})), &no_render, Docs::default(), &mut HashCache::default());
    build().unwrap();
    drive::unmount(&team);
    let stopped = build().err();
    assert!(stopped.as_deref().is_some_and(|why| why.contains("the folder \"Team\"")), "{stopped:?}");
}
