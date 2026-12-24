//! The service of the embeds over a made-up source (EXT-362, EXT-388, EXT-389, EXT-470, EXT-394). Nothing is waited for by the clock (DEV-130): each test polls the condition it asserts, and counts
//! what the source was asked.

use super::cache::{Bounds, PageCache, PageKey};
use super::embedded::Embedded;
use super::service::{Limits, Seen, Service, Want};
use super::source::{Fetched, PageSel};
use super::test_source::{page_of, FakeSource, Mode};
use super::{face, for_export, paint, use_service, Exported, Face, Form, Place};
use crate::ui_test_support::poll_until;
use crate::vault::FileStamp;
use eframe::egui::{self, Context, RawInput};
use shale_source_protocol::PictureMedia;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use test_dir::TestDir;

fn at(n: u64) -> Option<SystemTime> {
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(n))
}

struct Rig {
    dir: TestDir,
    ctx: Context,
    source: Arc<FakeSource>,
    service: Service,
}

fn rig(tag: &str) -> Rig {
    rig_with(tag, Bounds::STANDARD, Limits::STANDARD)
}

fn rig_with(tag: &str, bounds: Bounds, limits: Limits) -> Rig {
    let source = FakeSource::new();
    let service = Service::new(bounds, limits);
    service.set_source(Some(source.clone()));
    Rig { dir: TestDir::new(tag), ctx: Context::default(), source, service }
}

impl Rig {
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join(name);
        crate::fsutil::write_atomic(&path, bytes).unwrap();
        path
    }

    fn look(&self, name: &str, page: &PageSel, stamp: Option<SystemTime>, visible: bool) -> Seen {
        let abs = self.dir.join(name);
        self.service.look(&self.ctx, &Want { rel: Path::new(name), abs: &abs, stamp, page, visible })
    }

    /// Looks until the page is there.
    fn ready(&self, name: &str, page: &PageSel, stamp: Option<SystemTime>) -> Arc<Embedded> {
        let mut got = None;
        poll_until(name, || match self.look(name, page, stamp, true) {
            Seen::Ready(e) => {
                got = Some(e);
                true
            }
            Seen::Failed(why) => panic!("failed: {why}"),
            _ => false,
        });
        got.unwrap()
    }
}

// spec: EXT-388, EXT-362
#[test]
fn ext_388_the_first_page_is_shown_and_a_page_is_picked_by_its_name_and_an_unknown_one_is_said_in_words() {
    let r = rig("embed-service-pages");
    r.file("a.fake", b"abc");
    assert_eq!(r.ready("a.fake", &PageSel::First, at(1)).page.name, "First");
    assert_eq!(r.ready("a.fake", &PageSel::of(Some(" Second ")), at(1)).page.name, "Second", "the name is trimmed");
    assert_eq!(r.ready("a.fake", &PageSel::of(Some("  ")), at(1)).page.name, "First", "an empty name is the first page");
    let mut said = None;
    poll_until("the unknown page", || match r.look("a.fake", &PageSel::of(Some("Nope")), at(1), true) {
        Seen::Failed(why) => {
            said = Some(why);
            true
        }
        _ => false,
    });
    assert_eq!(said.unwrap(), "There is no page named Nope.");
}

// spec: EXT-389, EXT-362
#[test]
fn ext_389_the_same_bytes_at_the_same_version_open_no_second_session_and_another_page_or_version_does() {
    let r = rig("embed-service-digest");
    r.file("a.fake", b"same");
    r.file("b.fake", b"same");
    r.ready("a.fake", &PageSel::First, at(1));
    assert_eq!(r.source.fetched(), 1);
    r.ready("b.fake", &PageSel::First, at(1));
    assert_eq!(r.source.fetched(), 1, "another file with the same bytes is the same page");
    r.ready("a.fake", &PageSel::of(Some("Second")), at(1));
    assert_eq!(r.source.fetched(), 2, "another page of it is another request");
    *r.source.version.lock().unwrap() = "2.0.0".to_string();
    r.ready("a.fake", &PageSel::First, at(1));
    poll_until("the new version is read", || r.source.fetched() == 3);
}

