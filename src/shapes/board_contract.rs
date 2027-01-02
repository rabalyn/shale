//! The set of tests every format passes (SHAPE-101, tests only): it sees a file through [`BoardFile`] and its [`Rig`], and names no
//! format.

use super::board::{Board, End, Handle, Link, Page};
use super::board_file::{Ask, BoardFile, Edit, Measure, PlacedShape, Point, Refused, Step};
use super::update::Choice;
use super::{shape_file, Origin};
use crate::device_details::{DetailsId, ObjectUrl};
use std::fmt::Write;

/// What the set needs of a format beside [`BoardFile`].
pub trait Rig {
    type File: BoardFile;

    /// a new file without content
    fn empty(&self) -> Self::File;
    /// a file with the content `foreign-content`, which a board does not know
    fn foreign(&self) -> Self::File;
    /// files that take no device, each with its reason
    fn refusing(&self) -> Vec<(Self::File, Refused)>;
    /// a file with room for exactly one more device of [`placed`]
    fn nearly_full(&self) -> Self::File;
    /// what the file would hold if it were written now
    fn bytes(&self, file: &Self::File) -> String;
    /// whether `text` is somewhere in the file's content
    fn holds(&self, file: &Self::File, text: &str) -> bool;
    /// saved and read again
    fn reopen(&self, file: &Self::File) -> Self::File;
    fn undo(&self, file: &mut Self::File);
    fn undo_depth(&self, file: &Self::File) -> usize;
    /// a change that is not a step, of the devices placed last
    fn change_by_hand(&self, file: &mut Self::File);
    /// makes the label of the device unreadable and puts `damaged-but-kept` beside it
    fn damage(&self, file: &mut Self::File, device: &Handle);
    /// puts `foreign-note`, which a board does not know, into the device itself
    fn note(&self, file: &mut Self::File, device: &Handle);
    /// the handle of a second page, for a format with pages
    fn second_page(&self, file: &Self::File) -> Option<Handle>;
    fn measure(&self) -> Box<Measure<'static>>;
    /// the work one reading of the board takes
    fn work(&self, file: &Self::File) -> usize;
}

const SHAPE: &str = r#"format = 1
name = "Demo TX 1"
source = "made up"
[[variants]]
article = "TX-1"
[[ports]]
id = "hdmi-in"
kind = "hdmi"
dir = "in"
side = "left"
label = "HDMI in"
[[ports]]
id = "out"
kind = "dtp"
modes = ["xtp"]
dir = "out"
side = "right"
label = "Output"
[[ports]]
id = "lan"
kind = "ethernet"
dir = "both"
side = "bottom"
label = "LAN"
protocol = "NAV"
cables = "several"
"#;

/// What every device of the set is made of.
fn placed() -> PlacedShape {
    let shape = shape_file(SHAPE, "demo/box/tx-1".into()).unwrap().shape;
    PlacedShape { shape, origin: Origin::Addon("demo-addon".into()), version: "3".into(), article: Some("TX-1".into()), maker: None, maker_url: None, link: None, name: None }
}

fn place(page: &Handle, number: usize) -> Edit {
    Edit::Place { page: page.clone(), shape: placed(), at: Point { x: 900.0 * number as f32, y: 0.0 } }
}

fn first_page(file: &impl BoardFile) -> Handle {
    file.board().pages[0].handle.clone()
}

/// `count` devices on the first page, planned on the file as it is.
fn plan(file: &impl BoardFile, count: usize) -> Step {
    let page = first_page(file);
    Step { on: file.board().stamp, edits: (0..count).map(|n| place(&page, n)).collect() }
}

fn put<R: Rig>(rig: &R, file: &mut R::File, count: usize) {
    let step = plan(file, count);
    file.apply_step(&step, &*rig.measure()).unwrap();
}

