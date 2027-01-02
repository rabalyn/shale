//! The diagram tab in the whole window (EXT-378, EXT-384, EXT-365): a real `ShaleApp` over a vault of files, an add-on that declares the made-up format `.boxes` (the fixture of
//! `extension::app::testkit`), and the test helper of the sessions in place of a helper process. Nothing here starts a program: what would open the system's program is only checked for
//! its mapping, never clicked.

use super::tab::Out;
use super::tab_tests::{boxed, page_of, script_with};
use crate::app::{Action, Options, ShaleApp, View};
use crate::extension::app::testkit::with_manifest;
use crate::extension::diagram::service::WorkerThreads;
use crate::extension::diagram::testkit::{make, Plan, Script, Seen, ADDON};
use crate::extension::diagram::Diagrams;
use crate::extension::engine::call::MakeLauncher;
use crate::i18n::{tr, tr_args};
use crate::ui_test_support::{poll_until, Headless};
use crate::vault::FileKind;
use eframe::egui::{accesskit::Role, PointerButton, Pos2, Rect};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use test_dir::TestDir;

const FORMAT: &str = "\n[[file_formats]]\nid = \"boxes\"\nname = \"Boxes\"\nkind = \"diagram\"\nsuffixes = [\".boxes\", \".boxes.png\"]\nexternal_name = \"Boxes Pro\"\nlimits = { max_bytes = 1048576, max_pages = 10, max_items = 100 }\n";

/// Waits for the workers of a window's diagrams and then removes `then`. It is a field of [`W`] below `app`, so the app is
/// gone when this drops, and above the folders, which a worker still writes into while it ends. Only for windows whose helpers answer everything.
pub(super) struct Ended {
    threads: WorkerThreads,
    pub wait: bool,
    pub then: Option<TestDir>,
}

impl Drop for Ended {
    fn drop(&mut self) {
        if !self.wait || std::thread::panicking() {
            return;
        }
        self.threads.stop();
    }
}

pub(super) struct W {
    pub app: ShaleApp,
    pub ended: Ended,
    pub hl: Headless,
    pub seen: Arc<Seen>,
    pub plan: Arc<Plan>,
    pub vault: TestDir,
    _fixture: TestDir,
}

/// A window over a vault of `files` with the add-on `paper` (switched on or off) and the helper that follows `script`.
pub(super) fn world(tag: &str, files: &[(&str, &[u8])], on: bool, script: Script) -> W {
    let vault = TestDir::new(&format!("{tag}-vault"));
    for (name, bytes) in files {
        crate::fsutil::write_atomic(&vault.join(name), bytes).unwrap();
    }
    window_over(tag, vault, None, on, script)
}

/// [`world`] over the folder `over` when there is one (a second window of the same vault), else over `vault`.
pub(super) fn window_over(tag: &str, vault: TestDir, over: Option<&Path>, on: bool, script: Script) -> W {
    let (seen, plan) = (Arc::new(Seen::default()), Plan::new(&[]));
    let w = window_with(tag, vault, over, on, (ADDON, "name = \"Paper\"", FORMAT), make(script, &plan, &seen));
    W { seen, plan, ..w }
}

/// [`window_over`] with the add-on of this id, manifest head and tail, whose helpers `launch` makes.
pub(super) fn window_with(tag: &str, vault: TestDir, over: Option<&Path>, on: bool, (addon, head, tail): (&str, &str, &str), launch: MakeLauncher) -> W {
    let f = with_manifest(&format!("{tag}-addon"), addon, head, tail);
    let folder = over.unwrap_or(&vault).to_path_buf();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(folder), view: None, keys: None }, false);
    app.addons_app = f.app;
    app.cfg.enabled_addons = if on { vec![addon.to_string()] } else { Vec::new() };
    let diagrams = Diagrams::new(f.dir.join("diagrams"), launch, Arc::new(|| {}));
    let ended = Ended { threads: diagrams.worker_threads(), wait: false, then: None };
    app.diagram_tabs.use_diagrams(diagrams);
    let mut hl = Headless::new();
    hl.frames(&mut app, 3);
    W { app, ended, hl, seen: Arc::default(), plan: Plan::new(&[]), vault, _fixture: f.dir }
}

