//! The diagram tab driven frame by frame over the test helper `testboxes` and the made-up format `.boxes` (EXT-378 to EXT-387, #1438): a real egui context runs the frames, the helper
//! speaks the protocol in process, and nothing is waited for by the clock (DEV-130): every test polls the condition it asserts, with a long deadline. The vault of a test is a folder of
//! files that the test makes and the tab only reads; each test that opens one ends by checking that the files are byte for byte and stamp for stamp what the test made.

use super::tab::{DiagramTab, Env, Out, Stage, Why, MAX_CACHED_PAGES};
use crate::extension::diagram::testkit::{format, make, PageOut, Plan, Script, Seen, ADDON};
use crate::extension::diagram::{Diagrams, Formats, Unavailable};
use crate::ui_test_support::poll_until;
use crate::vault::FileStamp;
use eframe::egui::{self, Color32, ColorImage, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use shale_source_protocol::{DisplayItem, DisplayLayer, DisplayPage, ItemKind, Run, TextAlign, TextBox, VerticalAlign};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use test_dir::TestDir;

/// Files of a test vault: path, bytes, fingerprint.
type Made = Vec<(PathBuf, Vec<u8>, Option<FileStamp>)>;

/// What one frame did.
struct Done {
    outs: Vec<Out>,
    shapes: usize,
    repaint: Duration,
    cursor: egui::CursorIcon,
    labels: Vec<String>,
}

struct Rig {
    _dir: TestDir,
    ctx: egui::Context,
    diagrams: Diagrams,
    formats: RefCell<Formats>,
    seen: Arc<Seen>,
    /// What the vault's index says the modification time of every file is: the test says when it changes (the signal the tab looks at).
    indexed: Cell<Option<SystemTime>>,
    ticks: Cell<u64>,
    time: Cell<f64>,
    vault: PathBuf,
    /// The files of the vault as the test made them: path, bytes, fingerprint.
    made: RefCell<Made>,
}

fn at(n: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(n)
}

fn rig(tag: &str, script: Script) -> Rig {
    let dir = TestDir::new(tag);
    let (seen, plan) = (Arc::new(Seen::default()), Plan::new(&[]));
    let diagrams = Diagrams::new(dir.join("data"), make(script, &plan, &seen), Arc::new(|| {}));
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    Rig { _dir: dir, ctx, diagrams, formats: RefCell::new(Formats::from_formats(vec![format(&[".boxes.txt"])])), seen, indexed: Cell::new(Some(at(1))), ticks: Cell::new(1), time: Cell::new(0.0), vault, made: RefCell::new(Vec::new()) }
}

impl Rig {
    fn bump(&self) {
        self.ticks.set(self.ticks.get() + 1);
        self.indexed.set(Some(at(self.ticks.get())));
    }

    /// A file of the vault.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.vault.join(name);
        crate::fsutil::write_atomic(&path, bytes).unwrap();
        self.made.borrow_mut().push((path.clone(), bytes.to_vec(), FileStamp::of(&path)));
        self.bump();
        path
    }

    /// Another program changes a file: the vault's index sees a new time.
    fn change(&self, name: &str, bytes: &[u8]) {
        let path = self.vault.join(name);
        crate::fsutil::write_atomic(&path, bytes).unwrap();
        let mut made = self.made.borrow_mut();
        let entry = made.iter_mut().find(|m| m.0 == path).unwrap();
        *entry = (path.clone(), bytes.to_vec(), FileStamp::of(&path));
        drop(made);
        self.bump();
    }

    /// Every file of the vault is what the test made, and nothing else is in the folder.
    fn assert_untouched(&self) {
        for (path, bytes, stamp) in self.made.borrow().iter() {
            assert_eq!(&std::fs::read(path).unwrap(), bytes, "{}", path.display());
            assert_eq!(&FileStamp::of(path), stamp, "{}", path.display());
        }
        assert_eq!(std::fs::read_dir(&self.vault).unwrap().count(), self.made.borrow().len(), "no file was made, moved or removed");
    }

    fn set_formats(&self, formats: Vec<crate::extension::diagram::Format>) {
        *self.formats.borrow_mut() = Formats::from_formats(formats);
    }

    fn tab(&self, name: &str) -> DiagramTab {
        DiagramTab::new(PathBuf::from(name), self.indexed.get())
    }

    fn env_for<R>(&self, rel: &Path, f: impl FnOnce(&Env) -> R) -> R {
        let abs = self.vault.join(rel);
        let formats = self.formats.borrow();
        f(&Env { formats: &formats, diagrams: &self.diagrams, data: &abs.with_extension("no-data"), recovery: &abs.with_extension("no-recovery"), abs: &abs, indexed: self.indexed.get(), ctx: &self.ctx })
    }

    /// One frame of 800 x 600 points with these events.
    fn frame(&self, tab: &mut DiagramTab, events: Vec<Event>) -> Done {
        self.time.set(self.time.get() + 0.05);
        let rel = tab.rel.clone();
        let mut outs = Vec::new();
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(self.time.get()), events, ..Default::default() };
        let mut out = self.ctx.run_ui(raw, |ui| {
            self.env_for(&rel, |env| {
                tab.tick(env);
                outs = tab.ui(ui, env, true);
            });
        });
        out.textures_delta.clear();
        let repaint = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        let labels = out.platform_output.accesskit_update.take().map(|t| t.nodes.iter().filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_string)).collect()).unwrap_or_default();
        Done { outs, shapes: out.shapes.len(), repaint, cursor: out.platform_output.cursor_icon, labels }
    }

    fn until(&self, tab: &mut DiagramTab, what: &str, cond: impl Fn(&DiagramTab) -> bool) {
        poll_until(what, || {
            self.frame(tab, vec![]);
            cond(tab)
        });
    }

    /// The page is shown and nothing is on its way.
    fn settled(&self, tab: &mut DiagramTab) {
        self.until(tab, "the page, its pictures, and nothing else on its way", |t| t.shown().is_some_and(|s| !s.pictures.waiting()) && t.want.is_none() && t.watch.reopen.is_none() && t.watch.check.is_none() && t.watch.reading.is_none());
    }

    fn show(&self, tab: &mut DiagramTab, page: &str) {
        self.until(tab, page, |t| t.current.as_deref() == Some(page) && t.want.is_none());
    }

    fn start(&self, tab: &mut DiagramTab) {
        let rel = tab.rel.clone();
        self.env_for(&rel, |env| {
            let found = env.formats.format_for(&rel).expect("a usable format");
            tab.start(env, found);
        });
    }

    fn retry(&self, tab: &mut DiagramTab) {
        let rel = tab.rel.clone();
        self.env_for(&rel, |env| tab.retry(env));
    }

    fn reload(&self, tab: &mut DiagramTab) {
        let rel = tab.rel.clone();
        self.env_for(&rel, |env| tab.reload_now(env));
    }

    /// A click at `pos`: the outs of the frame of the release.
    fn click(&self, tab: &mut DiagramTab, pos: Pos2) -> Done {
        self.frame(tab, vec![Event::PointerMoved(pos)]);
        self.frame(tab, vec![button(pos, true)]);
        self.frame(tab, vec![button(pos, false)])
    }

    fn opens(&self) -> usize {
        self.seen.opens().len()
    }

    fn page_requests(&self) -> usize {
        self.seen.pages.lock().unwrap().len()
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

pub(super) fn page_of(items: Vec<DisplayItem>) -> Vec<u8> {
    let page = DisplayPage { version: 1, id: "p1".into(), name: "Page 1".into(), size: [200.0, 200.0], background: None, layers: vec![DisplayLayer::new("l1", "Layer 1")], items };
    serde_json::to_vec(&page).unwrap()
}

pub(super) fn script_with(bytes: Vec<u8>) -> Script {
    Script { page: PageOut::Bytes { bytes, declared: None }, ..Script::default() }
}

pub(super) fn boxed(id: &str, bounds: [f64; 4]) -> DisplayItem {
    DisplayItem::new(id, "l1", ItemKind::Placeholder, bounds)
}

fn png() -> Vec<u8> {
    crate::media::png_bytes(&ColorImage::new([4, 4], vec![Color32::RED; 16])).unwrap()
}

// spec: EXT-379
#[test]
fn ext_379_a_diagram_opens_with_the_bytes_of_its_file_shows_its_first_page_fitted_and_is_view_only() {
    let rig = rig("diagram-tab-open", Script { read_only: Some("this format is read-only"), notes: vec!["a note of the add-on"], ..Script::default() });
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert!(matches!(tab.stage, Stage::Open));
    assert_eq!(tab.opened.as_ref().map(|o| o.pages.len()), Some(2));
    assert_eq!(tab.current.as_deref(), Some("p1"), "the first page");
    assert_eq!(rig.seen.opens()[0].bytes, b"boxes", "the helper got the bytes of the file");
    assert_eq!(tab.read_only(), Some("this format is read-only"));
    assert_eq!(tab.opened.as_ref().map(|o| o.notes.clone()), Some(vec!["a note of the add-on".to_string()]));
    assert!(!tab.fit_due && tab.camera.zoom > 0.0 && tab.canvas.width() > 100.0, "the first page is fitted into the canvas");
    rig.assert_untouched();
}

// spec: EXT-379
#[test]
fn ext_379_a_file_that_does_not_open_says_why_and_try_again_opens_it_again() {
    let rig = rig("diagram-tab-error", Script { open_error: Some("the file is damaged"), ..Script::default() });
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.until(&mut tab, "the error", |t| matches!(&t.stage, Stage::Error(_)));
    match &tab.stage {
        Stage::Error(why) => assert!(why.contains("the file is damaged"), "{why}"),
        _ => unreachable!(),
    }
    assert_eq!(rig.opens(), 1);
    rig.retry(&mut tab);
    rig.until(&mut tab, "the second open", |_| rig.opens() == 2);
    rig.until(&mut tab, "the error again", |t| matches!(&t.stage, Stage::Error(_)));
    rig.assert_untouched();
}

// spec: EXT-379
#[test]
fn ext_379_cancel_while_the_file_is_looked_at_ends_in_the_sentence_and_try_again_opens_it() {
    let rig = rig("diagram-tab-cancel", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.start(&mut tab);
    assert!(matches!(tab.stage, Stage::Stamping(_)), "the fingerprint of the file is taken first, off the window's thread");
    tab.cancel_opening();
    assert!(matches!(&tab.stage, Stage::Error(why) if *why == crate::i18n::tr("diagram-cancelled")));
    assert_eq!(rig.opens(), 0, "the cancelled opening never reached the helper");
    rig.retry(&mut tab);
    rig.settled(&mut tab);
    assert_eq!(rig.opens(), 1);
    rig.assert_untouched();
}

// spec: EXT-379
#[test]
fn ext_379_plus_minus_zero_and_the_page_keys_zoom_and_change_the_page() {
    let rig = rig("diagram-tab-keys", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    let one = tab.camera.zoom;
    rig.frame(&mut tab, vec![key(Key::Plus)]);
    assert!(near(tab.camera.zoom, one * 1.2), "plus zooms in: {} after {one}", tab.camera.zoom);
    rig.frame(&mut tab, vec![key(Key::Minus)]);
    assert!(near(tab.camera.zoom, one), "minus zooms out again");
    rig.frame(&mut tab, vec![key(Key::Plus), key(Key::Plus)]);
    rig.frame(&mut tab, vec![key(Key::Num0)]);
    assert!(near(tab.camera.zoom, 1.0), "0 is 100 %");
    rig.frame(&mut tab, vec![key(Key::PageDown)]);
    rig.show(&mut tab, "p2");
    rig.frame(&mut tab, vec![key(Key::PageUp)]);
    rig.show(&mut tab, "p1");
    rig.frame(&mut tab, vec![key(Key::PageUp)]);
    assert_eq!(tab.current.as_deref(), Some("p1"), "there is no page before the first");
    rig.assert_untouched();
}

// spec: EXT-379, UX-002
#[test]
fn ext_379_shift_arrows_pan_the_diagram() {
    let rig = rig("diagram-tab-pan-keys", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    let (before, zoom) = (tab.camera.offset, tab.camera.zoom);
    let shift = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::SHIFT };
    rig.frame(&mut tab, vec![shift(Key::ArrowRight)]);
    rig.frame(&mut tab, vec![shift(Key::ArrowDown)]);
    let moved = (tab.camera.offset - before) * zoom;
    assert!((moved - Vec2::new(-40.0, -40.0)).length() < 0.01, "{moved:?}");
    rig.assert_untouched();
}

// spec: EXT-381
#[test]
fn ext_381_pages_are_kept_a_few_at_a_time_and_the_layer_choice_is_the_persons_and_changes_no_file() {
    let script = Script { pages: vec![("p1", "One"), ("p2", "Two"), ("p3", "Three"), ("p4", "Four"), ("p5", "Five"), ("p6", "Six")], ..Script::default() };
    let rig = rig("diagram-tab-pages", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(rig.page_requests(), 1);
    tab.goto("p2");
    rig.show(&mut tab, "p2");
    assert_eq!(rig.page_requests(), 2);
    tab.goto("p1");
    assert_eq!((tab.current.as_deref(), tab.target.as_deref(), rig.page_requests()), (Some("p1"), None, 2), "a page that was read is shown at once, the helper is not asked");
    // the layer starts as the page says (shown); the person hides it for this tab
    assert!(tab.shown().unwrap().page.layers[0].visible);
    tab.set_layer("l1", false);
    assert!(!tab.shown().unwrap().page.layers[0].visible);
    tab.goto("p2");
    tab.goto("p1");
    assert!(!tab.shown().unwrap().page.layers[0].visible, "the choice stays with the page");
    for id in ["p3", "p4", "p5", "p6"] {
        tab.goto(id);
        rig.show(&mut tab, id);
    }
    assert!(tab.cache.len() <= MAX_CACHED_PAGES, "{} pages are kept", tab.cache.len());
    assert!(tab.shown().is_some(), "the page shown is never dropped");
    // a page that was dropped is read again, and the choice is applied to it
    tab.goto("p1");
    rig.show(&mut tab, "p1");
    assert!(!tab.shown().unwrap().page.layers[0].visible);
    // a page that is not in the diagram is not asked for
    let before = rig.page_requests();
    tab.goto("p99");
    assert_eq!((tab.want.is_none(), rig.page_requests()), (true, before));
    rig.assert_untouched();
}

// spec: EXT-380
#[test]
fn ext_380_the_pictures_of_a_page_are_asked_for_when_it_arrives_decoded_and_shown_once() {
    let script = Script { page: PageOut::Picture { png: png(), from: 1, until: usize::MAX }, ..Script::default() };
    let rig = rig("diagram-tab-picture", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1, "one picture file, one texture");
    assert_eq!(rig.page_requests(), 1, "nothing was gone: the page was asked for once");
    assert!(!tab.notes.picture_gone);
    let (_, shown) = &tab.cache[0];
    let pic = shown.page.items[0].picture.as_ref().unwrap();
    assert!(matches!(shown.pictures.state(pic), crate::diagram::PictureState::Ready(_)));
    rig.assert_untouched();
}

// spec: EXT-380
#[test]
fn ext_380_a_picture_that_is_gone_asks_for_the_page_again_once_and_then_it_is_there() {
    let script = Script { page: PageOut::Picture { png: png(), from: 2, until: usize::MAX }, ..Script::default() };
    let rig = rig("diagram-tab-gone-once", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(rig.page_requests(), 2, "the first request left the picture out (gone), the second made it: not a third");
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1);
    assert!(!tab.notes.picture_gone);
    rig.assert_untouched();
}

// spec: EXT-380
#[test]
fn ext_380_a_picture_that_is_gone_twice_is_failed_and_the_tab_says_so_without_asking_again() {
    let script = Script { page: PageOut::Picture { png: png(), from: 99, until: 99 }, ..Script::default() };
    let rig = rig("diagram-tab-gone-twice", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.until(&mut tab, "the note", |t| t.notes.picture_gone);
    rig.settled(&mut tab);
    assert_eq!(rig.page_requests(), 2, "asked for again once, never a loop");
    let (_, shown) = &tab.cache[0];
    let pic = shown.page.items[0].picture.as_ref().unwrap();
    assert!(matches!(shown.pictures.state(pic), crate::diagram::PictureState::Failed));
    rig.frames_idle(&mut tab);
    assert_eq!(rig.page_requests(), 2);
    rig.assert_untouched();
}

impl Rig {
    fn frames_idle(&self, tab: &mut DiagramTab) {
        for _ in 0..5 {
            self.frame(tab, vec![]);
        }
    }
}

// spec: EXT-383
#[test]
fn ext_383_a_click_on_a_link_reaches_the_opener_or_the_page_and_a_bad_link_opens_nothing() {
    let links = ["https://example.org/x", "Plan#Goals", "file:///etc/passwd", "../../outside.md", "data:page/id,p2"];
    let items = links
        .iter()
        .enumerate()
        .map(|(i, link)| {
            let mut item = boxed(&format!("i{i}"), [10.0 + 35.0 * i as f64, 10.0, 30.0, 30.0]);
            item.link = Some((*link).to_string());
            item.tooltip = Some(format!("tip {i}"));
            item
        })
        .collect();
    let rig = rig("diagram-tab-links", script_with(page_of(items)));
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    let spot = |tab: &DiagramTab, i: usize| tab.camera.view(tab.canvas).to_screen(Pos2::new(25.0 + 35.0 * i as f32, 25.0));
    let first = spot(&tab, 0);
    let hover = rig.frame(&mut tab, vec![Event::PointerMoved(first)]);
    assert_eq!(hover.cursor, egui::CursorIcon::PointingHand, "the pointer is over a link");
    let away = rig.frame(&mut tab, vec![Event::PointerMoved(Pos2::new(790.0, 590.0))]);
    assert_ne!(away.cursor, egui::CursorIcon::PointingHand);
    let outs_at = |tab: &mut DiagramTab, i: usize| {
        let pos = spot(tab, i);
        rig.click(tab, pos).outs
    };
    assert_eq!(outs_at(&mut tab, 0), vec![Out::Url("https://example.org/x".to_string())]);
    assert_eq!(outs_at(&mut tab, 1), vec![Out::Note { target: "Plan".to_string(), heading: Some("Goals".to_string()) }]);
    for bad in [2, 3] {
        let outs = outs_at(&mut tab, bad);
        assert!(matches!(outs.as_slice(), [Out::Toast(_)]), "link {bad}: {outs:?}");
    }
    assert!(outs_at(&mut tab, 4).is_empty(), "a page link asks the window for nothing");
    rig.show(&mut tab, "p2");
    assert!(rig.click(&mut tab, Pos2::new(790.0, 590.0)).outs.is_empty(), "a click on nothing opens nothing");
    rig.assert_untouched();
}

// spec: EXT-382, EXT-364
#[test]
fn ext_382_a_file_that_changed_is_opened_again_and_the_page_the_view_and_the_layers_stay() {
    let script = Script { pages: vec![("p1", "One"), ("p2", "Two")], ..Script::default() };
    let rig = rig("diagram-tab-reload", script);
    rig.file("a.boxes", b"first version");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.goto("p2");
    rig.show(&mut tab, "p2");
    tab.set_layer("l1", false);
    rig.frame(&mut tab, vec![key(Key::Plus)]);
    let zoom = tab.camera.zoom;
    // the index says the time changed, but the file is the same: it is looked at and kept
    rig.bump();
    rig.settled(&mut tab);
    rig.frames_idle(&mut tab);
    assert_eq!(rig.opens(), 1, "a file that is as it was is not opened again");
    // another program saves it
    rig.change("a.boxes", b"second version, longer");
    rig.until(&mut tab, "the file is opened again", |_| rig.opens() == 2);
    rig.settled(&mut tab);
    assert_eq!(rig.seen.opens()[1].bytes, b"second version, longer");
    assert_eq!(tab.current.as_deref(), Some("p2"), "the page stays");
    assert!((tab.camera.zoom - zoom).abs() < 0.001 && !tab.fit_due, "the view stays");
    assert!(!tab.shown().unwrap().page.layers[0].visible, "the layer the person hid stays hidden");
    // the Reload button opens it again whatever it looks like
    rig.reload(&mut tab);
    rig.until(&mut tab, "the third open", |_| rig.opens() == 3);
    rig.settled(&mut tab);
    assert!(tab.notes.reload_error.is_none() && !tab.notes.file_gone);
    rig.assert_untouched();
}

// spec: EXT-382
#[test]
fn ext_382_a_file_that_is_gone_keeps_what_was_read_and_says_so_and_a_picture_that_is_gone_keeps_the_picture() {
    let script = Script { page: PageOut::Picture { png: png(), from: 1, until: 1 }, ..Script::default() };
    let rig = rig("diagram-tab-reload-gone", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1);
    // the file changes, and after the new open the helper has no picture any more (the output folder was emptied, and the page leaves none out of its second answers on)
    rig.change("a.boxes", b"changed");
    rig.until(&mut tab, "the note that a picture is gone", |t| t.notes.picture_gone);
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1, "the picture that was on screen stays");
    assert_eq!(rig.page_requests(), 3, "the page was asked for again after the reopen and once more because a picture was gone, never again");
    // the file goes away: the diagram stays as it was read and the tab says so
    std::fs::remove_file(rig.vault.join("a.boxes")).unwrap();
    rig.bump();
    rig.until(&mut tab, "the note that the file is gone", |t| t.notes.file_gone);
    assert!(tab.shown().is_some() && matches!(tab.stage, Stage::Open));
}

// spec: EXT-384
#[test]
fn ext_384_closing_the_tab_ends_the_session_and_two_tabs_share_one_helper() {
    let rig = rig("diagram-tab-life", Script::default());
    rig.file("a.boxes", b"a");
    rig.file("b.boxes", b"b");
    let (mut a, mut b) = (rig.tab("a.boxes"), rig.tab("b.boxes"));
    rig.settled(&mut a);
    rig.settled(&mut b);
    assert_eq!(rig.seen.launches.load(Ordering::SeqCst), 1, "one helper serves both diagrams");
    assert_eq!(rig.opens(), 2);
    drop(a);
    poll_until("the session of the first is closed", || rig.seen.closes.lock().unwrap().len() == 1);
    rig.frame(&mut b, vec![]);
    assert!(matches!(b.stage, Stage::Open), "the other diagram is not affected");
    drop(b);
    poll_until("both sessions are closed", || rig.seen.closes.lock().unwrap().len() == 2);
    rig.assert_untouched();
}

// spec: EXT-384, EXT-365
#[test]
fn ext_384_switching_the_add_on_off_ends_the_session_and_the_note_says_which_add_on_and_back_on_the_page_returns() {
    let rig = rig("diagram-tab-addon", Script::default());
    rig.file("a.boxes", b"a");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.goto("p2");
    rig.show(&mut tab, "p2");
    // the add-on is switched off
    let mut off = format(&[".boxes.txt"]);
    off.on = false;
    rig.set_formats(vec![off]);
    rig.frame(&mut tab, vec![]);
    assert!(matches!(&tab.stage, Stage::Unavailable(Unavailable::Off { addon, .. }) if addon == ADDON));
    assert!(tab.session.is_none() && tab.cache.is_empty());
    poll_until("the session is closed", || rig.seen.closes.lock().unwrap().len() == 1);
    // back on: the diagram opens again at the page it was at
    rig.set_formats(vec![format(&[".boxes.txt"])]);
    rig.settled(&mut tab);
    assert_eq!((rig.opens(), tab.current.as_deref()), (2, Some("p2")));
    // an update of the add-on (another version) starts the diagram again
    let mut newer = format(&[".boxes.txt"]);
    newer.version = "2.0.0".to_string();
    rig.set_formats(vec![newer]);
    rig.until(&mut tab, "the third open", |_| rig.opens() == 3);
    rig.settled(&mut tab);
    // the add-on is removed: no add-on opens it
    rig.set_formats(vec![]);
    rig.frame(&mut tab, vec![]);
    assert!(matches!(tab.stage, Stage::NoAddon) && tab.session.is_none());
    // a helper that does not speak the feature: its formats are disabled and the note names the reason
    let mut lacking = format(&[".boxes.txt"]);
    lacking.disabled = Some("it needs `diagrams`".to_string());
    rig.set_formats(vec![lacking]);
    rig.frame(&mut tab, vec![]);
    assert!(matches!(&tab.stage, Stage::Unavailable(Unavailable::Disabled { why, .. }) if why.contains("`diagrams`")));
    rig.assert_untouched();
}

// spec: EXT-385
#[test]
fn ext_385_nothing_a_person_does_in_the_tab_changes_the_file_of_the_vault() {
    let script = Script { read_only: Some("view only format"), page: PageOut::Picture { png: png(), from: 1, until: usize::MAX }, ..Script::default() };
    let rig = rig("diagram-tab-untouched", script);
    rig.file("a.boxes", b"bytes of a diagram");
    rig.file("sub-b.boxes.txt", b"bytes of another one");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    rig.assert_untouched();
    tab.goto("p2");
    rig.show(&mut tab, "p2");
    tab.set_layer("l1", false);
    rig.frame(&mut tab, vec![key(Key::Plus), key(Key::Minus), key(Key::Num0)]);
    rig.reload(&mut tab);
    rig.settled(&mut tab);
    rig.assert_untouched();
    let mut other = rig.tab("sub-b.boxes.txt");
    rig.settled(&mut other);
    assert!(other.meta.as_ref().is_some_and(|m| m.read_only_suffix) && other.read_only().is_some(), "a file of a read-only suffix opens read-only");
    // (a reload closes the session it had in the helper too)
    let before = rig.seen.closes.lock().unwrap().len();
    drop(tab);
    drop(other);
    poll_until("the sessions are closed", || rig.seen.closes.lock().unwrap().len() == before + 2);
    rig.assert_untouched();
}

// spec: EXT-386
#[test]
fn ext_386_an_idle_diagram_asks_for_no_frame_and_a_page_of_twice_the_items_off_the_screen_costs_no_more_shapes() {
    let shapes = |n: usize| {
        let items = (0..n).map(|i| boxed(&format!("i{i}"), [5000.0 + 10.0 * i as f64, 5000.0, 8.0, 8.0])).collect();
        let rig = rig(&format!("diagram-tab-offscreen-{n}"), script_with(page_of(items)));
        rig.file("a.boxes", b"boxes");
        let mut tab = rig.tab("a.boxes");
        rig.settled(&mut tab);
        // the view shows the top left corner of the page, where no item is
        tab.camera.zoom = 1.0;
        tab.camera.offset = Vec2::ZERO;
        rig.frames_idle(&mut tab);
        let done = rig.frame(&mut tab, vec![]);
        (done.shapes, done.repaint)
    };
    let (few, idle) = shapes(40);
    let (many, _) = shapes(80);
    assert_eq!(few, many, "80 items off the screen make as many shapes as 40");
    assert_eq!(idle, Duration::MAX, "nothing moves and nothing asks for another frame");
}

// spec: EXT-387
#[test]
fn ext_387_the_canvas_has_a_name_and_the_texts_of_the_page_as_its_description_bounded() {
    let mut labelled = boxed("t", [10.0, 10.0, 80.0, 30.0]);
    let run = |text: &str| Run { text: text.to_string(), bold: false, italic: false, underline: false, strike: false, size: 12.0, paint: None, mono: false };
    labelled.texts = vec![TextBox { rect: [10.0, 10.0, 80.0, 30.0], rotation: 0.0, align: TextAlign::Center, valign: VerticalAlign::Middle, wrap: false, background: None, runs: vec![run("Router "), run("one")] }];
    let mut long = boxed("long", [10.0, 60.0, 80.0, 30.0]);
    long.texts =
        (0..200).map(|i| TextBox { rect: [10.0, 60.0, 80.0, 30.0], rotation: 0.0, align: TextAlign::Start, valign: VerticalAlign::Top, wrap: false, background: None, runs: vec![run(&format!("{i} {}", "x".repeat(100)))] }).collect();
    let rig = rig("diagram-tab-a11y", script_with(page_of(vec![labelled, long])));
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    rig.ctx.enable_accesskit();
    let done = rig.frame(&mut tab, vec![]);
    let canvas = done.labels.iter().find(|l| l.contains("a.boxes")).unwrap_or_else(|| panic!("the canvas has a name: {:?}", done.labels));
    assert!(canvas.contains("Page 1") && canvas.contains("Router one"), "{canvas}");
    assert!(canvas.chars().count() <= 1500, "the description is bounded: {} characters", canvas.chars().count());
    // (the zoom, layers and reload buttons are named for a screen reader as their tooltips are)
    assert!(done.labels.iter().any(|l| *l == crate::i18n::tr("diagram-zoom-in")), "{:?}", done.labels);
    rig.assert_untouched();
}

// spec: EXT-381
#[test]
fn ext_381_a_reload_or_a_gone_picture_never_moves_the_tab_to_another_page() {
    let rig = rig("diagram-tab-no-steal", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.request_page("p2".to_string(), Why::Gone);
    assert!(tab.target.is_none(), "only the person's choice is the page the tab goes to");
    rig.until(&mut tab, "the request is over", |t| t.want.is_none());
    assert_eq!(tab.current.as_deref(), Some("p1"), "the page that was asked for by the tab itself did not take the view");
    assert!(tab.cache.iter().all(|(k, _)| k == "p1"), "and it was not kept");
    rig.assert_untouched();
}

// spec: EXT-381
#[test]
fn ext_381_a_page_that_may_be_old_is_asked_for_again_when_it_is_shown_and_the_page_shown_is_left_alone() {
    let rig = rig("diagram-tab-stale", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.goto("p2");
    rig.show(&mut tab, "p2");
    tab.mark_stale("p1");
    let before = rig.page_requests();
    tab.goto("p1");
    assert_eq!(tab.current.as_deref(), Some("p1"), "it is shown at once");
    rig.settled(&mut tab);
    assert_eq!(rig.page_requests(), before + 1, "and asked for again");
    assert!(!tab.shown().unwrap().stale);
    // the page shown while its reload is on its way: a click on its tab does nothing
    tab.mark_stale("p1");
    tab.request_page("p1".to_string(), Why::Reload);
    tab.goto("p1");
    rig.settled(&mut tab);
    assert_eq!(rig.page_requests(), before + 2, "one request, not two");
    // a request that was cancelled leaves the page old
    tab.request_page("p1".to_string(), Why::Reload);
    tab.goto("p2");
    assert!(tab.cache.iter().any(|(k, s)| k == "p1" && s.stale));
    rig.assert_untouched();
}

// spec: EXT-380
#[test]
fn ext_380_a_page_that_is_left_lets_its_pictures_go_and_has_them_again_when_it_is_shown() {
    let script = Script { page: PageOut::Picture { png: png(), from: 1, until: usize::MAX }, ..Script::default() };
    let rig = rig("diagram-tab-release", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1);
    tab.goto("p2");
    rig.settled(&mut tab);
    let (_, hidden) = tab.cache.iter().find(|(k, _)| k == "p1").expect("the page is kept");
    assert!(hidden.pictures.textures().is_empty() && hidden.stale, "a page that is not shown holds no textures: the budget is the tab's");
    tab.goto("p1");
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1, "they come back with the page");
    rig.assert_untouched();
}

// spec: EXT-380
#[test]
fn ext_380_a_picture_of_a_file_that_changed_and_cannot_be_decoded_is_failed_and_the_old_one_is_not_shown() {
    let script = Script { page: PageOut::PictureThenGarbage { png: png() }, ..Script::default() };
    let rig = rig("diagram-tab-garbage", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1);
    rig.change("a.boxes", b"changed");
    rig.until(&mut tab, "the file is opened again", |_| rig.opens() == 2);
    rig.settled(&mut tab);
    let shown = tab.shown().unwrap();
    let pic = shown.page.items[0].picture.as_ref().unwrap();
    assert!(matches!(shown.pictures.state(pic), crate::diagram::PictureState::Failed), "the new file is no picture: it is failed");
    assert!(shown.pictures.textures().is_empty(), "the old picture is not shown as if it were the new one");
    assert!(!tab.notes.picture_gone, "it was not gone");
}

// spec: EXT-379
#[test]
fn ext_379_the_cursor_of_the_canvas_is_only_set_over_the_canvas() {
    let rig = rig("diagram-tab-cursor", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    let over = tab.canvas.center();
    assert_eq!(rig.frame(&mut tab, vec![Event::PointerMoved(over)]).cursor, egui::CursorIcon::Grab);
    let elsewhere = Pos2::new(tab.canvas.max.x - 2.0, 4.0);
    assert!(!tab.canvas.contains(elsewhere));
    assert_eq!(rig.frame(&mut tab, vec![Event::PointerMoved(elsewhere)]).cursor, egui::CursorIcon::Default, "the rest of the window keeps its cursor");
}

// spec: EXT-382
#[test]
fn ext_382_a_reopen_while_the_person_is_switching_asks_for_the_page_the_person_chose() {
    let rig = rig("diagram-tab-reopen-target", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.goto("p2");
    assert_eq!(tab.target.as_deref(), Some("p2"));
    let opened = tab.opened.clone().unwrap();
    tab.reopened(opened, None);
    assert_eq!(tab.target.as_deref(), Some("p2"), "the switch of the person is not cancelled");
    let want = tab.want.as_ref().expect("a page is on its way");
    assert_eq!((want.id.as_str(), want.why), ("p2", Why::Switch));
    assert!(tab.cache.iter().all(|(_, s)| s.stale), "the page shown stays and is marked old");
    rig.show(&mut tab, "p2");
    rig.settled(&mut tab);
    assert!(tab.target.is_none() && !tab.shown().unwrap().stale);
    rig.assert_untouched();
}

// spec: EXT-382
#[test]
fn ext_382_a_reopen_without_the_page_the_person_chose_drops_the_switch_and_reloads_the_page_shown() {
    let rig = rig("diagram-tab-reopen-gone-target", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.goto("p2");
    let mut opened = tab.opened.clone().unwrap();
    opened.pages.retain(|p| p.id == "p1");
    tab.reopened(opened, None);
    assert!(tab.target.is_none(), "the page is gone: nobody waits for it");
    let want = tab.want.as_ref().expect("the page shown is read again");
    assert_eq!((want.id.as_str(), want.why), ("p1", Why::Reload));
    rig.settled(&mut tab);
    assert_eq!(tab.current.as_deref(), Some("p1"));
    rig.assert_untouched();
}

// spec: EXT-380
#[test]
fn ext_380_the_pictures_of_a_page_that_is_asked_for_again_are_loading_and_failed_only_when_the_request_failed() {
    use crate::diagram::PictureState;
    let script = Script { page: PageOut::Picture { png: png(), from: 1, until: usize::MAX }, ..Script::default() };
    let rig = rig("diagram-tab-loading-after-release", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    tab.goto("p2");
    rig.settled(&mut tab);
    let pic = tab.cache.iter().find(|(k, _)| k == "p1").unwrap().1.page.items[0].picture.clone().unwrap();
    let (_, hidden) = tab.cache.iter().find(|(k, _)| k == "p1").unwrap();
    assert!(matches!(hidden.pictures.state(&pic), PictureState::Loading), "let go is not failed");
    // the page is shown again and on its way: loading, until it arrives
    tab.goto("p1");
    assert!(tab.want.is_some());
    assert!(matches!(tab.shown().unwrap().pictures.state(&pic), PictureState::Loading));
    rig.settled(&mut tab);
    assert_eq!(tab.shown().unwrap().pictures.textures().len(), 1, "arrived");
}

// spec: EXT-380
#[test]
fn ext_380_a_failed_request_and_a_file_over_the_limit_are_failed_pictures_and_a_released_page_is_loading() {
    use super::pictures::Pictures;
    const MAX_PICTURES: usize = 256;
    use crate::diagram::PictureState;
    use shale_source_protocol::{Picture, PictureMedia};
    let pic = |name: &str| Picture { file: name.to_string(), bytes: 1, media: PictureMedia::Png, rect: None };
    let mut none = Pictures::default();
    assert!(matches!(none.state(&pic("a.png")), PictureState::Loading), "a page that was let go: on its way");
    none.request_failed();
    assert!(matches!(none.state(&pic("a.png")), PictureState::Failed), "its request failed");
    none.release();
    assert!(matches!(none.state(&pic("a.png")), PictureState::Loading), "asked for again");
    let rig = rig("diagram-tab-picture-limit", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    let mut page = tab.shown().unwrap().page.clone();
    page.items = (0..=MAX_PICTURES)
        .map(|i| {
            let mut item = boxed(&format!("i{i}"), [0.0, 0.0, 10.0, 10.0]);
            item.picture = Some(pic(&format!("f{i}.png")));
            item
        })
        .collect();
    let mut many = Pictures::start(&page, tab.session.as_ref().unwrap(), None);
    assert!(matches!(many.state(&pic("f0.png")), PictureState::Loading));
    assert!(matches!(many.state(&pic(&format!("f{MAX_PICTURES}.png"))), PictureState::Failed), "over the limit");
    many.request_failed();
    assert!(matches!(many.state(&pic("f0.png")), PictureState::Loading), "a page whose pictures were asked for is not failed by it");
}

// spec: EXT-395
#[test]
fn ext_395_a_link_to_a_page_by_its_name_shows_that_page_when_the_diagram_is_open_and_an_unknown_name_is_said() {
    let rig = rig("diagram-tab-want-page", Script::default());
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    tab.want_page = Some("Page 2".to_string());
    rig.until(&mut tab, "page two is shown", |t| t.current.as_deref() == Some("p2") && t.want.is_none());
    assert!(tab.want_page.is_none(), "the link was followed once");
    tab.want_page = Some("Nope".to_string());
    rig.frame(&mut tab, vec![]);
    assert!(tab.notes.page_error.as_deref().is_some_and(|e| e.contains("There is no page named Nope.")), "{:?}", tab.notes.page_error);
    assert_eq!(tab.current.as_deref(), Some("p2"), "the page that was shown stays");
    let mut tabs = super::DiagramTabs::default();
    tabs.ask_page(Path::new("b.boxes"), "Page 2");
    assert_eq!(tabs.want_pages.get(Path::new("b.boxes")).map(String::as_str), Some("Page 2"), "a tab that is not made yet takes it with its first frame");
    rig.assert_untouched();
}

// spec: EXT-395
#[test]
fn ext_395_a_page_asked_for_by_a_link_is_forgotten_when_the_vault_is_left_or_the_file_goes_and_a_name_is_found_trimmed() {
    let mut tabs = super::DiagramTabs::default();
    tabs.ask_page(Path::new("a.boxes"), "Page 2");
    tabs.ask_page(Path::new("Folder/b.boxes"), "Page 2");
    tabs.drop_below(Path::new("Folder"));
    assert!(tabs.want_pages.contains_key(Path::new("a.boxes")) && !tabs.want_pages.contains_key(Path::new("Folder/b.boxes")), "a file that went to the trash");
    tabs.clear();
    assert!(tabs.want_pages.is_empty(), "the vault was left: a file of the same name in the next one does not jump to the old page");
    let script = Script { pages: vec![("p1", "Page 1"), ("p2", "Page 2 ")], ..Script::default() };
    let rig = rig("diagram-tab-trimmed", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    tab.want_page = Some("Page 2".to_string());
    rig.until(&mut tab, "page two is shown", |t| t.current.as_deref() == Some("p2") && t.want.is_none());
}

// spec: EXT-345
#[test]
fn ext_345_the_notes_of_a_page_are_shown_apart_from_the_notes_of_the_file_and_follow_the_page() {
    let rig = rig("diagram-tab-page-notes", Script { notes: vec!["a note about the file"], page_notes: vec!["no gradient on this page"], ..Script::default() });
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    rig.settled(&mut tab);
    assert_eq!(tab.opened.as_ref().map(|o| o.notes.clone()), Some(vec!["a note about the file".to_string()]));
    assert_eq!(tab.shown().map(|s| s.notes.clone()), Some(vec!["no gradient on this page".to_string()]), "the notes of the page are the page's, not the file's");
    tab.goto("p2");
    rig.until(&mut tab, "page two is shown", |t| t.current.as_deref() == Some("p2") && t.want.is_none());
    assert_eq!(tab.shown().map(|s| s.notes.clone()), Some(vec!["no gradient on this page".to_string()]), "each page has its own");
    assert!(tab.cache.iter().all(|(_, s)| s.notes.len() == 1) && tab.opened.as_ref().is_some_and(|o| o.notes.len() == 1), "the page's notes do not grow the file's");
    rig.assert_untouched();
}

// spec: EXT-363, EXT-476
#[test]
fn ext_363_a_page_asked_for_by_its_id_is_shown_and_a_page_that_is_gone_leaves_the_first() {
    let script = Script { pages: vec![("p1", "Same"), ("p2", "Same")], ..Script::default() };
    let rig = rig("diagram-tab-want-page-id", script);
    rig.file("a.boxes", b"boxes");
    let mut tab = rig.tab("a.boxes");
    tab.want_page_id = Some("p2".to_string());
    rig.until(&mut tab, "page two is shown", |t| t.current.as_deref() == Some("p2") && t.want.is_none());
    assert!(tab.want_page_id.is_none(), "taken once");
    tab.want_page_id = Some("zz".to_string());
    rig.frame(&mut tab, vec![]);
    assert_eq!((tab.current.as_deref(), tab.want_page_id.is_none()), (Some("p2"), true), "a page that is gone: nothing moves, nothing is said");
    let mut tabs = super::DiagramTabs::default();
    tabs.ask_page_id(Path::new("b.boxes"), "p2");
    tabs.ask_page_id(Path::new("Folder/c.boxes"), "p2");
    tabs.drop_below(Path::new("Folder"));
    assert_eq!(tabs.want_page_ids.keys().collect::<Vec<_>>(), [Path::new("b.boxes")]);
    tabs.clear();
    assert!(tabs.want_page_ids.is_empty());
    rig.assert_untouched();
}