/// A page as text, without what a format chooses for itself: handles, areas and the stamp.
fn page_text(page: &Page) -> String {
    let mut text = format!("page {:?}\n", page.name);
    for d in &page.devices {
        let s = &d.shape;
        writeln!(text, "device {} {:?} {} {:?} {:?}", s.shape, s.article, s.set, s.origin, d.name).unwrap();
        if let Some(link) = &d.link {
            writeln!(text, "  link {link:?}").unwrap();
        }
        for p in d.ports.iter().filter(|p| p.object.is_some()) {
            writeln!(text, "  port {} at {:?}", p.id.port, p.object).unwrap();
        }
        for p in &d.ports {
            writeln!(text, "  port {:?}/{} {:?} {:?} {:?} {:?} {:?} {}", p.id.slot, p.id.port, p.label, p.kinds, p.dir, p.cables, p.protocol, p.counts).unwrap();
        }
    }
    let end = |e: &End| match e {
        End::Port { device, port } => format!("{device}.{port}"),
        End::Other(_) => "other".into(),
        End::Free => "free".into(),
    };
    for c in &page.cables {
        writeln!(text, "cable {} -> {}", end(&c.from), end(&c.to)).unwrap();
    }
    for l in &page.loose {
        writeln!(text, "loose {:?}", l.why).unwrap();
    }
    for s in &page.shapes {
        writeln!(text, "on {}", s.shape).unwrap();
    }
    text
}

fn plain(board: &Board) -> String {
    board.pages.iter().map(page_text).collect()
}

const ONE: &str = r#"device demo/box/tx-1 Some("TX-1") 3 Some(Addon("demo-addon")) Some("Demo TX 1")
  port None/hdmi-in Some("HDMI in") ["hdmi"] In One None true
  port None/out Some("Output") ["dtp", "xtp"] Out One None true
  port None/lan Some("LAN") ["ethernet"] Both Several Some("NAV") true
"#;

/// A step that was refused changed nothing: no byte, no undo step, no new stamp.
fn refused<R: Rig>(rig: &R, file: &mut R::File, step: &Step, why: Refused) {
    let before = (rig.bytes(file), rig.undo_depth(file), file.stamp());
    assert_eq!(file.apply_step(step, &*rig.measure()), Err(why));
    assert_eq!((rig.bytes(file), rig.undo_depth(file), file.stamp()), before, "{why:?}");
}

fn placed_saved_and_read_again<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    put(rig, &mut file, 1);
    put(rig, &mut file, 1);
    let board = file.board();
    let on = "on demo/box/tx-1\non demo/box/tx-1\n";
    assert_eq!(page_text(&board.pages[0]), format!("page None\n{ONE}{ONE}{on}"), "twice the same shape: two devices");
    assert_eq!(board.stamp, file.stamp());
    assert_eq!(plain(&rig.reopen(&file).board()), plain(&board));
}

fn refusing_files_take_nothing<R: Rig>(rig: &R) {
    for (mut file, why) in rig.refusing() {
        assert_eq!((file.refuses(Ask::Devices), file.refuses(Ask::Details)), (Some(why), Some(why)));
        let step = plan(&file, 1);
        refused(rig, &mut file, &step, why);
        let gone = Handle::new("no-such-device".into());
        let set = Step { on: file.stamp(), edits: vec![Edit::SetDetails { device: gone, link: details() }] };
        refused(rig, &mut file, &set, why);
    }
    let empty = rig.empty();
    assert_eq!((empty.refuses(Ask::Devices), empty.refuses(Ask::Details)), (None, None));
}

fn a_step_is_one_undo_step<R: Rig>(rig: &R) {
    for mut file in [rig.empty(), rig.foreign()] {
        let (before, board) = (rig.bytes(&file), plain(&file.board()));
        put(rig, &mut file, 2);
        assert_eq!((rig.undo_depth(&file), file.board().pages[0].devices.len()), (1, 2));
        rig.undo(&mut file);
        assert_eq!(rig.bytes(&file), before, "undo gives the file back");
        assert_eq!(plain(&file.board()), board);
    }
}

fn a_half_impossible_step_changes_nothing<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    let mut step = plan(&file, 2);
    let gone = Handle::new("no-such-page".into());
    step.edits[1] = place(&gone, 1);
    refused(rig, &mut file, &step, Refused::Gone);
    let mut full = rig.nearly_full();
    let two = plan(&full, 2);
    refused(rig, &mut full, &two, Refused::Full);
    put(rig, &mut full, 1);
}

fn a_step_without_requests_does_nothing<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    let before = (rig.bytes(&file), rig.undo_depth(&file), file.stamp());
    let step = plan(&file, 0);
    assert_eq!(file.apply_step(&step, &*rig.measure()), Ok(()));
    assert_eq!((rig.bytes(&file), rig.undo_depth(&file), file.stamp()), before);
}