// spec: EXT-389
#[test]
fn ext_389_a_changed_file_is_read_again_and_the_old_page_stays_until_then_and_a_touched_one_is_not() {
    let r = rig("embed-service-changed");
    let path = r.file("a.fake", b"one");
    assert_eq!(r.ready("a.fake", &PageSel::First, at(1)).page.items.len(), 3);
    // the index sees a new time but the bytes are the same: the page is the cached one, no session
    assert!(matches!(r.look("a.fake", &PageSel::First, at(2), true), Seen::Ready(_)));
    poll_until("the touched file is looked at", || r.service.counts().0 == 0 && r.source.fetched() == 1);
    let before = FileStamp::of(&path);
    crate::fsutil::write_atomic(&path, b"three").unwrap();
    let again = r.look("a.fake", &PageSel::First, at(3), true);
    assert!(matches!(again, Seen::Ready(ref e) if e.page.items.len() == 3), "the old page stays until the new one is there");
    poll_until("the new page", || matches!(r.look("a.fake", &PageSel::First, at(3), true), Seen::Ready(e) if e.page.items.len() == 5));
    assert_eq!(r.source.fetched(), 2);
    assert_ne!(FileStamp::of(&path), before, "the test's own change is the only one");
}

// spec: EXT-470
#[test]
fn ext_470_an_embed_that_failed_is_not_tried_every_frame_but_when_the_file_or_the_add_on_changes() {
    let r = rig("embed-service-failed");
    r.file("a.fake", b"abc");
    r.source.set(Mode::Broken);
    let mut said = None;
    poll_until("the failure", || match r.look("a.fake", &PageSel::First, at(1), true) {
        Seen::Failed(why) => {
            said = Some(why);
            true
        }
        _ => false,
    });
    assert_eq!(said.unwrap(), "The file is damaged.");
    for _ in 0..50 {
        assert!(matches!(r.look("a.fake", &PageSel::First, at(1), true), Seen::Failed(_)));
    }
    assert_eq!(r.source.fetched(), 1, "fifty frames asked the add-on nothing");
    r.source.set(Mode::Usable);
    *r.source.version.lock().unwrap() = "1.0.1".to_string();
    r.ready("a.fake", &PageSel::First, at(1));
    assert_eq!(r.source.fetched(), 2, "a new version of the add-on is another try");
}

// spec: EXT-470
#[test]
fn ext_470_an_embed_that_is_not_on_the_screen_starts_nothing_and_at_most_the_bounds_run_and_wait() {
    let r = rig_with("embed-service-bounds", Bounds::STANDARD, Limits { running: 1, queued: 1, records: 100, ..Limits::STANDARD });
    for name in ["a.fake", "b.fake", "c.fake", "d.fake"] {
        r.file(name, name.as_bytes());
    }
    assert!(matches!(r.look("a.fake", &PageSel::First, at(1), false), Seen::Loading));
    assert_eq!((r.service.counts().0, r.service.counts().1, r.source.fetched()), (0, 0, 0), "no frame work for an embed off the screen");
    r.source.hold.store(true, Ordering::SeqCst);
    r.look("a.fake", &PageSel::First, at(1), true);
    poll_until("the first job runs", || r.source.fetched() == 1);
    r.look("b.fake", &PageSel::First, at(1), true);
    r.look("c.fake", &PageSel::First, at(1), true);
    r.look("d.fake", &PageSel::First, at(1), true);
    assert_eq!((r.service.counts().0, r.service.counts().1), (1, 1), "one runs, one waits, the others ask again at their next frame");
    r.source.hold.store(false, Ordering::SeqCst);
    for name in ["a.fake", "b.fake", "c.fake", "d.fake"] {
        r.ready(name, &PageSel::First, at(1));
    }
    assert_eq!(r.source.fetched(), 4);
}

// spec: EXT-470
#[test]
fn ext_470_an_idle_embed_asks_for_no_frame() {
    let r = rig("embed-service-idle");
    r.file("a.fake", b"abc");
    r.ready("a.fake", &PageSel::First, at(1));
    // (the first two frames take in the repaint that the job asked for when it was done; the ones after them ask for none)
    for n in 0..4 {
        let mut out = r.ctx.run_ui(RawInput::default(), |_ui| {
            assert!(matches!(r.look("a.fake", &PageSel::First, at(1), true), Seen::Ready(_)));
        });
        out.textures_delta.clear();
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        if n > 1 {
            assert_eq!(delay, Duration::MAX, "nothing asks for a repaint");
        }
    }
    assert_eq!(r.source.fetched(), 1);
}

