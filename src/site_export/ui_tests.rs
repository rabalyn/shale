//! Settings → Add-ons → Publishing (SITE-051, SITE-058, SITE-064, SITE-065, SITE-067, SITE-072, SITE-074)
//! driven through the whole window, headless: the switch and the page it opens, the count and the
//! list of the chosen notes, the address, the Publish button as a job with its progress, Cancel
//! and its result, who published last, and the question when another vault published to the
//! target. The jobs and git are the real ones; the target is a bare repository in a temporary folder.

use super::job::PUBLISH;
use super::publish::{self, publish_tests::hermetic, Request};
use super::test_support::Fixture;
use crate::app::{Options, SettingsTab, ShaleApp};
use crate::busy::Cancel;
use crate::git::Git;
use crate::publish_rules::lists::Lists;
use crate::ui_test_support::{Headless, HeldClock};
use eframe::egui::PointerButton;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct T {
    app: ShaleApp,
    hl: Headless,
    f: Fixture,
    remote: PathBuf,
    /// The toasts keep until the test looks: a stall of a loaded machine between the wait and the check must not drop one (DEV-058, #1082).
    _clock: HeldClock,
}

fn git_ok(git: &Git, dir: &Path, args: &[&str]) -> String {
    let a: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
    let o = git.run(dir, &a).unwrap();
    assert!(o.ok, "git {args:?}: {}", o.stderr);
    o.text()
}

impl T {
    /// The window on Settings → Add-ons → Publishing of a vault with these notes. `settings`: the `publish`
    /// members of `.shale/settings.json` (the address of the bare repository is `REMOTE` in it).
    fn new(tag: &str, settings: &str, files: &[(&str, &str)]) -> T {
        T::build(tag, settings, files, true)
    }

    /// `confirmed`: this computer already confirmed the address of the settings (SEC-030), as if the person had typed it.
    fn build(tag: &str, settings: &str, files: &[(&str, &str)], confirmed: bool) -> T {
        let clock = HeldClock::new();
        let f = Fixture::new(tag);
        let remote = f.root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git_ok(&hermetic(false), &remote, &["init", "--quiet", "--bare"]);
        if !settings.is_empty() {
            let text = settings.replace("REMOTE", &remote.to_string_lossy());
            f.file(".shale/settings.json", &format!("{{\"version\": 1, \"publish\": {{{text}}}}}"));
        }
        for (path, text) in files {
            f.file(path, text);
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(f.dir.clone()), view: None, keys: None }, false);
        app.sync.git = hermetic(false);
        if let (true, Some((url, branch))) = (confirmed, publish::unconfirmed_target(&f.dir, &app.publish_base()).unwrap()) {
            publish::confirm_target(&f.dir, &app.publish_base(), &url, &branch).unwrap();
        }
        app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::PUBLISHING));
        let mut t = T { app, hl: Headless::new(), f, remote, _clock: clock };
        t.hl.set_size(eframe::egui::Vec2::new(1500.0, 1700.0));
        t.hl.settle(&mut t.app);
        t.hl.frames(&mut t.app, 3);
        t
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
    }

    /// Frames, with a rest between them, until the publish and the look at the target are over.
    fn wait(&mut self) {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            self.hl.frames(&mut self.app, 1);
            if !self.app.publishing.running() {
                self.hl.frames(&mut self.app, 3);
                if !self.app.publishing.running() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the publish did not end");
    }

    fn tip(&self) -> String {
        git_ok(&hermetic(false), &self.remote, &["for-each-ref", "--format=%(objectname)", "refs/heads/site"])
    }
}

const ON: &str = "\"enabled\": true, \"all_notes\": true, \"url\": \"REMOTE\", \"branch\": \"site\"";

// spec: SYNC-165, SEC-030
#[test]
fn sync_165_publishing_says_that_the_files_are_busy_and_starts_nothing_without_the_vaults_id() {
    let mut t = T::build("id-busy", ON, &[("A.md", "a note\n")], false);
    let id = t.f.dir.join(crate::git::history::ID_FILE);
    let _ = std::fs::remove_file(&id);
    // the save before a publish gives up at once: a test never waits out the time limit (DEV-130)
    t.app.sync.tree_wait = Some(Duration::from_millis(50));
    let lock = t.app.sync.tree.try_hold().expect("the files are free");
    t.app.toasts.clear();
    t.app.start_publish(Default::default());
    assert!(!t.app.publishing.running() && t.app.publishing.confirm.is_none() && !id.exists());
    assert!(t.app.toasts.iter().any(|(m, _)| m == crate::git::history::ID_BUSY), "{:?}", t.app.toasts);
    drop(lock);
}