impl W {
    pub(super) fn view(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }

    pub(super) fn until(&mut self, what: &str, cond: impl Fn(&W) -> bool) {
        poll_until(what, || {
            self.hl.frame(&mut self.app, vec![]);
            cond(self)
        });
    }

    /// The accessible widgets on screen: label and place.
    pub(super) fn nodes(&mut self) -> Vec<(Role, String, Rect)> {
        self.hl.ctx().enable_accesskit();
        let mut out = self.hl.frame(&mut self.app, vec![]);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        tree.nodes
            .iter()
            .filter_map(|(_, n)| {
                let b = n.bounds()?;
                Some((n.role(), n.label().or_else(|| n.value()).unwrap_or_default().to_string(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))))
            })
            .collect()
    }

    pub(super) fn says(&mut self, text: &str) -> bool {
        self.nodes().iter().any(|n| n.1.contains(text))
    }

    pub(super) fn click(&mut self, label: &str) {
        let rect = self.nodes().into_iter().find(|n| n.1 == label).unwrap_or_else(|| panic!("no {label:?} on screen")).2;
        self.hl.click(&mut self.app, rect.center(), PointerButton::Primary);
    }

    pub(super) fn opens(&self) -> usize {
        self.seen.opens().len()
    }
}

const FILES: &[(&str, &[u8])] = &[("Plan.boxes", b"x"), ("Pic.boxes.png", b"x"), ("Photo.png", b"x"), ("Note.boxes.md", b"# note\n"), ("Other.boxes.bak", b"x"), ("Odd.xyz", b"x")];

// spec: EXT-378
#[test]
fn ext_378_a_file_that_a_usable_format_claims_opens_in_the_diagram_tab_and_the_built_in_kinds_keep_their_suffixes() {
    let mut w = world("diagram-ui-open", FILES, true, Script::default());
    w.app.open(Path::new("Plan.boxes"), false);
    assert_eq!(w.view(), View::Diagram("Plan.boxes".into()));
    w.app.open(Path::new("Pic.boxes.png"), true);
    assert_eq!(w.view(), View::Diagram("Pic.boxes.png".into()), "a two-part suffix goes to the add-on while it is there");
    w.app.open(Path::new("Note.boxes.md"), true);
    assert_eq!(w.view(), View::Note("Note.boxes.md".into()), "a note stays a note, whatever its suffix says");
    for (name, kind) in [("Photo.png", FileKind::Other), ("Other.boxes.bak", FileKind::Other), ("Note.boxes.md", FileKind::Note), ("Plan.md", FileKind::Note)] {
        assert!(!w.app.diagram_claims(Path::new(name), kind), "{name}");
    }
    assert_eq!(crate::vault::kind_of(Path::new("Plan.boxes")), FileKind::Other, "kind_of is still a pure function of the name");
}

// spec: EXT-378, EXT-379, EXT-364
#[test]
fn ext_378_the_tab_shows_the_toolbar_of_an_open_diagram_with_its_external_program_and_the_view_only_words() {
    let mut w = world("diagram-ui-toolbar", FILES, true, Script { read_only: Some("this format is read-only"), notes: vec!["a note of the add-on"], ..Script::default() });
    w.app.open(Path::new("Plan.boxes"), false);
    w.until("the diagram is open", |w| w.seen.pages.lock().unwrap().len() == 1);
    w.hl.frames(&mut w.app, 3);
    for text in
        [tr("diagram-zoom-in"), tr("diagram-zoom-out"), tr("diagram-fit-tip"), tr("diagram-reload-tip"), tr("diagram-open-external-tip"), tr("diagram-view-only"), tr_args("diagram-read-only-why", &[("why", "this format is read-only")])]
    {
        assert!(w.says(&text), "{text:?} is on screen");
    }
    assert!(w.says(&tr_args("diagram-notes", &[("count", "1")])), "the notes of the add-on");
    // the page tabs and the layers of the helper's two pages and one layer
    assert!(w.says("Page 1") && w.says("Page 2"), "the pages are tabs");
    assert!(w.says(&tr("diagram-layers")));
    // a click on a page tab shows the other page
    w.click("Page 2");
    w.until("the second page is asked for", |w| w.seen.pages.lock().unwrap().len() == 2);
    // the title of the tab is the file's
    assert!(w.app.tab_title(&w.view()).contains("Plan.boxes"));
}