// spec: EXT-388
#[test]
fn ext_388_without_the_add_on_nothing_is_claimed_and_a_switched_off_one_says_why_and_nothing_is_fetched() {
    let r = rig("embed-service-off");
    r.file("a.fake", b"abc");
    r.file("a.txt", b"abc");
    r.source.set(Mode::Absent);
    assert!(matches!(r.look("a.fake", &PageSel::First, at(1), true), Seen::Unclaimed));
    r.source.set(Mode::Off);
    assert!(matches!(r.look("a.fake", &PageSel::First, at(1), true), Seen::Unavailable(ref why) if why == "The add-on Fake is switched off."));
    assert!(matches!(r.look("a.txt", &PageSel::First, at(1), true), Seen::Unclaimed), "another suffix is no claim");
    r.service.set_source(None);
    assert!(matches!(r.look("a.fake", &PageSel::First, at(1), true), Seen::Unclaimed), "no source: no add-on");
    assert_eq!(r.source.fetched(), 0);
}

// spec: EXT-389
#[test]
fn ext_389_an_export_blocks_its_own_thread_shares_the_cache_and_can_be_cancelled() {
    let r = rig("embed-service-blocking");
    let abs = r.file("a.fake", b"abc");
    let got = r.service.get_blocking(Path::new("a.fake"), &abs, &PageSel::First, &|| false);
    assert!(matches!(got, Seen::Ready(ref e) if e.page.items.len() == 3));
    let again = r.service.get_blocking(Path::new("a.fake"), &abs, &PageSel::First, &|| false);
    assert!(matches!(again, Seen::Ready(_)));
    assert_eq!(r.source.fetched(), 1, "the second page is the cached one");
    let other = r.file("b.fake", b"other bytes");
    r.source.hold.store(true, Ordering::SeqCst);
    // (the first look, after the file was read, says no; the later ones, in the fetch, say yes)
    let looks = std::cell::Cell::new(0);
    let stopped = r.service.get_blocking(Path::new("b.fake"), &other, &PageSel::First, &|| {
        looks.set(looks.get() + 1);
        looks.get() > 1
    });
    assert!(matches!(stopped, Seen::Failed(_)), "cancelled: a sentence, no page");
    assert_eq!(r.source.saw_cancel.load(Ordering::SeqCst), 1, "the session was told to stop");
    r.source.hold.store(false, Ordering::SeqCst);
}

// spec: EXT-470
#[test]
fn ext_470_cancel_all_ends_what_runs_and_drops_what_waits() {
    let r = rig_with("embed-service-cancel", Bounds::STANDARD, Limits { running: 1, queued: 4, records: 100, ..Limits::STANDARD });
    r.file("a.fake", b"a");
    r.file("b.fake", b"b");
    r.source.hold.store(true, Ordering::SeqCst);
    r.look("a.fake", &PageSel::First, at(1), true);
    poll_until("it runs", || r.source.fetched() == 1);
    r.look("b.fake", &PageSel::First, at(1), true);
    assert_eq!((r.service.counts().0, r.service.counts().1), (1, 1));
    r.service.cancel_all();
    poll_until("the job saw the cancel and ended", || r.source.saw_cancel.load(Ordering::SeqCst) == 1 && r.service.counts().0 == 0);
    assert_eq!(r.service.counts().1, 0, "what waited is dropped");
    r.source.hold.store(false, Ordering::SeqCst);
    r.ready("b.fake", &PageSel::First, at(1));
}

// spec: EXT-389
#[test]
fn ext_389_the_cache_is_a_plain_lru_bounded_by_pages_items_and_bytes() {
    let page = |n: usize| Arc::new(Embedded::new(Fetched { page: page_of("p", "P", n), pictures: Vec::new() }));
    let key = |d: &str| PageKey { digest: d.to_string(), addon: "a".into(), version: "1".into(), page: PageSel::First };
    let mut cache = PageCache::new(Bounds { pages: 2, items: 100, bytes: usize::MAX });
    cache.insert(key("a"), page(1));
    cache.insert(key("b"), page(1));
    assert!(cache.get(&key("a")).is_some(), "a is now the one used last");
    cache.insert(key("c"), page(1));
    assert_eq!(cache.keys(), vec![key("a"), key("c")], "b, used longest ago, went");
    cache.insert(key("d"), page(60));
    cache.insert(key("e"), page(60));
    assert_eq!(cache.keys(), vec![key("e")], "by items: the bound is 100 and a page that is just made stays even when it alone is over");
    let mut small = PageCache::new(Bounds { pages: 10, items: 1000, bytes: 1000 });
    small.insert(key("x"), page(1));
    small.insert(key("y"), page(1));
    assert_eq!(small.keys(), vec![key("y")], "by bytes: one page is about 600 bytes");
    assert_eq!(cache.len(), 1);
    let newer = page(2);
    cache.insert(key("e"), newer);
    assert_eq!(cache.len(), 1, "the same key is replaced");
}