fn a_damaged_label_makes_an_ordinary_item_that_stays<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    put(rig, &mut file, 1);
    let (device, stamp) = (file.board().pages[0].devices[0].handle.clone(), file.stamp());
    rig.damage(&mut file, &device);
    assert_ne!(file.stamp(), stamp);
    for file in [&file, &rig.reopen(&file)] {
        assert!(file.board().pages[0].devices.is_empty());
        assert!(rig.holds(file, "damaged-but-kept"));
    }
}

fn what_a_board_does_not_know_stays<R: Rig>(rig: &R) {
    let mut file = rig.foreign();
    assert!(rig.holds(&file, "foreign-content"));
    put(rig, &mut file, 1);
    assert!(rig.holds(&rig.reopen(&file), "foreign-content"));
}

fn the_work_grows_with_the_board<R: Rig>(rig: &R) {
    let [small, large] = [10, 20].map(|count| {
        let mut file = rig.empty();
        put(rig, &mut file, count);
        rig.work(&file)
    });
    assert!(small > 0 && large <= 2 * small + 2, "{small} {large}");
}

/// A step planned before a change is refused as changed, though the page it names is still there; planned again it is done.
fn an_outdated_step_is_refused<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    put(rig, &mut file, 1);
    let mut step = plan(&file, 1);
    rig.change_by_hand(&mut file);
    refused(rig, &mut file, &step, Refused::Changed);
    step = plan(&file, 1);
    rig.undo(&mut file);
    refused(rig, &mut file, &step, Refused::Changed);
    step = plan(&file, 1);
    let mut other = rig.reopen(&file);
    assert_ne!(other.stamp(), file.stamp(), "another number for every open file");
    refused(rig, &mut other, &step, Refused::Changed);
    // outdated comes before anything else the step says
    step.on = 0;
    step.edits = vec![place(&Handle::new("no-such-page".into()), 0)];
    refused(rig, &mut file, &step, Refused::Changed);
    put(rig, &mut file, 1);
    assert_eq!(file.board().pages[0].devices.len(), 2);
}

fn a_step_over_two_pages_is_one_undo_step<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    let Some(second) = rig.second_page(&file) else { return };
    let before = rig.bytes(&file);
    let step = Step { on: file.stamp(), edits: vec![place(&first_page(&file), 0), place(&second, 1)] };
    file.apply_step(&step, &*rig.measure()).unwrap();
    let board = file.board();
    assert_eq!((board.pages[0].devices.len(), board.pages[1].devices.len(), rig.undo_depth(&file)), (1, 1, 1));
    rig.undo(&mut file);
    assert_eq!(rig.bytes(&file), before);
}

/// The shape of [`placed`] as it is later: the output is renamed, a port is new.
fn later() -> PlacedShape {
    let text = SHAPE.replace("\"Output\"", "\"Main output\"");
    let text = format!("{text}[[ports]]\nid = \"aux\"\nkind = \"hdmi\"\ndir = \"out\"\nside = \"right\"\nlabel = \"Aux\"\n");
    let shape = shape_file(&text, "demo/box/tx-1".into()).unwrap().shape;
    PlacedShape { shape, version: "4".into(), ..placed() }
}

fn update_of(device: &Handle) -> Edit {
    Edit::Update { device: device.clone(), shape: later(), choice: Choice { picture: true, new_ports: true } }
}

/// One device takes over its shape, the other one stays; the step is one undo step, and done once there is nothing left to do.
fn a_device_takes_over_its_shape<R: Rig>(rig: &R) {
    let mut file = rig.foreign();
    put(rig, &mut file, 2);
    let devices: Vec<Handle> = file.board().pages[0].devices.iter().map(|d| d.handle.clone()).collect();
    let (before, depth) = (rig.bytes(&file), rig.undo_depth(&file));
    assert!(file.parts_of(&devices).iter().all(Option::is_some));
    let step = Step { on: file.stamp(), edits: vec![update_of(&devices[0])] };
    file.apply_step(&step, &*rig.measure()).unwrap();
    assert_eq!(rig.undo_depth(&file), depth + 1);
    let board = rig.reopen(&file).board();
    let [one, two] = &board.pages[0].devices[..] else { panic!("two devices") };
    assert_eq!((one.ports.len(), one.shape.set.as_str(), two.ports.len(), two.shape.set.as_str()), (4, "4", 3, "3"));
    assert!(one.ports.iter().any(|p| p.label.as_deref() == Some("Main output")));
    assert!(rig.holds(&file, "foreign-content"));
    let (done, stamp) = (rig.bytes(&file), file.stamp());
    let again = Step { on: stamp, edits: vec![update_of(&devices[0])] };
    file.apply_step(&again, &*rig.measure()).unwrap();
    assert_eq!((rig.bytes(&file), rig.undo_depth(&file), file.stamp()), (done, depth + 1, stamp), "a second update does nothing");
    rig.undo(&mut file);
    assert_eq!(rig.bytes(&file), before, "undo gives the file back");
}