// spec: EXT-365
#[test]
fn ext_365_without_the_add_on_a_plain_suffix_shows_the_note_with_enable_and_a_two_part_suffix_stays_the_picture() {
    let mut w = world("diagram-ui-note", FILES, false, Script::default());
    assert!(w.app.diagram_claims(Path::new("Plan.boxes"), FileKind::Other), "an add-on claims it and is off: the note");
    assert!(!w.app.diagram_claims(Path::new("Pic.boxes.png"), FileKind::Other), "a picture stays the picture it is when no add-on opens it");
    w.app.open(Path::new("Plan.boxes"), false);
    assert_eq!(w.view(), View::Diagram("Plan.boxes".into()));
    w.hl.frames(&mut w.app, 3);
    assert!(w.says(&tr_args("diagram-note-off", &[("name", "Paper")])), "the note names the add-on: {:?}", w.nodes().iter().map(|n| n.1.clone()).filter(|t| !t.is_empty()).collect::<Vec<_>>());
    assert!(w.says(&tr("diagram-open-program-tip")), "and offers the system's program");
    assert_eq!(w.seen.made.load(Ordering::SeqCst), 0, "no helper is started for a note");
    // Enable switches it on, and the diagram opens by itself
    w.click(&tr("diagram-enable-tip"));
    assert!(w.app.cfg.enabled_addons.iter().any(|a| a == ADDON));
    w.until("the diagram opens", |w| w.opens() == 1);
}

// spec: EXT-383
#[test]
fn ext_383_what_the_tab_asks_for_goes_to_the_windows_own_openers_with_the_note_it_came_from() {
    let mut item = boxed("a", [10.0, 10.0, 30.0, 30.0]);
    item.link = Some("https://example.org/x".to_string());
    let mut w = world("diagram-ui-links", FILES, true, script_with(page_of(vec![item])));
    w.app.open(Path::new("Plan.boxes"), false);
    w.hl.frames(&mut w.app, 2);
    let ctx = w.hl.ctx().clone();
    let abs = w.vault.join("Plan.boxes");
    w.app.diagram_out(Out::Url("https://example.org/x".to_string()), Path::new("Plan.boxes"), &abs, &ctx);
    w.app.diagram_out(Out::Note { target: "Plan".to_string(), heading: Some("Goals".to_string()) }, Path::new("Plan.boxes"), &abs, &ctx);
    w.app.diagram_out(Out::Toast("not opened".to_string()), Path::new("Plan.boxes"), &abs, &ctx);
    match w.app.actions.as_slice() {
        [Action::OpenUrl(url), Action::OpenLink { target, heading, from, new_tab, .. }] => {
            assert_eq!(url, "https://example.org/x");
            assert_eq!((target.as_str(), heading.as_deref(), from.as_deref(), *new_tab), ("Plan", Some("Goals"), Some(Path::new("Plan.boxes")), false), "the link opener of a note, from this file");
        }
        other => panic!("{} actions", other.len()),
    }
    assert!(w.app.toasts.iter().any(|(t, _)| t == "not opened"));
}

// spec: EXT-384, EXT-382
#[test]
fn ext_384_a_rename_keeps_the_tab_and_its_session_closing_it_or_leaving_the_vault_ends_the_session() {
    let mut w = world("diagram-ui-life", FILES, true, Script::default());
    w.app.open(Path::new("Plan.boxes"), true);
    w.until("the diagram is open", |w| w.seen.pages.lock().unwrap().len() == 1);
    w.app.rename(Path::new("Plan.boxes"), "Plan2.boxes").unwrap();
    assert_eq!(w.view(), View::Diagram("Plan2.boxes".into()), "the tab follows the file");
    w.hl.frames(&mut w.app, 5);
    assert_eq!((w.seen.closes.lock().unwrap().len(), w.app.diagram_tabs.open_tabs()), (0, 1), "the session goes on with the file under its new name");
    // the last tab of the diagram is closed: the session ends
    let at = w.app.tabbar.active;
    w.app.close_tab(at);
    assert_eq!(w.app.diagram_tabs.open_tabs(), 0);
    poll_until("the session is closed", || w.seen.closes.lock().unwrap().len() == 1);
    // another one, and the vault is left
    w.app.open(Path::new("Pic.boxes.png"), true);
    w.until("it is open", |w| w.opens() == 2);
    w.app.clear_buffers();
    assert_eq!(w.app.diagram_tabs.open_tabs(), 0);
    poll_until("both sessions are closed", || w.seen.closes.lock().unwrap().len() == 2);
}