// spec: EXT-389
#[test]
fn ext_389_a_picture_that_does_not_pass_the_checks_is_left_out_and_the_bytes_of_a_good_one_are_kept() {
    let good = crate::media::png_bytes(&egui::ColorImage::new([4, 4], vec![egui::Color32::RED; 16])).unwrap();
    let mut page = page_of("p", "P", 0);
    let mut item = shale_source_protocol::DisplayItem::new("pic", "l1", shale_source_protocol::ItemKind::Picture, [0.0, 0.0, 10.0, 10.0]);
    let named = |file: &str| shale_source_protocol::Picture { file: file.to_string(), bytes: 1, media: PictureMedia::Png, rect: None };
    item.picture = Some(named("good.png"));
    page.items.push(item);
    let pictures = vec![
        ("good.png".to_string(), PictureMedia::Png, good.clone()),
        ("bad.png".to_string(), PictureMedia::Png, b"not a picture".to_vec()),
        ("svg.svg".to_string(), PictureMedia::Svg, b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"><image href=\"https://example.invalid/x.png\"/></svg>".to_vec()),
    ];
    let held = Embedded::new(Fetched { page, pictures });
    assert_eq!(held.picture_bytes(&named("good.png")).as_deref(), Some(&good));
    assert!(held.picture_bytes(&named("bad.png")).is_none(), "not a PNG");
    assert!(held.picture_bytes(&named("svg.svg")).is_none(), "an SVG that names an address outside itself");
    let ctx = Context::default();
    assert!(matches!(held.state(&ctx, &named("good.png")), crate::diagram::PictureState::Ready(_)));
    assert!(matches!(held.state(&ctx, &named("bad.png")), crate::diagram::PictureState::Failed));
}

// spec: EXT-394
#[test]
fn ext_394_looking_reading_and_exporting_leave_the_file_byte_for_byte_and_stamp_for_stamp() {
    let r = rig("embed-service-untouched");
    let path = r.file("a.fake", b"abc");
    let before = (std::fs::read(&path).unwrap(), FileStamp::of(&path));
    r.ready("a.fake", &PageSel::First, at(1));
    r.service.get_blocking(Path::new("a.fake"), &path, &PageSel::of(Some("Second")), &|| false);
    r.service.cancel_all();
    assert_eq!((std::fs::read(&path).unwrap(), FileStamp::of(&path)), before);
    assert_eq!(std::fs::read_dir(&*r.dir).unwrap().count(), 1, "no file was made");
}

fn place<'a>(rel: &'a Path, abs: &'a Path, heading: Option<&'a str>, width: Option<f32>) -> Place<'a> {
    Place { rel, abs, stamp: at(1), heading, width, height: None, max_w: 600.0, visible: true }
}

// spec: EXT-388
#[test]
fn ext_388_an_embed_is_fitted_to_the_width_the_link_can_ask_for_a_size_and_the_page_is_painted() {
    let r = rig("embed-face");
    let abs = r.file("a.fake", b"abc");
    let _own = use_service(r.service.clone());
    let mut got = None;
    poll_until("the page", || match face(&r.ctx, &place(Path::new("a.fake"), &abs, None, None)) {
        Some(Face::Page(held, size)) => {
            got = Some((held, size));
            true
        }
        _ => false,
    });
    let (held, size) = got.unwrap();
    assert!(size.x <= 600.0 && size.x > 0.0 && size.y > 0.0, "{size:?}");
    let natural = held.index.framed_size();
    assert!((size.x / size.y - natural.x / natural.y).abs() < 0.01, "the aspect of the page is kept");
    let Some(Face::Page(_, asked)) = face(&r.ctx, &place(Path::new("a.fake"), &abs, None, Some(120.0))) else { panic!("a page") };
    assert_eq!(asked.x, 120.0, "|120");
    let mut out = r.ctx.run_ui(RawInput::default(), |ui| {
        let rect = egui::Rect::from_min_size(egui::Pos2::new(10.0, 10.0), size);
        paint(ui.painter(), ui.ctx(), rect, &held);
    });
    out.textures_delta.clear();
    assert!(!out.shapes.is_empty(), "the page is painted from its display list");
}

