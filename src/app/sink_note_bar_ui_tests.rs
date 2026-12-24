//! The note bar of a sink in the window (XWIKI-103 to XWIKI-109, #1174, #1175), headless: the bar of a note the sink takes and no bar for another, "Open page"
//! only for an address on the server's own origin, "Update cookie" with the manifest's words and a pasted `Set-Cookie` line cleaned before it is kept.

use crate::addon_xwiki::kit::{addons_in, ADDON, SINK};
use crate::app::{Options, ShaleApp};
use crate::push_status::model::{self, Entry, State, Status};
use crate::sinks::writeback;
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{vec2, Event, PointerButton};
use std::path::Path;

/// The XWiki sink is on, its home folder is `Wiki`, every note is chosen, the login is the cookie, and the server is this computer (nothing is sent).
const SETTINGS: &str = "{\"version\": 1, \"sinks\": {\"xwiki\": {\"push\": {\"enabled\": true, \"url\": \"http://127.0.0.1:1\", \"login\": \"cookie\", \"home\": \"Wiki\", \"rules\": {\"all_notes\": true}}}}}";

const FILES: &[(&str, &str)] = &[
    ("Wiki/Edited.md", "# Edited\n\nsecond\n"),
    ("Wiki/Theirs.md", "# Theirs\n\nchanged in the wiki\n"),
    ("Outside.md", "# Outside\n\nnot in the home folder\n"),
    ("Elsewhere.md", "---\nxwiki: false\n---\n# Elsewhere\n\nhas the property, not in the home folder\n"),
];

fn entry(key: &str, state: State, sent: Option<&str>, url: Option<&str>) -> Entry {
    Entry { entry: key.into(), state, sent: sent.map(str::to_string), text: String::new(), url: url.map(str::to_string) }
}

/// A window on a vault with the XWiki add-on installed and the status of a last push: `Edited` changed since it, with an address on the server;
/// `Theirs` refused, with an address on another host.
fn window(tag: &str, settings: &str) -> (test_dir::TestDir, ShaleApp, Headless) {
    let marks = settings.contains("\"enabled\": true");
    let d = test_dir::TestDir::new(tag);
    let root = d.join("vault");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join(".shale").join("settings.json"), settings).unwrap();
    for (rel, text) in FILES {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let entries = vec![entry("Wiki/Edited.md", State::InSync, Some("an older hash"), Some("http://127.0.0.1:1/bin/view/Wiki/Edited/")), entry("Wiki/Theirs.md", State::Refused, None, Some("https://evil.example.org/bin/view/Wiki/Theirs/"))];
    model::write(&writeback::status_path(&root, ADDON, SINK), &Status { at: crate::time::now() - 90, entries }).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root), view: None, keys: None }, false);
    app.addons_app = addons_in(&d).0;
    app.cfg.enabled_addons = vec![ADDON.to_string()];
    // the clock of the marks is the test's own: no real second is waited for (DEV-130)
    app.sink_marks.clock = Some(0.0);
    let mut hl = Headless::new();
    hl.set_size(vec2(1500.0, 1200.0));
    hl.settle(&mut app);
    // with the sink off there are no marks to wait for
    if marks {
        poll_until("the marks of the file list", || {
            hl.frame(&mut app, vec![]);
            !app.tree.marks.is_empty()
        });
    }
    hl.settle(&mut app);
    (d, app, hl)
}

fn open(app: &mut ShaleApp, hl: &mut Headless, note: &str) {
    app.open(Path::new(note), false);
    hl.settle(app);
    hl.frames(app, 4);
}

fn painted(hl: &Headless, what: &str) -> bool {
    hl.text.iter().any(|(t, _)| t == what)
}

fn shows(hl: &Headless, part: &str) -> bool {
    hl.text.iter().any(|(t, _)| t.contains(part))
}

fn click(app: &mut ShaleApp, hl: &mut Headless, what: &str) {
    let found = hl.text.iter().rev().find(|(t, _)| t == what);
    let p = found.map(|(_, p)| *p + vec2(6.0, 6.0)).unwrap_or_else(|| panic!("{what:?} is not painted: {:?}", hl.text));
    hl.click(app, p, PointerButton::Primary);
    hl.frames(app, 4);
}

