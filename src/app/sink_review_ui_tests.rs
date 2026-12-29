//! The window before a push of a sink in the app (XWIKI-179, XWIKI-181, XWIKI-186, XWIKI-189), headless: it opens for a link that would be plain text, and Cancel and
//! Escape leave the vault, the sinks' results and the push exactly as they were. The review runs the real add-on in process against an address that nothing listens on, so
//! it fails and the window says so.

use crate::addon_xwiki::kit::{addons_in, ADDON};
use crate::app::{Options, ShaleApp};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{vec2, Event, Key, Modifiers, PointerButton};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SETTINGS: &str = "{\"version\": 1, \"sinks\": {\"xwiki\": {\"push\": {\"enabled\": true, \"url\": \"http://127.0.0.1:1\", \"login\": \"cookie\", \"home\": \"Wiki\", \"rules\": {\"all_notes\": true}}}}}";

const FILES: &[(&str, &str)] = &[("Wiki/Edited.md", "# Edited\n\nsee [[Outside]]\n"), ("Outside.md", "# Outside\n\nnot in the home folder\n")];

fn window(tag: &str) -> (test_dir::TestDir, ShaleApp, Headless, PathBuf) {
    let d = test_dir::TestDir::new(tag);
    let root = d.join("vault");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join(".shale").join("settings.json"), SETTINGS).unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.clone()), view: None, keys: None }, false);
    app.addons_app = addons_in(&d).0;
    app.cfg.enabled_addons = vec![ADDON.to_string()];
    app.sink_marks.clock = Some(0.0);
    let mut hl = Headless::new_held();
    hl.set_size(vec2(1500.0, 1200.0));
    hl.settle(&mut app);
    poll_until("the marks of the file list", || {
        hl.frame(&mut app, vec![]);
        !app.tree.marks.is_empty()
    });
    hl.settle(&mut app);
    (d, app, hl, root)
}