// spec: DATA-039, SITE-065
#[test]
fn data_039_publishing_starts_nothing_while_the_open_notes_cannot_be_saved() {
    let mut t = T::new("unsaved", ON, &[("A.md", "a note\n")]);
    // the save before a publish gives up at once: a test never waits out the time limit (DEV-130)
    t.app.sync.tree_wait = Some(Duration::from_millis(50));
    let note = Path::new("A.md");
    t.app.ensure_buffer(note);
    let doc = t.app.notes.get_mut(note).unwrap();
    doc.text = "a newer note\n".to_string().into();
    doc.dirty = true;
    let lock = t.app.sync.tree.try_hold().expect("the files are free");
    t.app.toasts.clear();
    t.app.start_publish(Default::default());
    assert!(!t.app.publishing.running() && t.app.publishing.confirm.is_none() && t.tip().is_empty());
    assert!(t.app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr("flush-busy")), "{:?}", t.app.toasts);
    assert!(t.app.notes[note].dirty, "the text is still to be saved");
    drop(lock);
    t.app.start_publish(Default::default());
    t.wait();
    assert!(!t.tip().is_empty(), "the site is published once the files are free: {:?}", t.app.toasts);
    assert!(!t.app.notes[note].dirty);
}

// spec: SITE-051, SITE-071, CFG-020
#[test]
fn site_051_the_publishing_page_shows_the_rest_only_when_the_switch_is_on() {
    let mut t = T::new("switch", "", &[("A.md", "a note\n")]);
    assert!(t.shows("Publish this vault as a website"));
    assert!(t.shows("Publishing is off for this vault"));
    for hidden in ["Which notes", "Address of the publish repository", "Check the target"] {
        assert!(!t.shows(hidden), "{hidden} is shown while the switch is off");
    }
    assert!(!t.app.vdata.settings.publish.enabled, "off by default");
    t.click("Publish this vault as a website");
    assert!(t.app.vdata.settings.publish.enabled);
    for shown in ["Which notes", "All notes", "Branch", "Address of the publish repository", "Publish and check", "Publish", "Check the target", "Media files that Git LFS stores stay on the server's LFS store"] {
        assert!(t.shows(shown), "{shown} is not shown with the switch on");
    }
    // saved with the vault's settings (SITE-052)
    t.app.save_config();
    t.app.vdata.save().unwrap();
    assert!(std::fs::read_to_string(t.f.dir.join(".shale/settings.json")).unwrap().contains("\"enabled\": true"));
    // the tab and its rows are found by the search of the settings
    assert!(crate::settings::registry::search("publish", &crate::keys::Keymap::from_overrides_for(&Default::default(), false), &[]).iter().any(|h| h.tab == SettingsTab::Addon(crate::settings::addon_tabs::PUBLISHING)));
}

// spec: SITE-058, SITE-009
#[test]
fn site_058_the_page_counts_the_notes_the_rules_choose_and_a_button_lists_the_same_notes_as_the_dry_run() {
    let mut t = T::new("count", ON, &[("A.md", "a\n"), ("B.md", "b #pub\n"), ("Folder/C.md", "c\n"), ("Hidden.md", "---\npublish: false\n---\nh\n")]);
    assert!(t.shows("3 notes are chosen by these rules."), "{:?}", t.hl.text);
    assert!(!t.shows("Folder/C.md"), "the list is closed");
    t.click("List the notes");
    for note in ["A.md", "B.md", "Folder/C.md"] {
        assert!(t.shows(note), "{note}");
    }
    assert!(!t.shows("Hidden.md"));
    // the same notes, in the same order, as the dry run of the command
    let (mut out, mut err) = (Vec::new(), Vec::new());
    crate::site_export::cli::export(
        &crate::site_export::cli::Args { data_dir: None, vault: t.f.dir.clone(), out: t.f.root.join("site"), dry_run: true, no_notices: false },
        &[],
        &crate::shapes::makers::Lookup::new(Default::default(), Vec::new()),
        false,
        &Default::default(),
        &mut out,
        &mut err,
    )
    .unwrap();
    let dry: Vec<String> = String::from_utf8(out).unwrap().lines().filter_map(|l| l.strip_prefix("note ")).map(|l| l.split(" -> ").next().unwrap().to_string()).collect();
    let listed: Vec<String> = t.app.publish_chosen().iter().map(|p| crate::vault::rel_to_string(p)).collect();
    assert_eq!(listed, dry);
    // the count follows the rules: no rule, no note (and one is written singular)
    t.click("Hide the list");
    t.click("All notes (not e-mails, events, posts and contacts, unless ticked below)");
    assert!(t.shows("0 notes are chosen by these rules."));
    t.app.vdata.settings.publish.include_tags = vec!["pub".into()];
    assert!(t.shows("1 note is chosen by these rules."));
    // the lists of the page are lines of text, trimmed and without doubles
    let mut s = t.app.vdata.settings.publish.clone();
    let lists = Lists { include_folders: " Garden \n\nGarden\nWiki/Notes\n".into(), exclude_tags: "#draft".into(), ..Lists::of(1, &s) };
    assert!(lists.apply(&mut s));
    assert_eq!((s.include_folders.clone(), s.exclude_tags.clone()), (vec!["Garden".to_string(), "Wiki/Notes".to_string()], vec!["#draft".to_string()]));
    assert!(!lists.apply(&mut s), "applying it again changes nothing");
}