// spec: XWIKI-103, XWIKI-105
#[test]
fn xwiki_103_a_note_the_sink_takes_has_the_bar_and_a_note_outside_the_home_folder_or_a_sink_that_is_off_has_none() {
    let (_d, mut app, mut hl) = window("sink-bar-103", SETTINGS);
    open(&mut app, &mut hl, "Wiki/Edited.md");
    assert!(painted(&hl, "XWiki") && painted(&hl, "Check the connection"), "the bar of a note in the home folder: {:?}", hl.text);
    assert!(painted(&hl, "M"), "with the letter of its state: {:?}", hl.text);
    // XWIKI-105: "Check the connection" is the sink's check (the server of the test is not there: the answer is the failure, and it is shown in the bar)
    click(&mut app, &mut hl, "Check the connection");
    let key = crate::extension::sink::state::key_of(ADDON, SINK);
    poll_until("the check of the sink", || {
        hl.frame(&mut app, vec![]);
        app.addons_app.sinks.checked.contains_key(&key)
    });
    open(&mut app, &mut hl, "Outside.md");
    assert!(!painted(&hl, "Check the connection"), "a note outside the home folder has no bar: {:?}", hl.text);
    // the sink off for this vault: no bar for a note of the home folder either
    let off = SETTINGS.replace("\"enabled\": true", "\"enabled\": false");
    let (_d2, mut app, mut hl) = window("sink-bar-103-off", &off);
    open(&mut app, &mut hl, "Wiki/Edited.md");
    assert!(!painted(&hl, "Check the connection"), "{:?}", hl.text);
}

// spec: XWIKI-106
#[test]
fn xwiki_106_open_page_is_offered_for_an_address_on_the_servers_origin_and_not_for_another_host() {
    let (_d, mut app, mut hl) = window("sink-bar-106", SETTINGS);
    open(&mut app, &mut hl, "Wiki/Edited.md");
    assert!(painted(&hl, "Open page"), "the page on the server's own origin: {:?}", hl.text);
    open(&mut app, &mut hl, "Wiki/Theirs.md");
    assert!(painted(&hl, "Check the connection"), "the bar is there: {:?}", hl.text);
    assert!(!painted(&hl, "Open page"), "an address on another host is dropped: {:?}", hl.text);
}

// spec: XWIKI-107, XWIKI-108, XWIKI-109
#[test]
fn xwiki_107_update_cookie_asks_with_the_manifests_words_and_keeps_a_pasted_set_cookie_line_cleaned() {
    let (_d, mut app, mut hl) = window("sink-bar-107", SETTINGS);
    open(&mut app, &mut hl, "Wiki/Edited.md");
    click(&mut app, &mut hl, "Update cookie");
    assert!(painted(&hl, "Paste the session cookie from your browser"), "the dialog is open: {:?}", hl.text);
    assert!(shows(&hl, "copy the value of JSESSIONID"), "the words are the manifest's: {:?}", hl.text);
    // the field takes the paste; a whole `Set-Cookie` line is cleaned of its attributes before it is kept
    click(&mut app, &mut hl, "cookie value");
    hl.frame(&mut app, vec![Event::Text("JSESSIONID=abc123; Path=/xwiki; Secure; HttpOnly".into())]);
    hl.frames(&mut app, 3);
    click(&mut app, &mut hl, "Save and check");
    let kept = crate::secrets::addon_secret(ADDON, SINK, "cookie").expect("the cookie is in the keyring");
    assert_eq!(kept.expose(), "JSESSIONID=abc123", "the attributes are not kept");
    // XWIKI-108: the check ran at once (the server of the test is not there, so it says so); the field was emptied
    poll_until("the check of the stored cookie", || {
        hl.frame(&mut app, vec![]);
        shows(&hl, "did not work") || shows(&hl, "Checked at")
    });
    assert!(!hl.text.iter().any(|(t, _)| t.contains("abc123")), "the cookie is never painted: {:?}", hl.text);
}

// spec: XWIKI-157
#[test]
fn xwiki_157_a_note_with_the_property_outside_the_home_folder_says_so_and_moves_into_it() {
    let (d, mut app, mut hl) = window("sink-bar-157", SETTINGS);
    let with_key = |name: &str, text: &str| std::fs::write(d.join("vault").join(name), text).unwrap();
    with_key("Keyed.md", "---\nxwiki: true\n---\n# Keyed\n");
    with_key("Plain.md", "# Plain\n");
    app.vault.as_mut().unwrap().rescan();
    // the property, true or false, and the note outside the home folder
    open(&mut app, &mut hl, "Keyed.md");
    assert!(painted(&hl, "Outside the home folder, not published") && painted(&hl, "Move into the home folder"), "{:?}", hl.text);
    assert!(!painted(&hl, "Check the connection"), "the bar of a note that is published is another one: {:?}", hl.text);
    // a note without the property has no bar at all
    open(&mut app, &mut hl, "Plain.md");
    assert!(!painted(&hl, "Outside the home folder, not published"), "{:?}", hl.text);
    // the button moves the note into the home folder (and the note keeps its key, XWIKI-148)
    open(&mut app, &mut hl, "Keyed.md");
    click(&mut app, &mut hl, "Move into the home folder");
    app.finish_move_job();
    assert!(d.join("vault").join("Wiki").join("Keyed.md").is_file() && !d.join("vault").join("Keyed.md").exists(), "the note is in the home folder now");
    assert!(std::fs::read_to_string(d.join("vault").join("Wiki").join("Keyed.md")).unwrap().contains("xwiki: true"), "it keeps its key");
    hl.frames(&mut app, 4);
    assert!(!painted(&hl, "Outside the home folder, not published"), "{:?}", hl.text);
}