/// Every file of the vault by path and bytes: what Cancel must leave as it was.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if !p.starts_with(root.join(".shale").join("sinks")) {
                out.insert(p.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn painted(hl: &Headless, part: &str) -> bool {
    hl.text.iter().any(|(t, _)| t.contains(part))
}

fn click(app: &mut ShaleApp, hl: &mut Headless, what: &str) {
    let found = hl.text.iter().rev().find(|(t, _)| t == what).map(|(_, p)| *p + vec2(6.0, 6.0));
    hl.click(app, found.unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", hl.text)), PointerButton::Primary);
    hl.frames(app, 4);
}

fn opened(app: &mut ShaleApp, hl: &mut Headless) {
    app.open(Path::new("Wiki/Edited.md"), false);
    hl.settle(app);
    hl.frames(app, 4);
    click(app, hl, "Publish this note");
    poll_until("the window before publishing", || {
        hl.frame(app, vec![]);
        painted(hl, "Before publishing")
    });
}

// spec: XWIKI-179, XWIKI-181, XWIKI-186, XWIKI-189
#[test]
fn xwiki_179_a_link_that_would_be_plain_text_opens_the_window_and_the_failed_review_says_so_and_offers_no_overwrite() {
    let (_d, mut app, mut hl, _root) = window("sink-review-opens");
    opened(&mut app, &mut hl);
    assert!(painted(&hl, "published as plain text, without a link"), "{:?}", hl.text);
    assert!(painted(&hl, "The review could not be made"), "{:?}", hl.text);
    assert!(!painted(&hl, "Overwrite "), "no overwrite is offered without a review: {:?}", hl.text);
    assert!(painted(&hl, "Publish 1 page") && painted(&hl, "Cancel"));
    assert!(app.addons_app.sinks.pushing("xwiki/push").is_none(), "nothing is pushed until the person says so");
}

// spec: DATA-040, XWIKI-184
#[test]
fn data_040_a_review_reads_again_after_a_holder() {
    let (_d, mut app, mut hl, root) = window("sink-review-one-state");
    let reads = crate::one_state::holder_in_the_middle(&root, "Outside.md");
    opened(&mut app, &mut hl);
    poll_until("the second reading of the review", || {
        hl.frame(&mut app, vec![]);
        reads.load(std::sync::atomic::Ordering::SeqCst) == 2 && painted(&hl, "The review could not be made")
    });
}

// spec: XWIKI-179, XWIKI-189
#[test]
fn xwiki_179_cancel_and_escape_leave_the_vault_the_results_and_the_push_as_they_were() {
    for how in ["Cancel", "Escape"] {
        let (_d, mut app, mut hl, root) = window(&format!("sink-review-{how}"));
        opened(&mut app, &mut hl);
        let before = files(&root);
        if how == "Cancel" {
            click(&mut app, &mut hl, "Cancel");
        } else {
            for pressed in [true, false] {
                hl.frame(&mut app, vec![Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
            }
            hl.frames(&mut app, 4);
        }
        assert!(app.sink_marks.review.is_none(), "{how}: the window is gone");
        assert_eq!(files(&root), before, "{how}: not a note, not a setting, not a mark was written");
        assert!(app.addons_app.sinks.pushing("xwiki/push").is_none() && app.addons_app.sinks.last.is_empty(), "{how}: no push was started");
    }
}

// spec: XWIKI-182, XWIKI-189
#[test]
fn xwiki_182_a_mark_that_cannot_be_written_stops_at_that_note_names_it_and_leaves_the_others_as_they_are() {
    let (_d, mut app, mut hl, root) = window("sink-review-marks");
    for n in ["A", "B", "C"] {
        std::fs::write(root.join(format!("Wiki/{n}.md")), format!("# {n}\n")).unwrap();
    }
    app.vault.as_mut().unwrap().rescan();
    hl.frames(&mut app, 4);
    // B changes on the disk behind the window's back: the edit goes on from the text the window knew, and a note that is not that text is not written
    std::fs::write(root.join("Wiki/B.md"), "# B\n\nsomebody else wrote this\n").unwrap();
    let keys: Vec<String> = ["Wiki/A.md", "Wiki/B.md", "Wiki/C.md"].iter().map(|k| k.to_string()).collect();
    let why = app.mark_notes(&keys, "xwiki").unwrap_err();
    assert!(why.contains("Wiki/B.md") && why.contains("marked before it") && why.contains("Wiki/A.md"), "{why}");
    let read = |n: &str| std::fs::read_to_string(root.join(format!("Wiki/{n}.md"))).unwrap();
    assert!(read("A").contains("xwiki: true"), "the mark before it is an edit that stays");
    assert_eq!(read("B"), "# B\n\nsomebody else wrote this\n", "the note that changed is as it was written by the other");
    assert_eq!(read("C"), "# C\n", "the one after it was not touched");
    assert!(app.addons_app.sinks.pushing("xwiki/push").is_none());
}

// spec: XWIKI-182, XWIKI-189
#[test]
fn xwiki_182_every_note_is_checked_before_the_first_is_written_so_one_that_cannot_be_marked_marks_none() {
    let (_d, mut app, mut hl, root) = window("sink-review-precheck");
    std::fs::write(root.join("Wiki/A.md"), "# A\n").unwrap();
    std::fs::write(root.join("Wiki/B.md"), "---\nxwiki: maybe\n---\n# B\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    hl.frames(&mut app, 4);
    let keys = vec!["Wiki/A.md".to_string(), "Wiki/B.md".to_string()];
    let why = app.mark_notes(&keys, "xwiki").unwrap_err();
    assert!(why.contains("Wiki/B.md") && why.contains("nothing was marked"), "{why}");
    assert_eq!(std::fs::read_to_string(root.join("Wiki/A.md")).unwrap(), "# A\n", "A is not marked either");
}

// spec: XWIKI-184, XWIKI-189
#[test]
fn xwiki_184_a_window_for_another_vault_or_other_settings_of_the_sink_is_closed_and_writes_nothing() {
    let (_d, mut app, mut hl, root) = window("sink-review-world");
    opened(&mut app, &mut hl);
    let before = files(&root);
    // the sink's address changes while the window is open: what was confirmed was for another wiki
    let mut mine = crate::sinks::settings::read(&app.vdata.settings, "xwiki", "push");
    mine.values.insert("url".into(), serde_json::json!("http://127.0.0.1:2"));
    crate::sinks::settings::write(&mut app.vdata.settings, "xwiki", "push", &mine);
    hl.frames(&mut app, 3);
    assert!(app.sink_marks.review.is_none(), "the window is gone");
    assert!(app.addons_app.sinks.pushing("xwiki/push").is_none() && app.addons_app.sinks.last.is_empty());
    assert_eq!(files(&root), before, "not a note was written");
}

// spec: XWIKI-184, XWIKI-189
#[test]
fn xwiki_184_typed_and_not_saved_text_is_written_before_the_review_so_the_push_does_not_find_it_changed() {
    let (_d, mut app, mut hl, root) = window("sink-review-unsaved");
    app.open(Path::new("Wiki/Edited.md"), false);
    hl.settle(&mut app);
    app.notes.get_mut(Path::new("Wiki/Edited.md")).expect("open").text = "# Edited\n\nsee [[Outside]], typed now\n".into();
    app.notes.get_mut(Path::new("Wiki/Edited.md")).unwrap().dirty = true;
    click(&mut app, &mut hl, "Publish this note");
    poll_until("the window before publishing", || {
        hl.frame(&mut app, vec![]);
        painted(&hl, "Before publishing")
    });
    assert!(std::fs::read_to_string(root.join("Wiki/Edited.md")).unwrap().contains("typed now"), "written before the review was made from the files");
    assert!(!app.notes.get(Path::new("Wiki/Edited.md")).unwrap().dirty);
}

// spec: XWIKI-186
#[test]
fn xwiki_186_a_note_that_could_not_be_read_says_nothing_can_be_published_and_does_not_offer_to_publish() {
    let (_d, mut app, mut hl, root) = window("sink-review-unread");
    // the review reads the vault again from its files: a note that Shale cannot read stops every push (DATA-034)
    std::fs::write(root.join("Wiki/Bad.md"), format!("{}\n", crate::vault::PANIC_MARKER)).unwrap();
    opened(&mut app, &mut hl);
    poll_until("the words for a plan that cannot be built", || {
        hl.frame(&mut app, vec![]);
        painted(&hl, "Nothing can be published")
    });
    // the break: map the error of `build_with` to `Failed::Task` in the task of `spawn` (sink_review.rs) and the window says "The review could not be made ... You can still publish"
    assert!(painted(&hl, "Bad.md"), "{:?}", hl.text);
    assert!(!painted(&hl, "You can still publish") && !painted(&hl, "The review could not be made"), "{:?}", hl.text);
    click(&mut app, &mut hl, "Publish 1 page");
    assert!(app.addons_app.sinks.pushing("xwiki/push").is_none() && painted(&hl, "Before publishing"), "the button is off: no push behind it");
}

// spec: XWIKI-179, DATA-036
#[test]
fn xwiki_179_a_dialog_that_holds_text_is_not_replaced_by_the_window_before_publishing_and_stays_open() {
    let (_d, mut app, mut hl, root) = window("sink-review-dialog");
    app.open(Path::new("Wiki/Edited.md"), false);
    hl.settle(&mut app);
    app.modal = Some(super::dialog_text_tests::capture_modal(" typed"));
    hl.frames(&mut app, 2);
    let before = files(&root);
    let told = |app: &ShaleApp| app.toasts.iter().filter(|(t, _)| t.contains("Capture “Todo”")).count();
    app.sink_publish(ADDON, "push", Some(vec!["Wiki/Edited.md".to_string()]));
    // the break: take the `refuse_for_dialog` test out of `sink_publish`
    assert!(app.sink_marks.review.is_none() && matches!(app.modal, Some(super::Modal::Capture(_))), "the window did not open and the dialog stays");
    assert_eq!(told(&app), 1, "{:?}", app.toasts);
    assert_eq!(files(&root), before, "nothing was saved");
    app.sink_overwrite_window(ADDON, "push", vec!["Wiki/Edited.md".to_string()]);
    // the break: take the `refuse_for_dialog` test out of `sink_overwrite_window`
    assert!(app.sink_marks.review.is_none() && matches!(app.modal, Some(super::Modal::Capture(_))));
    assert_eq!(told(&app), 2, "{:?}", app.toasts);
}