// spec: SITE-058, ZAM-081
#[test]
fn site_058_the_page_counts_the_private_notes_it_holds_back_and_says_why() {
    let mut t = T::new("held", ON, &[("A.md", "a\n"), ("Mail.md", "---\ntype: email\n---\nm\n"), ("Ada.md", "---\ntype: person\n---\nx\n"), ("Own.md", "---\ntype: email\npublish: true\n---\no\n")]);
    assert!(t.shows("2 notes are chosen by these rules."), "{:?}", t.hl.text);
    assert!(t.shows("2 notes are held back") && t.shows("their type is not ticked above"));
    // ticking a type chooses its notes and shrinks the count
    t.app.vdata.settings.publish.private_types = vec!["person".into()];
    assert!(t.shows("3 notes are chosen by these rules.") && t.shows("1 note is held back"));
    t.app.vdata.settings.publish.private_types = vec!["person".into(), "email".into()];
    assert!(t.shows("4 notes are chosen by these rules.") && !t.shows("held back"));
}

// spec: SITE-064, SITE-052
#[test]
fn site_064_an_address_with_a_password_is_refused_on_the_page_and_publish_does_nothing() {
    let mut t = T::new("password", "\"enabled\": true, \"all_notes\": true, \"url\": \"https://me:secret@example.org/site.git\"", &[("A.md", "a\n")]);
    assert!(t.shows("The address has a password in it"));
    assert!(!t.hl.text.iter().any(|(s, _)| s.starts_with("The address has") && s.contains("secret")), "the message does not repeat the password");
    t.click("Publish");
    t.hl.frames(&mut t.app, 3);
    assert!(!t.app.publishing.running() && t.app.publishing.last.is_none(), "the button is off");
    // a good address takes the problem away
    t.app.vdata.settings.publish.url = t.remote.to_string_lossy().into_owned();
    t.app.publishing.url_text = None;
    assert!(!t.shows("The address has a password in it"));
    assert!(t.shows("A repository of its own, never the one this vault syncs with"));
    // and no address at all says nothing yet, and the page does not look at the server by itself in a test
    t.app.vdata.settings.publish.url.clear();
    t.app.publishing.url_text = None;
    assert!(!t.shows("No address is set"));
    assert!(!t.app.publishing.running());
}

// spec: SITE-065, SITE-067, SITE-072, SITE-076
#[test]
fn site_065_the_button_publishes_in_the_background_and_the_page_says_what_was_published_and_who_published_last() {
    let mut t = T::new("publish", ON, &[("A.md", "a note ![[@Gone/x.png]] and [[B]] and [[Missing]]\n"), ("B.md", "b\n")]);
    assert!(t.shows("Not looked at yet."));
    // git waits until the test lets it go, so "it runs" is checked while it surely does (a quick publish
    // on a loaded machine can be over before the test looks, #659)
    let mut gated = hermetic(false);
    let gate = crate::git::hold_git(&mut gated, &t.f.root.join("gate"));
    t.app.sync.git = gated;
    t.click("Publish");
    assert!(t.app.busy.is_running(&PUBLISH), "a task of the registry");
    std::fs::write(gate, "go").unwrap();
    t.wait();
    // the toast needs the held clock of the window (T): it fades after a few seconds, which a slow machine can outlast
    assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Published 2 notes")), "{:?}", t.app.toasts);
    assert!(t.shows("Published at "), "{:?}", t.hl.text);
    assert!(t.shows("2 notes, 0 media files and 1 link; 2 links became plain text."));
    // every warning is listed, among them the file of outside the vault that did not resolve (SITE-067)
    assert!(t.shows("1 warning:") && t.shows("A.md: @Gone/x.png"), "{:?}", t.hl.text);
    // the target holds one snapshot of this vault, and the page says from where and when (SITE-072)
    assert_eq!(git_ok(&hermetic(false), &t.remote, &["rev-list", "--count", "site"]), "1");
    let host = crate::git::host_name();
    assert!(t.shows(&format!("Last published from {host} at ")), "{:?}", t.hl.text);
    assert!(t.shows("Last published from") && !t.shows("not this one"));
    // the toast and the button are back
    t.click("Publish");
    t.wait();
    assert_eq!(git_ok(&hermetic(false), &t.remote, &["rev-list", "--count", "site"]), "1", "still one snapshot");
}

