use super::*;
use crate::drawing::board::write_label;
use crate::pdf::credits_tests::drawing as with_makers;
use crate::pdf::export::tests::{contents, hex};
use crate::pdf::export::{add_pictures, draw_scene, export_drawing, finish, Background};
use crate::pdf::write::{Doc, Rgba};
use crate::shapes::label::{DeviceLabel, Label};
use eframe::egui;
use std::collections::HashMap;

/// The margin of a sheet and the two sides of an upright A4 sheet, in points.
const M: f32 = 10.0 * 72.0 / 25.4;
const A4: [f32; 2] = [210.0 * 72.0 / 25.4, 297.0 * 72.0 / 25.4];
/// The content of an upright A4 sheet at 100 %, in units of the drawing.
const WIDE: f32 = 190.0 * 96.0 / 25.4;
/// 10 mm in units at 100 %.
const GLUE: f32 = 10.0 * 96.0 / 25.4;

/// A drawing of pictures at `[x, y, width, height]`: the page text places each of them exactly.
fn scene(boxes: &[[f64; 4]]) -> Scene {
    let elements: Vec<String> = boxes.iter().enumerate().map(|(n, [x, y, w, h])| format!(r#"{{"id":"e{n}","type":"image","x":{x},"y":{y},"width":{w},"height":{h},"fileId":"f"}}"#)).collect();
    Scene::parse(&format!(r#"{{"type":"excalidraw","version":2,"elements":[{}]}}"#, elements.join(","))).unwrap()
}

fn pictures() -> HashMap<String, image::RgbaImage> {
    HashMap::from([("f".to_string(), image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 30, 255])))])
}

fn on_a4(scene: &Scene, anchor: Option<[f64; 2]>, overlap: bool) -> ExportOptions {
    let tiles = Some(Tiles { percent: 100.0, anchor, overlap });
    ExportOptions { paper: Paper::A4, landscape: false, tiles, ..ExportOptions::for_drawing(scene) }
}

fn pdf(scene: &Scene, opts: &ExportOptions) -> Vec<u8> {
    export_drawing(scene, "d", opts, &pictures()).unwrap()
}

/// The content of each page, in order (each paints its white background or is clipped).
fn page_streams(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = find(bytes, b"stream\n", from) {
        let Some(end) = find(bytes, b"\nendstream", at + 7) else { break };
        let text = String::from_utf8_lossy(&crate::pdf::write::inflate(&bytes[at + 7..end])).into_owned();
        if text.contains(" re W n") || text.contains(" rg ") {
            out.push(text);
        }
        from = end + 10;
    }
    out
}

fn find(bytes: &[u8], what: &[u8], from: usize) -> Option<usize> {
    bytes.get(from..)?.windows(what.len()).position(|w| w == what).map(|at| at + from)
}

/// How many pages the file has.
fn count(bytes: &[u8]) -> usize {
    String::from_utf8_lossy(bytes).matches("/Type /Page /Parent").count()
}

/// `[x, y]` of the lower left corner of every picture placed on a page, in page text.
fn placed(page: &str) -> Vec<[f32; 2]> {
    page.lines()
        .filter(|line| line.contains(" cm /Im"))
        .map(|line| {
            let parts: Vec<&str> = line.split(' ').collect();
            [parts[5].parse().unwrap(), parts[6].parse().unwrap()]
        })
        .collect()
}

/// Where the lower left corner of a picture at `[x, y, _, h]` lies on a page whose content starts at `[left, top]`.
fn expected([x, y, _, h]: [f64; 4], [left, top]: [f32; 2]) -> [f32; 2] {
    [M + (x as f32 - left) * 0.75, A4[1] - (M + (y as f32 + h as f32 - top) * 0.75)]
}

fn near(got: &[[f32; 2]], want: &[[f32; 2]]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a[0] - b[0]).abs() < 0.05 && (a[1] - b[1]).abs() < 0.05)
}