// spec: EXT-384
#[test]
fn ext_384_a_restored_tab_that_is_not_shown_starts_no_helper_and_is_saved_again_as_a_file() {
    let mut w = world("diagram-ui-restore", FILES, true, Script::default());
    w.app.open(Path::new("Plan.boxes"), true);
    w.app.open(Path::new("Pic.boxes.png"), true);
    w.until("the diagram that is shown is open", |w| w.opens() == 1);
    w.hl.frames(&mut w.app, 5);
    assert_eq!((w.opens(), w.app.diagram_tabs.open_tabs()), (1, 1), "only the tab that is shown has a session");
    let saved = w.app.saved_panes();
    let files: Vec<Option<String>> = saved[0].tabs.iter().map(|t| t.file.clone()).collect();
    assert!(files.contains(&Some("Plan.boxes".to_string())) && files.contains(&Some("Pic.boxes.png".to_string())), "{files:?}");
    // the other tab is shown: its session starts then
    w.app.open(Path::new("Plan.boxes"), false);
    w.until("the second diagram is open", |w| w.opens() == 2);
}

// spec: EXT-378
#[test]
fn ext_378_a_restored_diagram_tab_whose_add_on_is_gone_starts_no_program_and_says_that_no_add_on_opens_it() {
    let mut w = world("diagram-ui-restore-none", FILES, false, Script::default());
    let before = w.app.tabbar.tabs.len();
    let saved = crate::vault_state::SavedPane { tabs: vec![crate::vault_state::SavedTab { file: Some("Odd.xyz".to_string()), ..Default::default() }], active: 0, ..Default::default() };
    w.app.restore_pane_tabs(&saved, 0);
    assert_eq!(w.app.tabbar.tabs.len(), before + 1, "the tab came back");
    assert_eq!(w.view(), View::Diagram("Odd.xyz".into()), "as a diagram tab, not as a call of the system's program");
    w.hl.frames(&mut w.app, 3);
    assert!(w.says(&tr("diagram-no-addon")));
    assert_eq!(w.seen.made.load(Ordering::SeqCst), 0);
    // a closed tab comes back the same way, and so does a tab opened in a split
    w.app.open_in_split_right(View::Diagram("Odd.xyz".into()));
    assert_eq!(w.view(), View::Diagram("Odd.xyz".into()));
}

// spec: EXT-379
#[test]
fn ext_379_with_two_panes_only_the_focused_one_reads_the_keys() {
    let mut w = world("diagram-ui-panes", FILES, true, Script::default());
    w.app.open(Path::new("Plan.boxes"), true);
    w.app.open_in_split_right(View::Diagram("Pic.boxes.png".into()));
    w.until("both diagrams are open", |w| w.opens() == 2 && w.app.diagram_tabs.tabs.values().all(|t| t.shown().is_some_and(|s| !s.pictures.waiting())));
    w.hl.frames(&mut w.app, 3);
    let zoom = |w: &W, name: &str| w.app.diagram_tabs.tabs[Path::new(name)].camera.zoom;
    let (plan, pic) = (zoom(&w, "Plan.boxes"), zoom(&w, "Pic.boxes.png"));
    let plus = eframe::egui::Event::Key { key: eframe::egui::Key::Plus, physical_key: None, pressed: true, repeat: false, modifiers: eframe::egui::Modifiers::NONE };
    w.hl.frame(&mut w.app, vec![plus]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(zoom(&w, "Plan.boxes"), plan, "the diagram of the pane that is not focused did not zoom");
    assert!(zoom(&w, "Pic.boxes.png") > pic, "the diagram of the focused pane did");
}
