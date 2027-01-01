//! The page of the XWiki add-on below Settings → Add-ons (EXT-133, EXT-140, EXT-141, EXT-232), driven through the whole window, headless: the section the host draws from the
//! manifest, the button that starts the push, the dry run and "Check the connection" as tasks of the busy registry, and their results. The add-on is the real helper
//! in process, the server a pretend XWiki on this computer, the jobs the real ones. These are the start-path tests of the built-in page (`xwiki_export/ui_tests.rs`).

use super::kit::{serve, Kit, ADDON, SINK};
use crate::app::{Options, SettingsTab, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;
use shale_addon_xwiki::fake_host::FakeXwiki;
use shale_source_protocol::SinkOutcome;
use std::time::Duration;

/// Poll `done` until it says yes. The deadline is only a guard against a hang, long enough for any loaded machine (DEV-130); what is waited for is a condition,
/// never a time.
fn poll_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct T {
    app: ShaleApp,
    hl: Headless,
    /// keeps the folders until the test ends
    kit_dir: test_dir::TestDir,
}

impl T {
    /// The window on the page of the XWiki add-on, of the kit's vault, with the XWiki add-on switched on and its password stored.
    fn new(kit: Kit) -> T {
        kit.store_password();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(kit.vault.clone()), view: None, keys: None }, false);
        app.addons_app = kit.addons;
        if !app.cfg.enabled_addons.iter().any(|a| a == ADDON) {
            app.cfg.enabled_addons.push(ADDON.to_string());
        }
        app.open_settings(SettingsTab::addon(ADDON));
        let mut t = T { app, hl: Headless::new_held(), kit_dir: kit.dir };
        t.hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
        t.hl.settle(&mut t.app);
        t.hl.frames(&mut t.app, 3);
        t
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    /// Clicks the button `label` of the page, once the description lines are there: they come from a job of their own (EXT-150), and what is
    /// drawn below them moves then.
    fn click(&mut self, label: &str) {
        poll_until("the description lines have come", || {
            self.hl.frames(&mut self.app, 1);
            self.app.addons_app.sinks.describing.values().all(|d| d.is_answered())
        });
        // the note bar of the note behind the page has a "Check the connection" too: the page's own button is the lowest
        let r = self.hl.labels(&mut self.app, label).pop().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
    }

    /// Frames until the push or dry run has a result (the job starts only after the add-on is up, which a loaded machine takes a while for: a
    /// moment when no job runs yet is not the end of it), then [`T::wait`].
    fn wait_result(&mut self) {
        poll_until("the push has a result", || {
            self.hl.frames(&mut self.app, 1);
            self.app.addons_app.sinks.last.contains_key(&key())
        });
        self.wait();
    }

    /// Frames until no check and no push of a sink runs and what ended is taken.
    fn wait(&mut self) {
        poll_until("the task did not end", || {
            self.hl.frames(&mut self.app, 1);
            if !self.app.addons_app.sinks.running() {
                self.hl.frames(&mut self.app, 3);
                return !self.app.addons_app.sinks.running();
            }
            false
        });
    }
}

fn key() -> String {
    format!("{ADDON}/{SINK}")
}