// spec: SEC-030, SITE-065
#[test]
fn sec_030_an_address_from_the_vault_s_settings_is_asked_about_once_before_anything_is_sent() {
    let mut t = T::build("confirm", ON, &[("A.md", "a note\n")], false);
    // the page does not look at an address it was not told to use
    t.hl.frames(&mut t.app, 5);
    assert!(t.shows("Not looked at yet."), "{:?}", t.hl.text);
    assert!(!t.app.busy.is_running(&PUBLISH));
    t.click("Publish");
    assert!(t.shows("Publish to this address?") && t.shows("has not confirmed yet"), "{:?}", t.hl.text);
    assert!(!t.app.busy.is_running(&PUBLISH) && t.tip().is_empty(), "nothing was sent");
    assert!(t.app.shortcuts_blocked(), "the keys belong to the question");
    // Cancel: still nothing, and it asks again next time
    t.click("Cancel");
    assert!(!t.shows("Publish to this address?"));
    assert!(t.tip().is_empty());
    t.click("Publish");
    assert!(t.shows("Publish to this address?"));
    t.click("Publish there");
    t.wait();
    assert!(t.shows("Published at "), "{:?}", t.hl.text);
    assert_eq!(git_ok(&hermetic(false), &t.remote, &["rev-list", "--count", "site"]), "1");
    // the answer is kept on this computer: the next publish does not ask
    t.click("Publish");
    t.wait();
    assert!(!t.shows("Publish to this address?"));
}

// spec: SITE-092, SITE-093, SITE-102
#[test]
fn site_092_the_dialog_lists_the_findings_and_publish_anyway_publishes_and_is_not_asked_again() {
    let mut t = T::new("personal", ON, &[("Plan.md", "Mail Ada at ada@example.org\n"), ("Clean.md", "fine\n")]);
    t.click("Publish");
    t.wait();
    assert!(t.shows("Check for personal data before publishing") && t.shows("Plan.md") && t.shows("e-mail address (line 1)") && t.shows("Mail Ada at ada@example.org"), "{:?}", t.hl.text);
    assert!(t.shows("Open the note") && t.shows("Exclude this note") && !t.shows("Exclude the folder"), "a note in the top folder has no folder to exclude");
    assert!(!t.shows("Clean.md"));
    assert!(t.shows(crate::site_export::personal_ui::NOT_LOOKED_INTO), "the dialog says what the check does not do");
    assert_eq!(git_ok(&hermetic(false), &t.remote, &["for-each-ref", "refs/heads"]), "", "nothing was pushed");
    t.click("Publish anyway (I checked)");
    t.wait();
    assert!(t.app.publishing.personal.is_none() && t.shows("Published at "), "{:?}", t.hl.text);
    assert_eq!(git_ok(&hermetic(false), &t.remote, &["rev-list", "--count", "site"]), "1");
    // the decision is remembered: the next publish does not ask
    t.click("Publish");
    t.wait();
    assert!(t.app.publishing.personal.is_none() && !t.shows("Check for personal data"));
    // until the note changes
    t.f.file("Plan.md", "Mail Ada at ada@example.org\nor Bob at bob@example.org\n");
    t.click("Publish");
    t.wait();
    assert!(t.shows("Check for personal data before publishing") && t.shows("or Bob at bob@example.org"));
}

// spec: EDIT-334, SITE-092
#[test]
fn edit_334_the_personal_data_dialog_names_the_line_the_editor_shows() {
    let mut t = T::new("personal-line", ON, &[("Plan.md", "---\nmail: ada@example.org\n---\nMail Bob at bob@example.org\n")]);
    t.click("Publish");
    t.wait();
    assert!(t.shows("e-mail address (properties)") && t.shows("e-mail address (line 1)"), "{:?}", t.hl.text);
}