// spec: DRAW-064
#[test]
fn draw_064_each_page_is_the_exact_sheet_and_has_the_marks_where_the_lines_say() {
    let (a, b, c) = ([20.0, 20.0, 40.0, 20.0], [800.0, 100.0, 40.0, 20.0], [690.0, 60.0, 10.0, 10.0]);
    let drawing = scene(&[a, b, c]);
    let bytes = pdf(&drawing, &on_a4(&drawing, Some([0.0, 0.0]), false));
    let pages = page_streams(&bytes);
    assert_eq!(pages.len(), 2);
    assert!(near(&placed(&pages[0]), &[expected(a, [0.0, 0.0]), expected(c, [0.0, 0.0])]), "{:?}", placed(&pages[0]));
    // `c` is near the edge: it is placed on the second page too, where the clip takes it away
    assert!(near(&placed(&pages[1]), &[expected(b, [WIDE, 0.0]), expected(c, [WIDE, 0.0])]), "{:?}", placed(&pages[1]));
    assert!(pages.iter().all(|page| page.contains(" re W n")), "each page is clipped to its content");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/MediaBox [0 0 595.2") && text.contains(" 841.8"), "the exact A4 sheet, not the rounded one");
    // with the strip for gluing, what lies in it is on both pages
    let bytes = pdf(&drawing, &on_a4(&drawing, Some([0.0, 0.0]), true));
    let pages = page_streams(&bytes);
    assert_eq!(pages.len(), 2);
    assert!(near(&placed(&pages[0]), &[expected(a, [0.0, 0.0]), expected(c, [0.0, 0.0])]), "{:?}", placed(&pages[0]));
    assert!(near(&placed(&pages[1]), &[expected(b, [WIDE - GLUE, 0.0]), expected(c, [WIDE - GLUE, 0.0])]), "{:?}", placed(&pages[1]));
    // moved: the pages lie on a grid through the new place
    let bytes = pdf(&drawing, &on_a4(&drawing, Some([500.0, 0.0]), false));
    let pages = page_streams(&bytes);
    assert_eq!(pages.len(), 2);
    assert!(near(&placed(&pages[0]), &[expected(a, [500.0 - WIDE, 0.0])]), "{:?}", placed(&pages[0]));
    assert!(near(&placed(&pages[1]), &[expected(b, [500.0, 0.0]), expected(c, [500.0, 0.0])]), "{:?}", placed(&pages[1]));
}

// spec: DRAW-064
#[test]
fn draw_064_a_page_draws_only_what_lies_on_it() {
    // one picture in the middle of each of ninety pages
    let boxes: Vec<[f64; 4]> = (0..90).map(|n| [f64::from(WIDE) * f64::from(n) + 300.0, 100.0, 40.0, 20.0]).collect();
    let drawing = scene(&boxes);
    let bytes = pdf(&drawing, &on_a4(&drawing, Some([0.0, 0.0]), false));
    let pages = page_streams(&bytes);
    assert_eq!(pages.len(), 90);
    let drawn: usize = pages.iter().map(|page| placed(page).len()).sum();
    assert_eq!(drawn, 90, "each element once, not on every page");
}

// spec: PDF-001, DRAW-064
#[test]
fn draw_064_an_export_without_pages_comes_out_byte_for_byte_as_before() {
    let drawing = Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    for (paper, landscape, fill) in [(Paper::FitDrawing, true, true), (Paper::A4, true, true), (Paper::A4, false, false), (Paper::A3, true, false)] {
        let opts = ExportOptions { paper, landscape, fill_page: fill, ..ExportOptions::for_drawing(&drawing) };
        // the arithmetic of the export before there were pages, written out
        let b = drawing.bounds().unwrap().expand(20.0);
        let [top, right, bottom, left] = opts.margins();
        let natural = Vec2::new(b.width(), b.height()) * 0.75;
        let [pw, ph] = if paper == Paper::FitDrawing { [natural.x + left + right, natural.y + top + bottom] } else { opts.page_size() };
        let (aw, ah) = (pw - left - right, ph - top - bottom);
        let k = if paper == Paper::FitDrawing {
            1.0
        } else if fill {
            (aw / natural.x).min(ah / natural.y)
        } else {
            (aw / natural.x).min(ah / natural.y).min(1.0)
        };
        let (dw, dh) = (natural.x * k, natural.y * k);
        let mut doc = Doc::new("d");
        let page = doc.add_page(pw, ph);
        doc.page(page).rect(0.0, 0.0, pw, ph, Some(Rgba(255, 255, 255, 255)), None);
        let pics = add_pictures(&mut doc, &HashMap::new());
        let _ = draw_scene(doc.page(page), &drawing, [left + (aw - dw) / 2.0, top + (ah - dh) / 2.0, dw, dh], false, None, &pics);
        let before = finish(doc, &ExportOptions { page_numbers: false, ..opts.clone() }, Vec::new()).unwrap().bytes;
        assert_eq!(export_drawing(&drawing, "d", &opts, &HashMap::new()).unwrap(), before, "{paper:?} {landscape} {fill}");
        // and a paper that has no pages keeps its one page whatever was chosen for another one
        let letter = ExportOptions { paper: Paper::Letter, ..opts.clone() };
        let kept = ExportOptions { tiles: Some(Tiles { percent: 500.0, anchor: None, overlap: true }), ..letter.clone() };
        assert_eq!(export_drawing(&drawing, "d", &kept, &HashMap::new()).unwrap(), export_drawing(&drawing, "d", &letter, &HashMap::new()).unwrap());
    }
}

/// A drawing `height` units high that shows the maker of one device.
fn labelled(height: f64) -> Scene {
    let mut drawing = scene(&[[20.0, 20.0, 40.0, height]]);
    let label = Label::Device(DeviceLabel {
        device: "demo/box/a".into(),
        article: None,
        set: "1".into(),
        origin: Some("demo".into()),
        maker: Some("Bright Light".into()),
        maker_url: Some("https://bright.example".into()),
        details: None,
        object: None,
    });
    assert!(write_label(&mut drawing.elements[0], &label));
    drawing
}

/// The number that the dialog's words start with.
fn number(said: &str) -> usize {
    said.split(' ').next().unwrap().parse().unwrap()
}

// spec: DRAW-064, SHAPE-113
#[test]
fn shape_113_the_line_stands_below_the_drawing_on_the_last_page_or_on_a_page_after_it_and_the_number_said_is_the_pdfs() {
    // the content of an A4 page is about 1047 units high: one drawing leaves room below, the other none
    for (height, pages, notices) in [(100.0, 1, 0), (1000.0, 2, 1), (1900.0, 2, 0)] {
        let drawing = labelled(height);
        let opts = on_a4(&drawing, None, false);
        let facts = DrawingFacts::of(&drawing);
        let layout = lay_out(&facts, &opts).unwrap();
        assert_eq!((layout.pages(), layout.after.len()), (pages, notices), "{height}");
        let words = said(&facts, &opts).unwrap();
        let bytes = pdf(&drawing, &opts);
        let streams = page_streams(&bytes);
        assert_eq!(number(&words), count(&bytes), "{words}");
        assert_eq!(words.contains("of them for the notices"), notices > 0, "{words}");
        let with_name = streams.iter().filter(|page| page.contains(&hex("Bright"))).count();
        assert_eq!(with_name, 1, "{height}: the line is whole on one page, never left out");
        assert!(layout.below_at[1] + layout.below.height() <= layout.size[1] - M + 0.01, "inside the margins");
        if notices == 0 {
            // below the drawing, never over it
            let last = layout.pictures.last().unwrap();
            let bottom = last.view.to_screen(Pos2::new(0.0, (height + 40.0) as f32)).y;
            assert!(layout.below_at[1] >= bottom - 0.01, "{height}: {} over {bottom}", layout.below_at[1]);
        }
        // without the notices: the drawing's pages only
        let off = ExportOptions { notices: false, ..opts };
        let bytes = pdf(&drawing, &off);
        assert_eq!(number(&said(&facts, &off).unwrap()), count(&bytes));
        assert_eq!(count(&bytes), pages - notices);
        assert!(!contents(&bytes).contains(&hex("Bright")));
    }
    // the same number for every format, scale and overlap, and for a paper without pages
    let json = with_makers();
    let drawing = Scene::parse(&json).unwrap();
    let facts = DrawingFacts::of(&drawing);
    for paper in [Paper::FitDrawing, Paper::Letter, Paper::A5, Paper::A4, Paper::A0] {
        for (percent, overlap) in [(100.0, false), (250.0, true), (400.0, false)] {
            let opts = ExportOptions { paper, tiles: Some(Tiles { percent, anchor: None, overlap }), background: Background::None, ..ExportOptions::for_drawing(&drawing) };
            let bytes = export_drawing(&drawing, "d", &opts, &HashMap::new()).unwrap();
            assert_eq!(number(&said(&facts, &opts).unwrap()), count(&bytes), "{paper:?} {percent} {overlap}");
        }
    }
}

// spec: DRAW-062, DRAW-064
#[test]
fn draw_064_too_many_pages_are_refused_with_the_number_and_nothing_is_made() {
    let drawing = scene(&[[0.0, 0.0, 100_000.0, 10.0]]);
    let opts = on_a4(&drawing, None, false);
    let why = export_drawing(&drawing, "d", &opts, &pictures()).unwrap_err();
    assert!(why.contains("more than 100"), "{why}");
    assert_eq!(said(&DrawingFacts::of(&drawing), &opts).unwrap_err(), why);
}

/// A drawing of the elements given as JSON.
fn drawing(elements: &[String]) -> Scene {
    Scene::parse(&format!(r#"{{"type":"excalidraw","version":2,"elements":[{}]}}"#, elements.join(","))).unwrap()
}

fn element(id: &str, kind: &str, [x, y, w, h]: [f64; 4], more: &str) -> String {
    format!(r#"{{"id":"{id}","type":"{kind}","x":{x},"y":{y},"width":{w},"height":{h}{more}}}"#)
}

fn picture(id: &str, at: [f64; 4], more: &str) -> String {
    element(id, "image", at, &format!(r#","fileId":"f"{more}"#))
}

/// The boxes of the drawing that the pages of upright A4 at 100 % show.
fn shown_on(drawing: &Scene) -> Vec<Rect> {
    let layout = lay_out(&DrawingFacts::of(drawing), &on_a4(drawing, None, false)).unwrap();
    layout.pictures.iter().filter_map(|p| p.only).collect()
}

fn on_one(pages: &[Rect], [l, t, r, b]: [f32; 4]) -> bool {
    pages.iter().any(|page| page.contains_rect(Rect::from_min_max(Pos2::new(l, t), Pos2::new(r, b))))
}

// spec: DRAW-075
#[test]
fn draw_075_a_group_of_any_level_a_shape_with_its_label_and_the_label_of_an_arrow_are_not_cut() {
    let near = picture("near", [0.0, 10.0, 40.0, 40.0], "");
    let far = picture("far", [1250.0, 10.0, 40.0, 40.0], "");
    // two members of a group, itself in a group, around the place a cut would go
    let group = [near.clone(), far.clone(), picture("a", [600.0, 10.0, 60.0, 40.0], r#","groupIds":["in","out"]"#), picture("b", [760.0, 10.0, 60.0, 40.0], r#","groupIds":["out"]"#)];
    assert!(on_one(&shown_on(&drawing(&group)), [600.0, 10.0, 820.0, 50.0]));
    // a label that reaches past its shape keeps both together
    let label = element("t", "text", [700.0, 20.0, 60.0, 20.0], r#","text":"Lamp","containerId":"c""#);
    let labelled = [near.clone(), far.clone(), element("c", "rectangle", [650.0, 10.0, 40.0, 40.0], ""), label];
    assert!(on_one(&shown_on(&drawing(&labelled)), [650.0, 10.0, 760.0, 50.0]));
    // an arrow is cut where it must be, its label is not
    let arrow = element("c", "arrow", [30.0, 30.0, 1230.0, 0.0], r#","points":[[0,0],[1230,0]]"#);
    let label = element("t", "text", [650.0, 20.0, 140.0, 20.0], r#","text":"power","containerId":"c""#);
    let pages = shown_on(&drawing(&[near, far, arrow, label]));
    assert!(on_one(&pages, [650.0, 20.0, 790.0, 40.0]), "{pages:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_an_arrowhead_is_not_cut_where_a_cut_can_avoid_it() {
    // the free room between the two shapes is 40 wide, its middle lies in the head
    let shapes = [picture("a", [0.0, 10.0, 660.0, 40.0], ""), picture("b", [700.0, 10.0, 500.0, 40.0], "")];
    let pages = |head: &str| {
        let arrow = element("c", "arrow", [300.0, 30.0, 400.0, 0.0], &format!(r#","points":[[0,0],[400,0]],"strokeWidth":2,"roughness":0{head}"#));
        shown_on(&drawing(&[&shapes[..], &[arrow]].concat()))
    };
    let head = [679.0, 20.0, 720.0, 40.0];
    assert!(!on_one(&pages(""), head), "without a head the cut goes there");
    let with = pages(r#","endArrowhead":"triangle""#);
    assert_eq!(with.len(), 2);
    assert!(on_one(&with, head), "{with:?}");
    assert!(on_one(&with, [0.0, 10.0, 660.0, 50.0]) && on_one(&with, [700.0, 10.0, 1200.0, 50.0]), "the shapes are whole as well: {with:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_a_shape_stays_whole_before_the_heads_of_two_arrows() {
    // the cut can be from 482 to 718: the shape ends at 660 and the heads around 689 reach from 635 to 743
    let shapes = [picture("a", [0.0, 10.0, 40.0, 40.0], ""), picture("r", [470.0, 10.0, 190.0, 40.0], ""), picture("b", [1150.0, 10.0, 50.0, 40.0], "")];
    let arrow = |id: &str, y: f64| element(id, "arrow", [500.0, y, 189.0, 0.0], r#","points":[[0,0],[189,0]],"strokeWidth":10,"roughness":0,"endArrowhead":"triangle""#);
    let pages = shown_on(&drawing(&[&shapes[..], &[arrow("c", 100.0), arrow("d", 200.0)]].concat()));
    assert_eq!(pages.len(), 2);
    assert!(on_one(&pages, [470.0, 10.0, 660.0, 50.0]), "{pages:?}");
    assert!([100.0, 200.0].iter().all(|y| !on_one(&pages, [640.0, y - 20.0, 740.0, y + 20.0])), "{pages:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_an_arrowhead_larger_than_a_page_is_cut_and_nothing_of_it_is_lost() {
    let arrow = element("c", "arrow", [0.0, 0.0, 2000.0, 0.0], r#","points":[[0,0],[2000,0]],"strokeWidth":400,"roughness":0,"endArrowhead":"triangle""#);
    let pages = shown_on(&drawing(&[arrow]));
    // the triangle: 900 long and as wide
    for (x, y) in [(1999.0, 0.0), (1101.0, -449.0), (1101.0, 449.0), (1101.0, 0.0), (1500.0, 200.0), (1500.0, -200.0)] {
        assert!(on_one(&pages, [x, y, x, y]), "{x}, {y}: {pages:?}");
    }
}

// spec: DRAW-075
#[test]
fn draw_075_what_is_painted_is_what_counts() {
    // turned by a right angle the flat box stands upright
    let turned = element("r", "rectangle", [0.0, 500.0, 1000.0, 20.0], r#","angle":1.5707963267948966"#);
    let curved = element("l", "arrow", [0.0, 0.0, 200.0, 100.0], r#","points":[[0,0],[100,100],[200,0]],"roundness":{"type":2}"#);
    let painted = facts::Painted::of(&drawing(&[turned, curved]));
    assert!(painted.keep.iter().any(|b| (b[0] - 490.0).abs() < 1.0 && (b[1] - 10.0).abs() < 1.0 && (b[3] - 1010.0).abs() < 1.0), "{:?}", painted.keep);
    assert_eq!(painted.keep.len(), 1, "a line or arrow is no box to keep");
    assert!(painted.lines.len() > 4 + 2, "the curve in its pieces, the empty rectangle as its edges");
    assert!(painted.boxes.is_empty());
}

// spec: DRAW-075
#[test]
fn draw_075_pages_inside_a_frame_around_everything_are_left_out() {
    let pages = |kind: &str, more: &str| {
        let around = drawing(&[element("r", kind, [0.0, 0.0, 3000.0, 3500.0], more)]);
        let bytes = pdf(&around, &on_a4(&around, None, false));
        count(&bytes)
    };
    let filled = pages("rectangle", r##","backgroundColor":"#ff0000","fillStyle":"solid""##);
    assert_eq!(filled, 20);
    assert_eq!(pages("rectangle", ""), 14, "the six in the middle hold nothing");
    assert_eq!(pages("frame", ""), 14);
}

// spec: DRAW-075
#[test]
fn draw_075_a_page_ends_at_its_cut() {
    let drawing = scene(&[[10.0, 10.0, 40.0, 20.0], [760.0, 10.0, 40.0, 20.0]]);
    let bytes = pdf(&drawing, &on_a4(&drawing, None, false));
    let pages = page_streams(&bytes);
    assert_eq!(pages.len(), 2);
    assert_eq!((placed(&pages[0]).len(), placed(&pages[1]).len()), (1, 1));
    // `[x, y, width, height]` of what the first page is clipped to
    let clip: Vec<f32> = pages[0].lines().find(|l| l.ends_with(" re W n")).unwrap().split(' ').skip(1).take(4).map(|v| v.parse().unwrap()).collect();
    // the second picture begins 770 units from where the first page does
    assert!(clip[2] < WIDE * 0.75 - 1.0, "{clip:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_every_page_of_several_says_where_it_is_and_one_page_says_nothing() {
    let two = scene(&[[10.0, 10.0, 40.0, 20.0], [800.0, 1200.0, 40.0, 20.0]]);
    for (language, word, of) in [("en", "Page", "of"), ("de", "Blatt", "von")] {
        crate::i18n::select(language);
        let bytes = pdf(&two, &on_a4(&two, None, false));
        let pages = page_streams(&bytes);
        assert_eq!(pages.len(), 2);
        for (page, place) in pages.iter().zip(["A1", "B2"]) {
            assert!(page.contains(&hex(&format!("{word} {place} {of} A1–B2"))), "{language} {place}");
        }
        let one = scene(&[[10.0, 10.0, 40.0, 20.0]]);
        assert!(!contents(&pdf(&one, &on_a4(&one, None, false))).contains(&hex(word)));
        // a second page that only the line of the makers needs does not make several of the drawing
        let line = labelled(1000.0);
        let bytes = pdf(&line, &on_a4(&line, None, false));
        assert_eq!(count(&bytes), 2);
        assert!(!contents(&bytes).contains(&hex(word)));
    }
    crate::i18n::select("en");
    assert_eq!([place_name(0, 0), place_name(25, 0), place_name(26, 2), place_name(52, 9)], ["A1", "Z1", "AA3", "BA10"]);
}

// spec: DRAW-075, SHAPE-113
#[test]
fn draw_075_the_line_of_the_makers_stands_once_on_the_last_printed_page() {
    let mut far = labelled(100.0);
    far.elements.push(scene(&[[2000.0, 20.0, 40.0, 40.0]]).elements[0].clone());
    far.elements[1].id = "far".into();
    let opts = on_a4(&far, None, false);
    let bytes = pdf(&far, &opts);
    let pages = page_streams(&bytes);
    assert_eq!((pages.len(), count(&bytes)), (2, 2), "the empty page between them is not printed");
    assert!(!pages[0].contains(&hex("Bright")) && pages[1].contains(&hex("Bright")));
}

// spec: DRAW-075
#[test]
fn draw_075_the_number_said_is_the_pdfs_with_pages_left_out_and_is_counted_once() {
    let gaps = drawing(&[picture("a", [10.0, 10.0, 40.0, 20.0], ""), picture("b", [2000.0, 1500.0, 40.0, 20.0], ""), element("l", "line", [100.0, 100.0, 900.0, 900.0], r#","points":[[0,0],[900,900]]"#)]);
    let facts = DrawingFacts::of(&gaps);
    for paper in [Paper::A5, Paper::A4, Paper::A3, Paper::A0] {
        for (percent, overlap, notices) in [(100.0, false, true), (100.0, true, false), (250.0, true, true), (40.0, false, true)] {
            let opts = ExportOptions { paper, notices, tiles: Some(Tiles { percent, anchor: None, overlap }), ..ExportOptions::for_drawing(&gaps) };
            let bytes = pdf(&gaps, &opts);
            assert_eq!(number(&said(&facts, &opts).unwrap()), count(&bytes), "{paper:?} {percent} {overlap} {notices}");
        }
    }
    let facts = DrawingFacts::of(&gaps);
    let mut opts = on_a4(&gaps, None, false);
    let words = said(&facts, &opts).unwrap();
    assert_eq!((said(&facts, &opts.clone()).unwrap(), facts.times_counted()), (words, 1));
    opts.tiles = Some(Tiles { percent: 250.0, anchor: None, overlap: false });
    said(&facts, &opts).unwrap();
    said(&facts, &opts).unwrap();
    assert_eq!(facts.times_counted(), 2);
    crate::i18n::select("de");
    assert!(said(&facts, &opts).unwrap().contains("Seiten"));
    assert_eq!(facts.times_counted(), 3, "the words of another language are made again");
    crate::i18n::select("en");
}

// spec: DRAW-075, SHAPE-113
#[test]
fn draw_075_the_pages_are_counted_again_when_the_libraries_of_the_makers_were_read() {
    let dir = test_dir::TestDir::new("pages-makers-read");
    let drawing = labelled(100.0);
    let facts = DrawingFacts::of(&drawing);
    let lookup = std::sync::Arc::new(crate::shapes::makers::Lookup::new(dir.to_path_buf(), Vec::new()));
    let opts = ExportOptions { shape_makers: lookup.clone(), ..on_a4(&drawing, None, false) };
    said(&facts, &opts).unwrap();
    said(&facts, &opts).unwrap();
    assert_eq!(facts.times_counted(), 1);
    // a job reads them through the same handle; a mark without its maker needs them
    let lacks = Mark { maker: None, url: None, ..facts.marks[0].clone() };
    lookup.of(&[lacks]);
    assert!(lookup.known().is_some());
    said(&facts, &opts).unwrap();
    assert_eq!(facts.times_counted(), 2, "the line of the makers can be longer now");
}

/// The content of each page of A4 upright at `percent`, the pages fixed through the drawing's own zero.
fn fixed_pages(elements: &[String], percent: f64) -> Vec<String> {
    let drawing = drawing(elements);
    let opts = ExportOptions { tiles: Some(Tiles { percent, anchor: Some([0.0, 0.0]), overlap: false }), ..on_a4(&drawing, None, false) };
    page_streams(&pdf(&drawing, &opts))
}

// spec: DRAW-075
#[test]
fn draw_075_an_arrowhead_alone_on_a_page_keeps_it_and_is_drawn_there() {
    // the arrow runs down just left of the second page, which only a side of its head reaches
    let arrow = |head: &str| element("a", "arrow", [712.0, 100.0, 0.0, 500.0], &format!(r#","points":[[0,0],[0,500]],"strokeWidth":2,"roughness":0{head}"#));
    assert_eq!(fixed_pages(&[arrow("")], 100.0).len(), 1);
    let pages = fixed_pages(&[arrow(r#","endArrowhead":"triangle""#)], 100.0);
    assert_eq!(pages.len(), 2);
    assert!(pages[1].contains("h B"), "the filled head: {}", pages[1]);
}

// spec: DRAW-075
#[test]
fn draw_075_the_half_of_a_thick_line_keeps_its_page_and_is_drawn_there() {
    for (x, width, painted) in [(700.0, 60.0, "45.000 w"), (620.0, 200.0, "150.000 w")] {
        // far enough below zero that the round end of the wide one does not reach the row above
        let line = element("l", "line", [x, 200.0, 0.0, 500.0], &format!(r#","points":[[0,0],[0,500]],"strokeWidth":{width},"roughness":0"#));
        let pages = fixed_pages(&[line], 100.0);
        assert_eq!(pages.len(), 2, "{width}");
        assert!(pages[1].contains(painted), "{width}: {}", pages[1]);
    }
}

// spec: DRAW-075
#[test]
fn draw_075_a_text_wider_or_higher_than_its_box_keeps_the_page_it_reaches_and_is_drawn_there() {
    let letters = r#","fontSize":20,"fontFamily":2"#;
    let free = element("t", "text", [600.0, 100.0, 10.0, 25.0], &format!(r#","text":"MMMMMMMMMMMMMMMMMMMM"{letters}"#));
    let pages = fixed_pages(&[free], 100.0);
    assert_eq!(pages.len(), 2);
    assert!(pages[1].contains(&hex("MMMMMMMMMMMMMMMMMMMM")), "{}", pages[1]);
    // a label wraps into more lines than its box holds, down onto the page below
    let label = element("t", "text", [100.0, 1000.0, 60.0, 25.0], &format!(r#","text":"aaaaaa bbbbbb cccccc dddddd eeeeee","containerId":"gone"{letters}"#));
    let pages = fixed_pages(&[label], 100.0);
    assert_eq!(pages.len(), 2);
    assert!(pages[1].contains(&hex("eeeeee")), "{}", pages[1]);
}

// spec: DRAW-075
#[test]
fn draw_075_what_is_painted_past_the_edge_of_the_drawing_has_a_page() {
    // half of the line lies left of zero, further than the little room around the drawing
    let line = element("l", "line", [30.0, 100.0, 0.0, 500.0], r#","points":[[0,0],[0,500]],"strokeWidth":100,"roughness":0"#);
    let pages = fixed_pages(&[line], 100.0);
    assert_eq!(pages.len(), 2);
    assert!(pages.iter().all(|page| page.contains("75.000 w")));
}

// spec: DRAW-075
#[test]
fn draw_075_the_least_width_of_a_stroke_counts_at_a_small_scale() {
    // 25 units left of the second page, which at 5 % is less than a point
    let x = f64::from(WIDE) * 20.0 - 25.0;
    let line = element("l", "line", [x, 100.0, 0.0, 500.0], r#","points":[[0,0],[0,500]],"strokeWidth":1,"roughness":0"#);
    assert_eq!(fixed_pages(&[line], 5.0).len(), 2);
}

/// Elements of every kind that `paint_element` draws, each in every way that changes how far it reaches.
fn every_stroke() -> Vec<String> {
    let points = r#","points":[[0,0],[100,80],[200,-20],[260,40]]"#;
    let heads = |end: &str, start: &str| format!(r#"{points},"endArrowhead":"{end}","startArrowhead":"{start}""#);
    let shape = r##","backgroundColor":"#ff0000","fillStyle":"cross-hatch""##;
    let kinds = [
        ("rectangle", shape.to_string()),
        ("rectangle", r#","roundness":{"type":3}"#.to_string()),
        ("diamond", shape.to_string()),
        ("ellipse", shape.to_string()),
        ("line", r##","points":[[0,0],[200,0],[100,90],[0,0]],"backgroundColor":"#ff0000","fillStyle":"solid""##.to_string()),
        ("arrow", heads("triangle", "circle_outline")),
        ("arrow", format!(r#"{},"roundness":{{"type":2}}"#, heads("arrow", "diamond"))),
        ("arrow", format!(r#"{},"elbowed":true"#, heads("bar", "circle"))),
        ("freedraw", points.to_string()),
        ("freedraw", r#","points":[[0,0]]"#.to_string()),
        ("frame", String::new()),
    ];
    let mut all = Vec::new();
    for (kind, more) in &kinds {
        for style in ["solid", "dashed", "dotted", "sparsedots", "dashdot", "longdash"] {
            for width in [0.1, 1.0, 8.0, 60.0] {
                for (roughness, angle, seed) in [(0, 0.0, 1), (1, 0.7, 2), (2, 0.0, 77), (100, 0.7, 5), (100, 0.0, 9)] {
                    let more = format!(r#"{more},"strokeStyle":"{style}","strokeWidth":{width},"roughness":{roughness},"angle":{angle},"seed":{seed}"#);
                    all.push(element(&format!("e{}", all.len()), kind, [10.0, 20.0, 260.0, 120.0], &more));
                }
            }
        }
    }
    all
}

// spec: DRAW-075
#[test]
fn draw_075_the_box_of_what_is_painted_holds_every_stroke() {
    let painter = egui::Painter::new(egui::Context::default(), egui::LayerId::background(), Rect::EVERYTHING);
    let view = View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 };
    let no_textures = crate::drawing::pictures::Pictures::new();
    for e in &drawing(&every_stroke()).elements {
        let mut shapes = Vec::new();
        crate::drawing::paint_element(&painter, e, &view, false, &no_textures, None, &mut shapes);
        assert!(!shapes.is_empty(), "{e:?}");
        let held = facts::painted_box(e).expand(crate::drawing::LEAST_REACH_PT + 0.01);
        for shape in &shapes {
            let painted = shape.visual_bounding_rect();
            assert!(!painted.is_positive() || held.contains_rect(painted), "{painted:?} outside {held:?}: {e:?}");
        }
    }
}