// spec: XWIKI-162
#[test]
fn xwiki_162_with_one_home_the_note_moves_at_once_with_several_the_person_picks_the_home() {
    // one home: the button moves the note there at once
    let (d, mut app, mut hl) = window("sink-bar-162-one", SETTINGS);
    std::fs::write(d.join("vault").join("Keyed.md"), "---\nxwiki: true\n---\n# Keyed\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    open(&mut app, &mut hl, "Keyed.md");
    click(&mut app, &mut hl, "Move into the home folder");
    app.finish_move_job();
    assert!(d.join("vault").join("Wiki").join("Keyed.md").is_file(), "one home: moved at once");
    // two homes: the button shows the list of the homes with their targets, and the note goes into the one chosen
    let many = SETTINGS.replace("\"home\": \"Wiki\"", "\"homes\": [{\"home\": \"Wiki\", \"space\": \"Docs / Wiki\"}, {\"home\": \"Team\", \"space\": \"Docs / Team\"}]");
    let (d, mut app, mut hl) = window("sink-bar-162-many", &many);
    let vault = d.join("vault");
    std::fs::create_dir_all(vault.join("Team")).unwrap();
    std::fs::write(vault.join("Keyed.md"), "---\nxwiki: true\n---\n# Keyed\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    open(&mut app, &mut hl, "Keyed.md");
    assert!(painted(&hl, "Outside the home folder, not published"), "{:?}", hl.text);
    click(&mut app, &mut hl, "Move into the home folder");
    assert!(vault.join("Keyed.md").is_file(), "nothing moved yet: the person picks");
    assert!(painted(&hl, "Wiki → Docs / Wiki") && painted(&hl, "Team → Docs / Team"), "the homes with their targets: {:?}", hl.text);
    click(&mut app, &mut hl, "Team → Docs / Team");
    app.finish_move_job();
    assert!(vault.join("Team").join("Keyed.md").is_file() && !vault.join("Keyed.md").exists(), "moved into the chosen home");
    assert!(std::fs::read_to_string(vault.join("Team").join("Keyed.md")).unwrap().contains("xwiki: true"), "it keeps its key");
}

// spec: XWIKI-104, XWIKI-179
#[test]
fn xwiki_104_the_publish_this_note_button_of_the_strip_starts_a_push_of_the_sink() {
    let (_d, mut app, mut hl) = window("sink-bar-104", SETTINGS);
    open(&mut app, &mut hl, "Wiki/Edited.md");
    assert!(painted(&hl, "Publish this note"), "{:?}", hl.text);
    click(&mut app, &mut hl, "Publish this note");
    // the window before publishing comes first (XWIKI-179): its button starts the push
    poll_until("the window before publishing", || {
        hl.frame(&mut app, vec![]);
        painted(&hl, "Publish 1 page")
    });
    click(&mut app, &mut hl, "Publish 1 page");
    let key = crate::extension::sink::state::key_of(ADDON, SINK);
    // the server of the test is not there: the push ends with its failure, which is the proof that the job was started (what it sends: `addon_xwiki::start_tests`)
    poll_until("the push of the sink", || {
        hl.frame(&mut app, vec![]);
        app.addons_app.sinks.last.contains_key(&key)
    });
}

// spec: XWIKI-158
#[test]
fn xwiki_158_the_file_list_marks_a_note_with_the_property_outside_the_home_folder_and_a_note_without_it_has_no_mark() {
    use crate::push_status::marks::Mark;
    let (_d, app, _hl) = window("sink-bar-158", SETTINGS);
    let marks = &app.tree.marks;
    assert_eq!(marks.notes.get(Path::new("Elsewhere.md")).map(|n| n.mark), Some(Mark::Outside), "the property, true or false, outside the home folder");
    assert_eq!(marks.note_hint(Path::new("Elsewhere.md")).as_deref(), Some("Outside the home folder, not published"));
    assert!(!marks.notes.contains_key(Path::new("Outside.md")), "a note without the property and outside the home folder shows nothing");
    assert_eq!(marks.notes.get(Path::new("Wiki/Edited.md")).map(|n| n.mark), Some(Mark::Changed), "the notes of the home folder keep their marks");
}