// spec: SITE-092, SITE-091
#[test]
fn site_092_the_dialog_excludes_a_note_or_a_folder_and_opens_a_note() {
    let mut t = T::new("personal-exclude", ON, &[("Mail/Hi.md", "ada@example.org\n"), ("Mail/Two.md", "bob@example.org\n"), ("Top.md", "carl@example.org\n")]);
    t.click("Publish");
    t.wait();
    assert!(t.shows("Exclude the folder Mail"));
    t.click("Exclude the folder Mail");
    assert_eq!(t.app.vdata.settings.publish.exclude_folders, ["Mail"]);
    assert!(t.app.publishing.lists.exclude_folders.contains("Mail"), "the page's list shows it");
    assert!(t.shows("Top.md") && !t.shows("Mail/Hi.md"), "the findings of the folder left the list");
    t.click("Exclude this note");
    assert_eq!(t.app.vdata.settings.publish.exclude_notes, ["Top.md"]);
    assert!(t.app.publishing.personal.is_none(), "nothing is left to check");
    assert!(t.app.toasts.iter().any(|(m, _)| m.contains("Publish again")));
    // all that is left is chosen and clean: the next publish goes through
    t.click("Publish");
    t.wait();
    assert!(t.app.publishing.personal.is_none() && t.shows("Published at "), "{:?}", t.hl.text);
    // and a note is opened from the dialog
    t.f.file("Top.md", "carl@example.org\n");
    t.app.vdata.settings.publish.exclude_notes.clear();
    t.click("Publish");
    t.wait();
    t.click("Open the note");
    assert!(t.app.publishing.personal.is_none());
    assert_eq!(t.app.current_path().as_deref(), Some(std::path::Path::new("Top.md")));
}

// spec: SITE-065
#[test]
fn site_065_cancel_stops_the_publish_and_leaves_the_target_as_it_was() {
    let mut t = T::new("cancel", ON, &[("A.md", "a note\n")]);
    // git waits until the test lets it go, so the publish runs as long as the test wants
    let gate_dir = t.f.root.join("gate");
    let mut gated = hermetic(false);
    let _gate = crate::git::hold_git(&mut gated, &gate_dir);
    t.app.sync.git = gated;
    t.click("Publish");
    // the publish runs on a thread: give it time (a loaded machine takes longer than a few frames) to get to its second step
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if t.shows("Writing the site…") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(t.shows("Publishing the site…") && t.shows("Writing the site…"), "the task and its step: {:?}", t.hl.text);
    assert!(t.shows("Cancel"));
    t.click("Cancel");
    t.wait();
    assert!(t.shows("The publish was stopped; the target was not changed."), "{:?}", t.hl.text);
    assert!(t.tip().is_empty(), "nothing was pushed");
}

// spec: SITE-074, SITE-072
#[test]
fn site_074_a_target_of_another_vault_asks_first_and_is_replaced_only_when_the_person_says_so() {
    let mut t = T::new("takeover", ON, &[("A.md", "from this vault\n")]);
    // another vault published to the target
    let other = Fixture::with("takeover-other", "\"all_notes\": true, \"url\": \"x\"", &[("Z.md", "from the other vault\n")]);
    other.file(".shale/settings.json", &format!("{{\"version\": 1, \"publish\": {{\"enabled\": true, \"all_notes\": true, \"url\": {}, \"branch\": \"site\"}}}}", serde_json::to_string(&t.remote.to_string_lossy()).unwrap()));
    other.file(".shale/history-id", &format!("{}\n", "9a".repeat(16)));
    let theirs = publish::publish(
        &hermetic(false),
        &Request {
            vault: &other.dir,
            libraries: &[],
            makers: &crate::shapes::makers::Lookup::new(Default::default(), Vec::new()),
            base: &other.root.join("data"),
            device: "their pc",
            take_over: false,
            without_notes: false,
            checked: false,
            notices: true,
            side: crate::one_state::Side::Window,
        },
        &Cancel::default(),
        &|_| {},
    )
    .unwrap();
    // who is there is read from the server
    t.click("Check the target");
    t.wait();
    assert!(t.shows("Last published from their pc at ") && t.shows("by the vault “vault”, not this one"), "{:?}", t.hl.text);
    // Publish asks, and Cancel leaves it
    t.click("Publish");
    t.wait();
    assert!(t.shows("Replace what is published there?") && t.shows("published there from their pc"), "{:?}", t.hl.text);
    assert!(t.app.shortcuts_blocked(), "the keyboard belongs to the question");
    t.click("Cancel");
    assert!(!t.shows("Replace what is published there?"));
    assert_eq!(t.tip(), theirs.commit, "nothing was pushed");
    // and so does a second Publish, which is then answered with Replace it
    t.click("Publish");
    t.wait();
    t.click("Replace it");
    t.wait();
    assert!(t.shows("Published at "), "{:?}", t.hl.text);
    assert_ne!(t.tip(), theirs.commit);
    assert!(git_ok(&hermetic(false), &t.remote, &["ls-tree", "-r", "--name-only", "site"]).contains("content/a.md"));
}