// spec: EXT-133, EXT-140, EXT-141, XWIKI-044, XWIKI-046
#[test]
fn ext_133_the_section_of_the_sink_is_drawn_from_the_manifest_and_the_button_starts_the_push_and_the_result_is_shown() {
    if !crate::http_curl::tests::has_curl() {
        return;
    }
    // GET /rest/ and /rest/wikis, and a GET and a PUT for each of the two notes
    let (base, xwiki, server) = serve(6, FakeXwiki::default());
    let mut t = T::new(Kit::new("ui-push", &base, true));
    // the section and its fields come from the manifest: the host knows no XWiki
    for words in ["Push to an XWiki", "Address of the XWiki", "Home folders and their targets", "User name for the XWiki", "Check the connection", "Dry run", "Push to the XWiki"] {
        assert!(t.shows(words), "{words}: {:?}", t.hl.text);
    }
    t.click("Push to the XWiki");
    t.wait_result();
    let last = t.app.addons_app.sinks.last.get(&key()).expect("the push has a result");
    let report = last.result.as_ref().unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
    assert!(report.result.summary.contains("2 created"), "{}", report.result.summary);
    assert!(!last.dry_run);
    {
        let x = xwiki.lock().unwrap();
        assert_eq!(x.pages["Docs.Guide"].title, "The guide");
        assert_eq!(x.pages.len(), 2);
    }
    assert_eq!(server.join().unwrap().len(), 6);
    // the page says what the last run came to
    assert!(t.shows("2 created"), "{:?}", t.hl.text);
    // and the file list has the state of the notes: the status the add-on left is read, with no run (XWIKI-094, EXT-138)
    assert!(t.kit_dir.join("Office").join(".shale").join("sinks").join(ADDON).join("push.status.json").is_file());
}

// spec: EXT-133, EXT-141, XWIKI-059
#[test]
fn xwiki_059_the_dry_run_button_asks_the_server_and_sends_nothing() {
    if !crate::http_curl::tests::has_curl() {
        return;
    }
    // GET /rest/ and /rest/wikis and a GET of each page
    let (base, xwiki, server) = serve(4, FakeXwiki::default());
    let mut t = T::new(Kit::new("ui-dry", &base, true));
    t.click("Dry run");
    t.wait_result();
    let last = t.app.addons_app.sinks.last.get(&key()).expect("the dry run has a result");
    assert!(last.dry_run);
    assert!(last.result.as_ref().unwrap().result.summary.contains("2 would be created"), "{:?}", last.result);
    assert!(xwiki.lock().unwrap().pages.is_empty());
    assert_eq!(server.join().unwrap().len(), 4);
}

// spec: EXT-140, EXT-141, XWIKI-045
#[test]
fn xwiki_045_check_the_connection_is_a_task_that_says_the_version_and_the_target() {
    if !crate::http_curl::tests::has_curl() {
        return;
    }
    // GET /rest/ and /rest/wikis and a GET of the target page
    let (base, _xwiki, server) = serve(3, FakeXwiki::default());
    let mut t = T::new(Kit::new("ui-check", &base, true));
    t.click("Check the connection");
    poll_until("the check has a result", || {
        t.hl.frames(&mut t.app, 1);
        t.app.addons_app.sinks.checked.contains_key(&key())
    });
    t.wait();
    let checked = t.app.addons_app.sinks.checked.get(&key()).expect("the check has a result");
    let line = checked.result.as_ref().unwrap();
    assert!(line.ok && line.text.starts_with("XWiki 18.4.8 answers at") && line.text.contains("The target Docs does not exist yet"), "{line:?}");
    assert_eq!(server.join().unwrap().len(), 3);
}

// spec: EXT-133, EXT-140, EXT-141, XWIKI-044
#[test]
fn ext_140_a_sink_that_is_off_for_the_vault_shows_no_buttons_and_the_search_finds_its_section_and_fields() {
    let mut t = T::new(Kit::new("ui-off", "http://127.0.0.1:1", false));
    assert!(t.shows("Push to an XWiki") && t.shows("Push notes of this vault"), "{:?}", t.hl.text);
    assert!(!t.shows("Dry run"), "a sink that is off has no run buttons: {:?}", t.hl.text);
    // the settings search finds the section by its name and a field by its title (CFG-072)
    let extras = crate::settings::sink_fields::extras(&t.app.addons_app, &t.app.vdata.settings);
    let hits = crate::settings::registry::search("address xwiki", &t.app.keymap, &extras);
    assert!(hits.iter().any(|h| h.id == "sinks.xwiki.push.url" && h.tab == SettingsTab::addon(ADDON)), "{:?}", hits.iter().map(|h| &h.id).collect::<Vec<_>>());
    let section = crate::settings::registry::search("push to an xwiki", &t.app.keymap, &extras);
    assert!(section.iter().any(|h| h.id == "sinks.xwiki.push"), "{:?}", section.iter().map(|h| &h.id).collect::<Vec<_>>());
}