// spec: EXT-388
#[test]
fn ext_388_a_file_no_add_on_claims_is_not_an_embed_and_a_failed_or_missing_page_is_a_sentence() {
    let r = rig("embed-face-notice");
    let abs = r.file("a.fake", b"abc");
    let _own = use_service(r.service.clone());
    assert!(face(&r.ctx, &place(Path::new("a.svg"), &abs, None, None)).is_none(), "a.svg is the picture it is");
    r.source.set(Mode::Absent);
    assert!(face(&r.ctx, &place(Path::new("a.x.svg"), &abs, None, None)).is_none(), "without the add-on a.x.svg is the picture it is");
    r.source.set(Mode::Off);
    assert!(matches!(face(&r.ctx, &place(Path::new("a.fake"), &abs, None, None)), Some(Face::Unavailable(ref why)) if why.contains("switched off")));
    r.source.set(Mode::Usable);
    let rel = Path::new("a.x.svg");
    let mut said = None;
    poll_until("the unknown page", || match face(&r.ctx, &place(rel, &abs, Some("Nope"), None)) {
        Some(Face::Notice(why)) => {
            said = Some(why);
            true
        }
        _ => false,
    });
    assert_eq!(said.unwrap(), "There is no page named Nope.", "also a.x.svg goes this way when the add-on is there");
}

// spec: EXT-393
#[test]
fn ext_393_an_export_gets_the_page_as_a_picture_with_a_stable_name_and_a_sentence_when_it_failed() {
    let r = rig("export-picture");
    let abs = r.file("a.fake", b"abcd");
    let _own = use_service(r.service.clone());
    let never = || false;
    let Exported::Picture(first) = for_export(Path::new("a.fake"), &abs, None, Form::Pixels, &never) else { panic!("a picture") };
    assert!(first.svg.starts_with("<?xml") && first.name.starts_with("diagram-") && first.name.len() == "diagram-".len() + 16, "{}", first.name);
    let Exported::Picture(again) = for_export(Path::new("a.fake"), &abs, None, Form::Pixels, &never) else { panic!("a picture") };
    assert_eq!((again.svg.as_str(), again.name.as_str()), (first.svg.as_str(), first.name.as_str()), "the same page is the same picture and name");
    assert_eq!(r.source.fetched(), 1, "and the second was in the cache");
    let Exported::Picture(second) = for_export(Path::new("a.fake"), &abs, Some("Second"), Form::Pixels, &never) else { panic!("a picture") };
    assert_ne!(second.name, first.name);
    assert!(first.pixels(1.0, &|| false).is_ok());
    let Exported::Failed(why) = for_export(Path::new("a.fake"), &abs, Some("Nope"), Form::Pixels, &never) else { panic!("a sentence") };
    assert_eq!(why, "The diagram a.fake is not in the export: There is no page named Nope.");
    r.source.set(Mode::Off);
    assert!(matches!(for_export(Path::new("a.fake"), &abs, None, Form::Pixels, &never), Exported::Unclaimed), "an add-on that is off: the export does what it does for an unknown file");
    r.source.set(Mode::Absent);
    assert!(matches!(for_export(Path::new("a.x.svg"), &abs, None, Form::Pixels, &never), Exported::Unclaimed));
    assert_eq!(std::fs::read(&abs).unwrap(), b"abcd");
}

// spec: EXT-393
#[test]
fn ext_393_the_pixels_of_an_export_hold_the_pictures_of_the_page() {
    let r = rig("export-pixels");
    let abs = r.file("a.fake", b"abcd");
    r.source.pictures.lock().unwrap().push(("pic.png".into(), PictureMedia::Png, crate::media::png_bytes(&egui::ColorImage::new([4, 4], vec![egui::Color32::RED; 16])).unwrap()));
    let _own = use_service(r.service.clone());
    let Exported::Picture(p) = for_export(Path::new("a.fake"), &abs, None, Form::Pixels, &|| false) else { panic!("a picture") };
    let img = p.pixels(1.0, &|| false).unwrap();
    assert!(img.pixels().any(|px| px.0 == [255, 0, 0, 255]), "the red picture is in the pixels, which the SVG text alone would leave out");
}

fn tight(recent: u64) -> Service {
    // (the cache keeps one page, the embeds and the cache together two)
    Service::new(Bounds { pages: 1, items: usize::MAX, bytes: usize::MAX }, Limits { recent, records: 3, held: Bounds { pages: 2, items: usize::MAX, bytes: usize::MAX }, ..Limits::STANDARD })
}

fn rig_over(tag: &str, service: Service) -> Rig {
    let source = FakeSource::new();
    service.set_source(Some(source.clone()));
    Rig { dir: TestDir::new(tag), ctx: Context::default(), source, service }
}