fn an_update_that_cannot_be_done_changes_nothing<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    put(rig, &mut file, 1);
    let device = file.board().pages[0].devices[0].handle.clone();
    let gone = Handle::new("no-such-device".into());
    let step = |file: &R::File, edits| Step { on: file.stamp(), edits };
    let half = step(&file, vec![update_of(&device), update_of(&gone)]);
    refused(rig, &mut file, &half, Refused::Gone);
    let twice = step(&file, vec![update_of(&device), update_of(&device)]);
    refused(rig, &mut file, &twice, Refused::Changed);
    let outdated = step(&file, vec![update_of(&device)]);
    rig.change_by_hand(&mut file);
    refused(rig, &mut file, &outdated, Refused::Changed);
    assert!(file.parts_of(&[gone]).iter().all(Option::is_none));
    rig.damage(&mut file, &device);
    let damaged = step(&file, vec![update_of(&device)]);
    refused(rig, &mut file, &damaged, Refused::Gone);
}

/// The id the common set links a device to, as it is written.
const DETAILS: &str = "00112233445566778899aabbccddeeff";
const OBJECT: &str = "https://inventory.example/dcim/devices/17/";

fn details() -> Link {
    Link::Details(DetailsId::parse(DETAILS).unwrap())
}

fn object() -> Link {
    Link::Object(ObjectUrl::parse(OBJECT).unwrap())
}

fn devices(file: &impl BoardFile) -> Vec<(Handle, Option<String>, Option<Link>)> {
    file.board().pages[0].devices.iter().map(|d| (d.handle.clone(), d.name.clone(), d.link.clone())).collect()
}

fn one_step<R: Rig>(rig: &R, file: &mut R::File, edits: Vec<Edit>) {
    let step = Step { on: file.stamp(), edits };
    file.apply_step(&step, &*rig.measure()).unwrap();
}

/// A device placed with a link and a name of its own keeps both, saved and read; an update keeps the link.
fn a_device_is_placed_with_its_details<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    let page = first_page(&file);
    let linked = |link: Link, name: &str, number: usize| {
        let shape = PlacedShape { link: Some(link), name: Some(name.into()), ..placed() };
        Edit::Place { page: page.clone(), shape, at: Point { x: 900.0 * number as f32, y: 0.0 } }
    };
    one_step(rig, &mut file, vec![linked(details(), "Switcher\n1", 0), linked(object(), " ", 1)]);
    let held = |file: &R::File| devices(file).into_iter().map(|d| (d.1, d.2)).collect::<Vec<_>>();
    let expected = [(Some("Switcher 1".to_string()), Some(details())), (Some("Demo TX 1".to_string()), Some(object()))];
    assert_eq!(held(&file), expected, "a name with nothing to see is the shape's");
    assert_eq!(held(&rig.reopen(&file)), expected);
    let device = devices(&file)[0].0.clone();
    one_step(rig, &mut file, vec![update_of(&device)]);
    assert_eq!(held(&rig.reopen(&file)), expected, "an update keeps the link and the person's name");
}