/// Types `value` into the text field titled `title`, as a person does: a click into the box on the title's line, everything selected, the text.
fn type_into(t: &mut T, title: &str, value: &str) {
    use eframe::egui::{Event, Key, Modifiers};
    t.hl.frames(&mut t.app, 3);
    let at = t.hl.text.iter().find(|(s, _)| s == title).map(|(_, p)| *p).unwrap_or_else(|| panic!("{title:?} is not painted: {:?}", t.hl.text));
    let boxes = t.hl.text_boxes(&mut t.app);
    let field = boxes.into_iter().find(|b| b.min.x > at.x && (b.center().y - at.y).abs() < 14.0).unwrap_or_else(|| panic!("no text field beside {title:?}"));
    t.hl.click(&mut t.app, field.center(), PointerButton::Primary);
    t.hl.frame(&mut t.app, vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    t.hl.frame(&mut t.app, vec![Event::Text(value.into())]);
    t.hl.frames(&mut t.app, 2);
}

// spec: EXT-150, XWIKI-057
#[test]
fn xwiki_057_the_settings_page_shows_the_example_line_and_it_follows_the_typed_target() {
    let mut t = T::new(Kit::new("ui-example", "http://127.0.0.1:1", true));
    // the first chosen note of the vault is Guide.md; the helper answers from the settings alone (nothing listens at the address)
    poll_until("the example line", || t.shows("Example: Docs / Guide"));
    // the settings of the time before the list of homes are one row until the person makes a row (XWIKI-160): a row of its own takes its place
    t.click("Add a row");
    type_into(&mut t, "Target in the XWiki (space and nested pages)", "Main / Departments / Team X");
    poll_until("the example line follows the target", || t.shows("Example: Main / Departments / Team X / Guide"));
    assert!(!t.shows("Example: Docs"), "the old line is gone: {:?}", t.hl.text);
    // a home folder with no chosen note in it: a made-up note stands in
    type_into(&mut t, "Home folder", "Nothing");
    poll_until("the made-up note", || t.shows("Example: Main / Departments / Team X / Infra / My note"));
}

// spec: EXT-150
#[test]
fn ext_150_a_sink_that_does_not_declare_describe_is_never_asked_and_shows_no_line() {
    let kit = Kit::new("ui-nodescribe", "http://127.0.0.1:1", true);
    std::fs::write(kit.dir.join("shipped").join(format!("shale-source-{ADDON}.toml")), shale_addon_xwiki::MANIFEST.replace("describe = true", "describe = false")).unwrap();
    kit.addons.installer_changed();
    let mut t = T::new(kit);
    assert!(t.shows("Address of the XWiki"), "the section is drawn: {:?}", t.hl.text);
    t.hl.frames(&mut t.app, 10);
    assert!(!t.shows("Example:"), "{:?}", t.hl.text);
    assert!(t.app.addons_app.sinks.describing.is_empty(), "no request was made and no state kept for it");
}

// spec: XWIKI-104, EXT-151, XWIKI-179
#[test]
fn xwiki_104_publish_this_note_pushes_the_open_note_alone_through_the_same_job_as_a_full_push() {
    if !crate::http_curl::tests::has_curl() {
        return;
    }
    // the review before the push (XWIKI-179: GET /rest/, /rest/wikis, the page and the page of the note it links, XWIKI-180), then GET /rest/ and /rest/wikis, a GET and a
    // PUT of the one note
    let (base, xwiki, server) = serve(8, FakeXwiki::default());
    let mut t = T::new(Kit::new("ui-publish-one", &base, true));
    // the marks of the file list say which notes the sink takes, and the note bar needs them; the clock of the marks is the test's own (DEV-130)
    t.app.sink_marks.clock = Some(0.0);
    t.app.open(std::path::Path::new("Guide.md"), false);
    poll_until("the marks of the file list", || {
        t.hl.frames(&mut t.app, 1);
        !t.app.tree.marks.is_empty()
    });
    t.hl.frames(&mut t.app, 4);
    assert!(t.shows("Publish this note"), "the bar of a note that goes to the sink has the button: {:?}", t.hl.text);
    // the strip draws the button (above); what it does is the action `Publish` of the strip, which the test starts as the button does (a headless click on the
    // button started nothing in this window, cause not found; the click on the button is tested in `sink_note_bar_ui_tests`)
    t.app.sink_note_act(crate::app::sink_note_bar::Act::Publish, std::path::Path::new("Guide.md"));
    // the window before publishing comes first (XWIKI-179): its button starts the push
    poll_until("the window before publishing", || t.shows("Publish 1 page"));
    t.click("Publish 1 page");
    t.hl.frames(&mut t.app, 4);
    t.wait_result();
    let toasts: Vec<&String> = t.app.toasts.iter().map(|(m, _)| m).collect();
    let last = t.app.addons_app.sinks.last.get(&key()).unwrap_or_else(|| panic!("the push has a result: {toasts:?}"));
    let report = last.result.as_ref().unwrap();
    assert_eq!(report.result.outcome, SinkOutcome::Done, "{:?}", report.result);
    assert!(!last.dry_run && report.result.summary.contains("1 created"), "{}", report.result.summary);
    {
        let x = xwiki.lock().unwrap();
        assert_eq!(x.pages.keys().collect::<Vec<_>>(), ["Docs.Guide"], "the other note of the vault was not sent");
    }
    assert_eq!(server.join().unwrap().len(), 8);
}

// spec: EDIT-485
#[test]
fn edit_485_the_note_property_of_a_sink_that_is_on_is_offered_with_true_and_false() {
    let mut t = T::new(Kit::new("ui-property", "http://127.0.0.1:1", true));
    t.hl.frames(&mut t.app, 1);
    let snapshot = t.app.vault.as_ref().expect("the vault is open").search_snapshot();
    let vocab = crate::search_form::vocab::Vocab::of(&snapshot, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    t.app.front_hub.offer(Some(std::sync::Arc::new(vocab)));
    let offers = t.app.front_hub.offers();
    let (rel, head) = (std::path::Path::new("Guide.md"), "---\n---\n");
    assert!(offers.names(rel, head).iter().any(|e| e.value == ADDON), "the sink names its property");
    let values: Vec<String> = offers.values(rel, head, ADDON).iter().map(|e| e.value.clone()).collect();
    assert_eq!(values, ["true", "false"]);
}

// spec: EXT-150
#[test]
fn ext_150_the_buttons_stay_where_they_are_when_the_description_comes() {
    let mut t = T::new(Kit::new("ui-place", "http://127.0.0.1:1", true));
    poll_until("the description lines have come", || {
        t.hl.frames(&mut t.app, 1);
        t.app.addons_app.sinks.describing.values().all(|d| d.is_answered())
    });
    let places = |t: &mut T| ["Check the connection", "Dry run", "Push to the XWiki"].map(|label| t.hl.labels(&mut t.app, label).pop().unwrap_or_else(|| panic!("no {label:?} on screen")));
    assert!(t.shows("Example: Docs / Guide"), "{:?}", t.hl.text);
    let after = places(&mut t);
    t.app.addons_app.sinks.describing.get_mut(&key()).unwrap().lines.clear();
    assert!(!t.shows("Example: Docs / Guide"), "the page as it is before the answer");
    assert_eq!(places(&mut t), after, "to fail: draw the lines above the buttons");
}