// spec: EXT-470
#[test]
fn ext_470_over_the_bounds_the_page_of_the_embed_looked_at_longest_ago_goes_and_is_asked_for_again() {
    let r = rig_over("embed-service-room", tight(2));
    for name in ["a.fake", "b.fake", "c.fake"] {
        r.file(name, name.as_bytes());
        if name == "c.fake" {
            // (b is on the screen, a is not looked at any more)
            for _ in 0..20 {
                r.look("b.fake", &PageSel::First, at(1), false);
            }
        }
        r.ready(name, &PageSel::First, at(1));
    }
    assert!(matches!(r.look("a.fake", &PageSel::First, at(1), false), Seen::Loading), "the oldest was let go: loading when it is looked at again");
    assert!(matches!(r.look("b.fake", &PageSel::First, at(1), false), Seen::Ready(_)));
    assert!(matches!(r.look("c.fake", &PageSel::First, at(1), false), Seen::Ready(_)));
    assert_eq!(r.source.fetched(), 3);
    // (the others were not looked at for a while, so there is room for this one)
    for _ in 0..20 {
        r.look("c.fake", &PageSel::First, at(1), false);
    }
    r.ready("a.fake", &PageSel::First, at(1));
    assert_eq!(r.source.fetched(), 4, "and it is asked for again when it is on the screen");
}

// spec: EXT-470
#[test]
fn ext_470_the_pages_on_the_screen_stay_and_the_page_that_has_no_room_says_so_and_asks_for_nothing_more() {
    let r = rig_over("embed-service-crowded", tight(50));
    for name in ["a.fake", "b.fake", "c.fake"] {
        r.file(name, name.as_bytes());
    }
    let look = |name: &str| r.look(name, &PageSel::First, at(1), true);
    let mut said = None;
    // (the two are there before the third is asked for: the fetches run side by side, and which page has no room would depend on which came last)
    poll_until("the first two pages are there", || matches!((look("a.fake"), look("b.fake")), (Seen::Ready(_), Seen::Ready(_))));
    poll_until("the third page has no room", || {
        look("a.fake");
        look("b.fake");
        if let Seen::Failed(why) = look("c.fake") {
            said = Some(why);
        }
        said.is_some() || r.source.fetched() > 3
    });
    assert!(said.as_deref().is_some_and(|w| w.contains("Too many large diagrams")), "{said:?}");
    for _ in 0..200 {
        assert!(matches!(look("a.fake"), Seen::Ready(_)) && matches!(look("b.fake"), Seen::Ready(_)));
        assert!(matches!(look("c.fake"), Seen::Failed(_)));
    }
    assert_eq!(r.source.fetched(), 3, "no fetch after it, however often they are looked at");
    // (c is not looked at for a while; the next look asks again)
    for _ in 0..100 {
        look("a.fake");
        look("b.fake");
    }
    assert!(matches!(look("c.fake"), Seen::Loading), "tried again after it was away");
}

// spec: EXT-470
#[test]
fn ext_470_more_embeds_than_the_table_holds_are_not_tried_and_the_ones_in_it_are_not_thrown_away_round_after_round() {
    let limits = Limits { records: 2, ..Limits::STANDARD };
    let r = rig_with("embed-service-table", Bounds::STANDARD, limits);
    let names = ["a.fake", "b.fake", "c.fake", "d.fake"];
    for name in names {
        r.file(name, name.as_bytes());
    }
    let round = || names.map(|n| r.look(n, &PageSel::First, at(1), true));
    poll_until("the two in the table are there", || matches!(round(), [Seen::Ready(_), Seen::Ready(_), _, _]));
    for _ in 0..100 {
        let [a, b, c, d] = round();
        assert!(matches!((a, b), (Seen::Ready(_), Seen::Ready(_))), "the embeds in the table stay");
        assert!(matches!(&c, Seen::Failed(why) if why.contains("Too many large diagrams")) && matches!(d, Seen::Failed(_)), "the others say so");
    }
    assert_eq!(r.source.fetched(), 2, "the count of fetches stops growing");
}

// spec: EXT-389
#[test]
fn ext_389_the_cost_of_a_page_grows_with_what_its_items_hold() {
    let cost = |words: usize| {
        let mut page = page_of("p", "P", 1);
        page.items[0].link = Some("x".repeat(words));
        Embedded::new(Fetched { page, pictures: Vec::new() }).cost().bytes
    };
    assert_eq!(cost(10_000) - cost(1), 9_999);
}