// spec: SITE-109
#[test]
fn site_109_the_window_asks_before_a_site_without_notes_replaces_the_earlier_one() {
    let mut t = T::new("no-notes", ON, &[("A.md", "a note\n")]);
    t.click("Publish");
    t.wait();
    let first = t.tip();
    assert!(!first.is_empty());
    std::fs::remove_file(t.f.dir.join("A.md")).unwrap();
    t.click("Publish");
    t.wait();
    assert!(t.shows("Publish a site without notes?") && t.shows("No note is chosen"), "{:?}", t.hl.text);
    assert!(t.app.shortcuts_blocked(), "the keyboard belongs to the question");
    t.click("Cancel");
    assert!(!t.shows("Publish a site without notes?"));
    assert_eq!(t.tip(), first, "nothing was pushed");
    t.click("Publish");
    t.wait();
    t.click("Publish without notes");
    t.wait();
    assert_ne!(t.tip(), first);
}

// spec: SITE-064, SYNC-077
#[test]
fn site_064_a_failed_sign_in_is_told_as_git_sync_tells_it_with_a_link_to_the_guide() {
    let mut t = T::new("signin", ON, &[("A.md", "a note\n")]);
    let script = t.f.root.join("bin/fake-git");
    crate::test_exec::write_script(&script, "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = ls-remote ]; then echo \"fatal: Authentication failed for 'https://example.org/site.git/'\" >&2; exit 128; fi\ndone\nexec git \"$@\"\n");
    t.app.sync.git.program = script;
    t.click("Publish");
    t.wait();
    assert!(t.shows("Publishing at ") && t.shows("did not work: The server did not accept the sign-in"), "{:?}", t.hl.text);
    assert!(t.shows("How to fix this"));
    assert!(t.tip().is_empty());
    // the same words for the look at the target
    t.click("Check the target");
    t.wait();
    assert!(t.shows("Could not look at the target: The server did not accept the sign-in"), "{:?}", t.hl.text);
}

