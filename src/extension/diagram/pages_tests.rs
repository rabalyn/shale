//! The page source over the test helper `testboxes` (EXT-362, EXT-388, EXT-389): a fetch is a session of its own that is closed at once, the page is picked by its name, the pictures come with
//! it, a cancel reaches the helper, and what the formats say is told in the words of EXT-365. Nothing is waited for by the clock (DEV-130).

use super::pages::{wanted_pictures, DiagramPages};
use super::service::Diagrams;
use super::testkit::{format, make, PageOut, Plan, Script, Seen};
use crate::diagram_embed::{Ask, Claim, PageSel, PageSource};
use crate::ui_test_support::poll_until;
use shale_source_protocol::{DisplayItem, DisplayPage, ItemKind, Picture, PictureMedia};
use std::path::PathBuf;
use std::sync::Arc;
use test_dir::TestDir;

struct Rig {
    _dir: TestDir,
    seen: Arc<Seen>,
    diagrams: Arc<Diagrams>,
    pages: DiagramPages,
}

fn rig(tag: &str, script: Script) -> Rig {
    let dir = TestDir::new(tag);
    let (seen, plan) = (Arc::new(Seen::default()), Plan::new(&[]));
    let diagrams = Arc::new(Diagrams::new(dir.join("data"), make(script, &plan, &seen), Arc::new(|| {})));
    let pages = DiagramPages::new(Arc::clone(&diagrams), Arc::new(super::formats::Formats::from_formats(vec![format(&[])])));
    Rig { _dir: dir, seen, diagrams, pages }
}

fn ask(page: PageSel) -> Ask {
    Ask { rel: PathBuf::from("Folder/a.boxes"), bytes: Arc::new(b"the bytes".to_vec()), page }
}

fn png() -> Vec<u8> {
    crate::media::png_bytes(&eframe::egui::ColorImage::new([4, 4], vec![eframe::egui::Color32::RED; 16])).unwrap()
}

// spec: EXT-388, EXT-391
#[test]
fn ext_388_a_fetch_opens_a_session_on_the_bytes_reads_the_named_page_and_closes_it_at_once() {
    let r = rig("pages-source-fetch", Script::default());
    let never = || false;
    let first = r.pages.fetch(&ask(PageSel::First), &never).unwrap();
    assert_eq!(first.page.id, "p1");
    let second = r.pages.fetch(&ask(PageSel::Named("Page 2".into())), &never).unwrap();
    assert_eq!(second.page.id, "p2", "the page whose name it is");
    poll_until("both sessions are closed", || r.seen.closes.lock().unwrap().len() == 2);
    let opens = r.seen.opens();
    assert_eq!(opens.len(), 2, "one session for each fetch");
    assert_eq!(opens[0].bytes, b"the bytes".to_vec(), "the helper got the bytes the caller had read, not the file of the vault");
    assert_eq!(opens[0].file, "diagram.boxes");
    let said = r.pages.fetch(&ask(PageSel::Named("Nope".into())), &never).err().unwrap();
    assert!(said.contains("Nope"), "{said}");
    poll_until("that session is closed too", || r.seen.closes.lock().unwrap().len() == 3);
}

// spec: EXT-388, EXT-391
#[test]
fn ext_388_the_pictures_of_the_page_come_with_it_and_a_picture_that_is_gone_is_left_out() {
    let script = Script { page: PageOut::Picture { png: png(), from: 1, until: usize::MAX }, ..Script::default() };
    let r = rig("pages-source-pictures", script);
    let got = r.pages.fetch(&ask(PageSel::First), &|| false).unwrap();
    assert_eq!(got.pictures.len(), 1);
    assert_eq!((got.pictures[0].0.as_str(), got.pictures[0].1.clone(), got.pictures[0].2.clone()), ("pic.png", PictureMedia::Png, png()));
    let script = Script { page: PageOut::Picture { png: png(), from: 99, until: usize::MAX }, ..Script::default() };
    let r = rig("pages-source-no-picture", script);
    let got = r.pages.fetch(&ask(PageSel::First), &|| false).unwrap();
    assert!(got.pictures.is_empty(), "the page is there, its picture is left out");
}

// spec: EXT-388, EXT-391
#[test]
fn ext_388_what_the_formats_say_of_a_file_is_told_in_the_words_of_the_note_of_the_tab() {
    let r = rig("pages-source-claim", Script::default());
    let usable = r.pages.claim(&PathBuf::from("a.boxes"));
    assert!(matches!(usable, Claim::Usable(ref u) if u.addon == "testboxes" && u.version == "1.0.0" && u.max_bytes == 1 << 20), "the key of the cache and the limit of the format");
    assert_eq!(r.pages.claim(&PathBuf::from("a.txt")), Claim::Unclaimed);
    let mut off = format(&[]);
    off.on = false;
    r.pages.set_formats(Arc::new(super::formats::Formats::from_formats(vec![off])));
    assert!(matches!(r.pages.claim(&PathBuf::from("a.boxes")), Claim::Unavailable(ref why) if why.contains("Add-on testboxes")), "switched off: says which add-on");
    let mut disabled = format(&[]);
    disabled.disabled = Some("speaks no diagrams".to_string());
    r.pages.set_formats(Arc::new(super::formats::Formats::from_formats(vec![disabled])));
    assert!(matches!(r.pages.claim(&PathBuf::from("a.boxes")), Claim::Unavailable(ref why) if why.contains("speaks no diagrams")));
}

// spec: EXT-470
#[test]
fn ext_470_a_cancel_ends_the_wait_and_a_helper_without_the_feature_makes_the_registry_old() {
    let r = rig("pages-source-cancel", Script::default());
    let said = r.pages.fetch(&ask(PageSel::First), &|| true).err().unwrap();
    assert!(!said.is_empty());
    let r = rig("pages-source-feature", Script { features: vec![], ..Script::default() });
    assert!(r.pages.fetch(&ask(PageSel::First), &|| false).is_err());
    assert!(r.pages.take_stale(), "the registry of the formats is made again");
    assert!(!r.pages.take_stale(), "once");
    assert!(r.diagrams.disabled().get("testboxes", "1.0.0").is_some());
}

// spec: EXT-388
#[test]
fn ext_388_a_page_is_found_by_its_name_without_the_spaces_round_it() {
    let r = rig("pages-source-trimmed", Script { pages: vec![("p1", "Plan "), ("p2", "Other")], ..Script::default() });
    let got = r.pages.fetch(&ask(PageSel::of(Some(" Plan"))), &|| false).unwrap();
    assert_eq!(got.page.id, "p1", "the link says Plan, the page is called \"Plan \"");
}

// spec: EXT-360
#[test]
fn ext_360_the_pictures_of_a_page_are_asked_for_up_to_their_size_together() {
    let item = |n: usize, file: &str, bytes: u64| {
        let mut it = DisplayItem::new(&format!("i{n}"), "l", ItemKind::Picture, [0.0, 0.0, 1.0, 1.0]);
        it.picture = Some(Picture { file: file.to_string(), media: PictureMedia::Png, bytes, rect: None });
        it
    };
    let page = DisplayPage { version: 1, id: "p".into(), name: "P".into(), size: [1.0, 1.0], background: None, layers: Vec::new(), items: vec![item(0, "a", 60), item(1, "a", 60), item(2, "b", 50), item(3, "c", 40), item(4, "d", 1)] };
    let asked: Vec<&str> = wanted_pictures(&page, 100).iter().map(|p| p.file.as_str()).collect();
    assert_eq!(asked, ["a", "c"], "a file twice counts once, one that does not fit is left, a later smaller one fits");
}