/// Setting the link and the name is one undo step; only the one device changes, and what a board does not know stays.
fn details_and_name_are_set_in_one_undo_step<R: Rig>(rig: &R) {
    let mut file = rig.foreign();
    put(rig, &mut file, 2);
    let device = devices(&file)[0].0.clone();
    rig.note(&mut file, &device);
    let (before, depth, other) = (rig.bytes(&file), rig.undo_depth(&file), devices(&file)[1].clone());
    let set = |link: Link, name: &str| vec![Edit::SetDetails { device: device.clone(), link }, Edit::SetName { device: device.clone(), name: name.into() }];
    one_step(rig, &mut file, set(details(), "Table switcher"));
    assert_eq!(rig.undo_depth(&file), depth + 1);
    for file in [&file, &rig.reopen(&file)] {
        let held = devices(file);
        assert_eq!((held[0].1.as_deref(), &held[0].2), (Some("Table switcher"), &Some(details())));
        assert_eq!((&held[1].1, &held[1].2), (&other.1, &other.2), "the other device");
        assert!(rig.holds(file, "foreign-content") && rig.holds(file, "foreign-note"));
    }
    let (done, stamp) = (rig.bytes(&file), file.stamp());
    one_step(rig, &mut file, set(details(), "Table switcher"));
    assert_eq!((rig.bytes(&file), rig.undo_depth(&file), file.stamp()), (done, depth + 1, stamp), "what is there already is no change");
    one_step(rig, &mut file, set(object(), "Table switcher"));
    assert_eq!(devices(&file)[0].2, Some(object()));
    assert!(!rig.holds(&file, DETAILS), "the other key is gone");
    rig.undo(&mut file);
    assert_eq!(devices(&file)[0].2, Some(details()));
    rig.undo(&mut file);
    assert_eq!(rig.bytes(&file), before, "undo gives the file back");
}

fn a_refused_set_changes_nothing<R: Rig>(rig: &R) {
    let mut file = rig.empty();
    put(rig, &mut file, 1);
    let device = devices(&file)[0].0.clone();
    let gone = Handle::new("no-such-device".into());
    let link = |device: &Handle| Edit::SetDetails { device: device.clone(), link: details() };
    let name = |device: &Handle, name: &str| Edit::SetName { device: device.clone(), name: name.into() };
    let step = |file: &R::File, edits| Step { on: file.stamp(), edits };
    for (edits, why) in [
        (vec![link(&device), link(&gone)], Refused::Gone),
        (vec![link(&device), name(&gone, "x")], Refused::Gone),
        (vec![link(&device), link(&device)], Refused::Changed),
        (vec![name(&device, "a"), name(&device, "b")], Refused::Changed),
        (vec![link(&device), name(&device, " \n ")], Refused::NotStored(Ask::Details)),
    ] {
        let step = step(&file, edits);
        refused(rig, &mut file, &step, why);
    }
    let outdated = step(&file, vec![link(&device)]);
    rig.change_by_hand(&mut file);
    refused(rig, &mut file, &outdated, Refused::Changed);
    rig.damage(&mut file, &device);
    let damaged = step(&file, vec![link(&device)]);
    refused(rig, &mut file, &damaged, Refused::Gone);
}

/// For a format that can have a file without a place for details.
pub fn check_not_stored<R: Rig>(rig: &R, file: &mut R::File) {
    assert_eq!((file.refuses(Ask::Devices), file.refuses(Ask::Details)), (None, Some(Refused::NotStored(Ask::Details))));
    put(rig, file, 1);
    let device = devices(file)[0].0.clone();
    for edit in [
        Edit::SetDetails { device: device.clone(), link: details() },
        Edit::SetName { device, name: "x".into() },
        Edit::Place { page: first_page(file), shape: PlacedShape { link: Some(object()), ..placed() }, at: Point { x: 0.0, y: 0.0 } },
    ] {
        let step = Step { on: file.stamp(), edits: vec![edit] };
        refused(rig, file, &step, Refused::NotStored(Ask::Details));
    }
}

// spec: SHAPE-099, SHAPE-101
pub fn check_format<R: Rig>(rig: &R) {
    placed_saved_and_read_again(rig);
    refusing_files_take_nothing(rig);
    a_step_is_one_undo_step(rig);
    a_half_impossible_step_changes_nothing(rig);
    a_step_without_requests_does_nothing(rig);
    a_damaged_label_makes_an_ordinary_item_that_stays(rig);
    what_a_board_does_not_know_stays(rig);
    the_work_grows_with_the_board(rig);
    an_outdated_step_is_refused(rig);
    a_step_over_two_pages_is_one_undo_step(rig);
    a_device_takes_over_its_shape(rig);
    an_update_that_cannot_be_done_changes_nothing(rig);
    a_device_is_placed_with_its_details(rig);
    details_and_name_are_set_in_one_undo_step(rig);
    a_refused_set_changes_nothing(rig);
}