// spec: SITE-081
#[test]
fn site_081_the_address_of_the_site_is_saved_when_it_is_allowed_and_refused_otherwise() {
    use eframe::egui::{Event, Key, Modifiers};
    let mut t = T::new("siteaddress", ON, &[("A.md", "a note\n")]);
    assert!(t.shows("Address of the site (optional)") && t.shows("a sitemap.xml and a robots.txt"), "{:?}", t.hl.text);
    // click into the field below its label
    let at = t.hl.text.iter().find(|(s, _)| s == "Address of the site (optional)").map(|(_, p)| *p).expect("the label is painted");
    t.hl.click(&mut t.app, eframe::egui::pos2(at.x + 100.0, at.y + 28.0), PointerButton::Primary);
    let type_text = |t: &mut T, s: &str| {
        t.hl.frame(&mut t.app, vec![Event::Text(s.into())]);
        t.hl.frames(&mut t.app, 2);
    };
    // a password in the address is told and not kept, and the message does not repeat it
    type_text(&mut t, "https://me:secret@wiki.example.org/");
    assert!(t.shows("can't have a user name or password in it"), "{:?}", t.hl.text);
    assert!(!t.hl.text.iter().any(|(s, _)| s.starts_with("The address of the site can't") && s.contains("secret")));
    assert_eq!(t.app.vdata.settings.publish.site_address, "");
    // an address that is allowed is kept, with the slash of the config
    t.hl.frame(&mut t.app, vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    type_text(&mut t, "https://wiki.example.org/wiki");
    assert!(!t.shows("can't have a user name"), "{:?}", t.hl.text);
    assert_eq!(t.app.vdata.settings.publish.site_address, "https://wiki.example.org/wiki/");
    // one that is not allowed after it is told, and the one that was kept stays
    type_text(&mut t, "?x=1");
    assert!(t.shows("can't have a query or a fragment"), "{:?}", t.hl.text);
    assert_eq!(t.app.vdata.settings.publish.site_address, "https://wiki.example.org/wiki/");
}

// spec: PICK-015, SITE-053
#[test]
fn pick_015_choose_under_the_folder_lists_adds_a_vault_folder_as_a_line_and_not_twice() {
    let mut t = T::new("pick-folders", ON, &[("A.md", "a note\n"), ("Garden/p.md", "x\n")]);
    assert!(t.shows("Choose…"), "{:?}", t.hl.text);
    for _ in 0..2 {
        // the first of the two buttons is the one of the list of folders to publish
        let first = t.hl.labels(&mut t.app, "Choose…").into_iter().next().expect("the button is there");
        t.hl.click(&mut t.app, first.center(), PointerButton::Primary);
        t.hl.frames(&mut t.app, 4);
        t.app.pick.vault_picker().expect("the dialog is open").selected = Some("Garden".into());
        t.click("Choose");
        t.hl.frames(&mut t.app, 4);
    }
    assert_eq!(t.app.publishing.lists.include_folders, "Garden", "the first list; a folder that is there already is not added again");
    assert_eq!(t.app.vdata.settings.publish.include_folders, ["Garden"], "and the rules hold it");
}

// spec: EXT-393, DATA-040
#[test]
fn ext_393_a_stopped_publish_does_not_wait_for_a_diagram_and_leaves_the_target() {
    use crate::diagram_embed::{test_source::FakeSource, use_service, Bounds, Limits, Service};
    use std::sync::atomic::{AtomicBool, Ordering};
    let t = T::new("stop-diagram", ON, &[("Plan.fake", "page"), ("Note.md", "![[Plan.fake]]\n")]);
    let source = FakeSource::new();
    source.hold.store(true, Ordering::SeqCst);
    let service = Service::new(Bounds::STANDARD, Limits::STANDARD);
    service.set_source(Some(source.clone()));
    let _own = use_service(service);
    let cancel = Cancel::default();
    let (stop, hold, done) = (cancel.clone(), source.clone(), std::sync::Arc::new(AtomicBool::new(false)));
    let finished = done.clone();
    let watcher = std::thread::spawn(move || {
        crate::ui_test_support::poll_until("the diagram is asked for", || hold.fetched() > 0);
        stop.cancel();
        // (lets a fetch go that nothing ends, so that the test fails instead of hanging: counted turns, no time)
        let mut turns = 0;
        while !finished.load(Ordering::SeqCst) && turns < 2_000_000 {
            turns += 1;
            std::thread::yield_now();
        }
        hold.hold.store(false, Ordering::SeqCst);
    });
    let request = Request {
        vault: &t.f.dir,
        libraries: &[],
        makers: &crate::shapes::makers::Lookup::new(Default::default(), Vec::new()),
        base: &t.f.root.join("data"),
        device: "this pc",
        take_over: false,
        without_notes: false,
        checked: true,
        notices: true,
        side: crate::one_state::Side::Window,
    };
    // break: `publish` building with a stop of its own (`plan::build`)
    let got = publish::publish(&hermetic(false), &request, &cancel, &|_| {});
    done.store(true, Ordering::SeqCst);
    watcher.join().unwrap();
    assert!(matches!(got, Err(publish::Failure::Cancelled)), "stopped");
    assert_eq!(source.saw_cancel.load(Ordering::SeqCst), 1, "the fetch was told to stop");
    assert!(t.tip().is_empty(), "nothing was pushed");
}

/// Whether the published site has the line of the makers.
fn published_line(t: &T) -> bool {
    git_ok(&hermetic(false), &t.remote, &["ls-tree", "-r", "--name-only", "site"]).contains("data/drawing_credits.json")
}

const MAKERS: &str = "Notices of manufacturers";

// spec: SHAPE-113, SEC-030
#[test]
fn shape_113_the_box_beside_publish_holds_for_one_press_and_its_question_and_is_on_again_at_once() {
    let drawing = crate::pdf::credits_tests::drawing();
    let mut t = T::build("makers-box", ON, &[("A.md", "![[m.excalidraw]]\n"), ("m.excalidraw", &drawing)], false);
    // off, and the question about the address comes between
    t.click(MAKERS);
    assert!(t.app.publishing.box_off);
    t.click("Publish");
    assert!(t.shows("Publish to this address?") && !t.app.publishing.box_off, "the box is on again at once");
    t.click("Publish there");
    t.wait();
    assert!(t.shows("Published at ") && !published_line(&t), "{:?}", t.app.toasts);
    // the next publish has it, and one without it takes it away again
    t.click("Publish");
    t.wait();
    assert!(published_line(&t));
    t.click(MAKERS);
    t.click("Publish");
    t.wait();
    assert!(!published_line(&t));
    // a choice of the publish, not a setting
    t.app.save_config();
    t.app.vdata.save().unwrap();
    let kept = std::fs::read_to_string(t.f.dir.join(".shale/settings.json")).unwrap();
    assert!(!kept.contains("notices"), "{kept}");
}

// spec: SHAPE-113
#[test]
fn shape_113_after_a_cancelled_question_or_a_failed_publish_the_next_press_has_the_line() {
    let drawing = crate::pdf::credits_tests::drawing();
    let mut t = T::build("makers-over", ON, &[("A.md", "![[m.excalidraw]]\n"), ("m.excalidraw", &drawing)], false);
    t.click(MAKERS);
    t.click("Publish");
    assert!(t.shows("Publish to this address?"));
    t.click("Cancel");
    t.click("Publish");
    t.click("Publish there");
    t.wait();
    assert!(published_line(&t), "cancelled, then pressed");
    // without the line it is taken away, then a publish fails: its choice does not stay
    t.click(MAKERS);
    t.click("Publish");
    t.wait();
    assert!(!published_line(&t));
    let away = t.f.root.join("away.git");
    std::fs::rename(&t.remote, &away).unwrap();
    t.click(MAKERS);
    t.click("Publish");
    t.wait();
    assert!(t.app.publishing.last.as_ref().is_some_and(|(_, r)| r.is_err()) && !t.app.publishing.box_off);
    std::fs::rename(&away, &t.remote).unwrap();
    t.click("Publish");
    t.wait();
    assert!(published_line(&t), "failed, then pressed");
}

// spec: SHAPE-113
#[cfg(unix)]
#[test]
fn shape_113_another_vault_opened_during_a_publish_has_the_box_on_and_publishes_with_the_line() {
    let drawing = crate::pdf::credits_tests::drawing();
    let files = [("A.md", "![[m.excalidraw]]\n"), ("m.excalidraw", &*drawing)];
    let mut t = T::new("makers-first", ON, &files);
    let second = Fixture::new("makers-second");
    let target = second.root.join("remote.git");
    std::fs::create_dir_all(&target).unwrap();
    git_ok(&hermetic(false), &target, &["init", "--quiet", "--bare"]);
    second.file(".shale/settings.json", &format!("{{\"version\": 1, \"publish\": {{{}}}}}", ON.replace("REMOTE", &target.to_string_lossy())));
    for (path, text) in files {
        second.file(path, text);
    }
    let mut gated = hermetic(false);
    let gate = crate::git::hold_git(&mut gated, &t.f.root);
    t.app.sync.git = gated;
    t.click(MAKERS);
    t.click("Publish");
    assert!(t.app.publishing.running());
    // the publish has its own copy of the gated git; opening a vault calls git on this thread, which must not wait
    t.app.sync.git = hermetic(false);
    t.app.open_vault(&second.dir);
    std::fs::write(gate, "").unwrap();
    if let Some((url, branch)) = publish::unconfirmed_target(&second.dir, &t.app.publish_base()).unwrap() {
        publish::confirm_target(&second.dir, &t.app.publish_base(), &url, &branch).unwrap();
    }
    t.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::PUBLISHING));
    t.hl.settle(&mut t.app);
    assert!(!t.app.publishing.box_off);
    t.click("Publish");
    t.wait();
    assert!(git_ok(&hermetic(false), &target, &["ls-tree", "-r", "--name-only", "site"]).contains("data/drawing_credits.json"));
}

// spec: SHAPE-113, UX-002
#[test]
fn shape_113_the_box_beside_publish_is_reached_and_turned_with_the_keyboard() {
    use eframe::egui::{Event, Key, Modifiers};
    let mut t = T::new("makers-keys", ON, &[("A.md", "a note\n")]);
    let press = |t: &mut T, key: Key| {
        for pressed in [true, false] {
            t.hl.frame(&mut t.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        t.hl.frames(&mut t.app, 3);
    };
    for _ in 0..200 {
        press(&mut t, Key::Tab);
        // by its name, not by its place: the page may scroll as the keyboard moves down it
        if t.hl.focused_text(&mut t.app) == MAKERS {
            press(&mut t, Key::Space);
            assert!(t.app.publishing.box_off, "Space turns it off");
            return;
        }
    }
    panic!("Tab does not reach the box");
}
