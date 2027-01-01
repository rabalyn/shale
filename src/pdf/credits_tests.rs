//! The line of the makers in every export that shows a drawing (SHAPE-113), with no shape library at all.

use crate::app::{Modal, Options, ShaleApp};
use crate::drawing::{Scene, SAMPLE_SCENE};
use crate::pdf::export::tests::{contents, hex, page_streams};
use crate::pdf::export::{export_drawing, export_note, ExportOptions, Paper, Tiles};
use crate::shapes::label::{DeviceLabel, Label};
use crate::shapes::makers::Lookup;
use crate::site_export::test_support::{text, Fixture};
use crate::ui_test_support::Headless;
use crate::vault::Vault;
use eframe::egui::PointerButton;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// A name that every format would read as a command if it were not escaped.
pub(crate) const HOSTILE: &str = "A&B <i> \\input{y} #1 $z$";

/// A drawing with a device of each of two makers.
pub(crate) fn drawing() -> String {
    let mut scene = Scene::parse(SAMPLE_SCENE).unwrap();
    for (element, (maker, url)) in [0, 2].into_iter().zip([(HOSTILE, "https://acme.example/a_b"), ("Bright Light", "https://bright.example")]) {
        let label = Label::Device(DeviceLabel { device: "demo/box/a".into(), article: None, set: "1".into(), origin: Some("demo".into()), maker: Some(maker.to_string()), maker_url: Some(url.to_string()), details: None, object: None });
        assert!(crate::drawing::board::write_label(&mut scene.elements[element], &label));
    }
    scene.to_json()
}

fn options(notices: bool) -> ExportOptions {
    ExportOptions { notices, ..ExportOptions::for_note() }
}

fn vault(files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::new("credits-export");
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

/// How often the page text of `bytes` has `word`.
fn said(bytes: &[u8], word: &str) -> usize {
    contents(bytes).matches(&hex(word)).count()
}

// spec: SHAPE-113
#[test]
fn shape_113_every_export_names_every_maker_below_the_drawing_and_without_the_switch_none() {
    assert!(ExportOptions::for_note().notices, "on unless it is turned off");
    let json = drawing();
    let scene = Scene::parse(&json).unwrap();
    let (v, _d) = vault(&[("m.excalidraw", &json), ("Note.md", "![[m.excalidraw]]\n"), ("Board.md", "---\ntype: board\n---\n## Pinned\n- [[m.excalidraw]]\n")]);
    for notices in [true, false] {
        // the drawing as a PDF of its own, fitted to it and on a paper size
        for paper in [Paper::FitDrawing, Paper::A4] {
            let opts = ExportOptions { paper, notices, ..ExportOptions::for_drawing(&scene) };
            let pdf = export_drawing(&scene, "m", &opts, &HashMap::new()).unwrap();
            for word in ["Bright", "bright.example", "acme.example", "A&B"] {
                assert_eq!(said(&pdf, word) > 0, notices, "{paper:?} {notices}: {word}");
            }
            assert_eq!(String::from_utf8_lossy(&pdf).contains("/URI (https://bright.example/)"), notices, "{paper:?}");
        }
        // embedded in a note
        let note = export_note(&v, Path::new("Note.md"), "![[m.excalidraw]]\n", &options(notices)).unwrap();
        assert_eq!(said(&note, "Bright") > 0, notices, "note {notices}");
        // a board: once at its end for all its cards, and below the drawing on the page of its note
        let board = crate::pdf::board::export_board(&v, Path::new("Board.md"), &options(notices), None).unwrap().bytes;
        assert_eq!(said(&board, "Bright"), if notices { 2 } else { 0 }, "board {notices}");
        // the title page and the contents come first
        assert_eq!(page_streams(&board)[2].contains(&hex("Bright")), notices, "the board's own page");
        // LaTeX: text of the document below the picture, not a part of the picture
        let tex = crate::pdf::tex::writer_tests::doc_with("![[m.excalidraw]]\n", "pub", &options(notices), &[("author", "Ada")], &[("m.excalidraw", json.as_bytes())]).unwrap();
        assert_eq!(tex.tex.contains("Bright Light") && tex.tex.contains("\\href{https://bright.example/}{bright.example}"), notices, "{}", tex.tex);
        assert!(!tex.tex.contains("\\input{y}"), "the name stays text: {}", tex.tex);
        assert!(tex.files.iter().all(|(name, bytes)| !name.ends_with(".pdf") || said(bytes, "Bright") == 0), "not inside the picture");
    }
}

// spec: SHAPE-113
#[test]
fn shape_113_the_website_has_the_line_as_data_of_the_page_and_the_command_line_can_leave_it_out() {
    let json = drawing();
    let f = Fixture::with("makers", "\"include_tags\": [\"pub\"]", &[("N.md", "#pub\n![[m.excalidraw]]\n"), ("m.excalidraw", &json)]);
    let e = f.export();
    let data: serde_json::Value = serde_json::from_str(&text(&e, "data/drawing_credits.json")).unwrap();
    let line = data["/media/drawings/m.excalidraw.svg"].as_array().unwrap();
    let all: String = line.iter().flat_map(|p| [&p["text"], &p["shown"]]).filter_map(|v| v.as_str()).collect();
    assert!(all.contains("Bright Light") && all.contains(HOSTILE) && all.contains("bright.example"), "{all}");
    assert!(!text(&e, "static/media/drawings/m.excalidraw.svg").contains("Bright Light"), "not inside the picture");
    for no_notices in [false, true] {
        let out = f.root.join(if no_notices { "without" } else { "with" });
        let args = crate::site_export::cli::Args { data_dir: None, vault: f.dir.clone(), out: out.clone(), dry_run: false, no_notices };
        crate::site_export::cli::export(&args, &[], &crate::shapes::makers::Lookup::new(args.vault.clone(), Vec::new()), false, &Default::default(), &mut Vec::new(), &mut Vec::new()).unwrap();
        assert_eq!(out.join("data").join("drawing_credits.json").exists(), !no_notices);
    }
}

/// A drawing with one shape for each of these labels.
fn labelled(labels: Vec<DeviceLabel>) -> String {
    let mut scene = Scene::parse(SAMPLE_SCENE).unwrap();
    let shape = scene.elements[0].clone();
    scene.elements = labels
        .into_iter()
        .enumerate()
        .map(|(n, label)| {
            let mut element = shape.clone();
            element.id = format!("d{n}");
            assert!(crate::drawing::board::write_label(&mut element, &Label::Device(label)));
            element
        })
        .collect();
    scene.to_json()
}

fn device(folder: &str, maker: Option<(&str, &str)>) -> DeviceLabel {
    DeviceLabel { device: format!("{folder}/box/a"), article: None, set: "1".into(), origin: Some("demo".into()), maker: maker.map(|m| m.0.to_string()), maker_url: maker.map(|m| m.1.to_string()), details: None, object: None }
}

/// Where the runs of the line's size stand on every page with text: (x, y from the bottom, the run in hex).
fn small_runs(bytes: &[u8]) -> Vec<Vec<(f32, f32, String)>> {
    let run = |line: &str| -> Option<(f32, f32, String)> {
        let (head, tail) = line.split_once(" Tm <")?;
        head.contains(" 8.00 Tf ").then_some(())?;
        let mut back = head.rsplit(' ');
        let y = back.next()?.parse().ok()?;
        let x = back.next()?.parse().ok()?;
        Some((x, y, tail.split_once('>')?.0.to_string()))
    };
    page_streams(bytes).iter().map(|page| page.lines().filter_map(run).collect()).collect()
}

/// The largest width and height of the pages of `bytes`.
fn page_box(bytes: &[u8]) -> (f32, f32) {
    let text = String::from_utf8_lossy(bytes);
    let sizes = text.split("/MediaBox [0 0 ").skip(1).map(|rest| {
        let mut n = rest.split([' ', ']']).map(|n| n.parse::<f32>().unwrap());
        (n.next().unwrap(), n.next().unwrap())
    });
    sizes.fold((0.0, 0.0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
}

// spec: SHAPE-113
#[test]
fn shape_113_more_names_than_a_page_holds_go_on_to_further_pages_and_none_is_lost() {
    let names: Vec<(String, String)> = (0..100).map(|n| (format!("M{n:03} Industrial Electronics Company Limited"), format!("https://m{n:03}.example/products"))).collect();
    let json = labelled(names.iter().map(|(name, url)| device("demo", Some((name, url)))).collect());
    let scene = Scene::parse(&json).unwrap();
    let (v, _d) = vault(&[("m.excalidraw", &json), ("Note.md", "![[m.excalidraw]]\n"), ("Board.md", "---\ntype: board\n---\n## Pinned\n- [[m.excalidraw]]\n")]);
    let paper = ExportOptions { paper: Paper::A5, landscape: true, page_numbers: false, ..ExportOptions::for_drawing(&scene) };
    let drawing = export_drawing(&scene, "m", &paper, &HashMap::new()).unwrap();
    let small = ExportOptions { paper: Paper::A5, landscape: true, page_numbers: false, ..ExportOptions::for_note() };
    let note = export_note(&v, Path::new("Note.md"), "![[m.excalidraw]]\n", &small).unwrap();
    let board = crate::pdf::board::export_board(&v, Path::new("Board.md"), &small, None).unwrap().bytes;
    for (what, pdf) in [("drawing", &drawing), ("note", &note), ("board", &board)] {
        let (w, h) = page_box(pdf);
        let pages = small_runs(pdf);
        for n in 0..100 {
            let name = hex(&format!("M{n:03}"));
            assert!(pages.iter().flatten().any(|r| r.2.contains(&name)), "{what}: M{n:03} is missing");
        }
        assert!(pages.iter().flatten().all(|r| r.0 >= 0.0 && r.0 < w && r.1 >= 0.0 && r.1 < h), "{what}: a row outside its page");
        assert!(pages.len() > 1, "{what}: it takes more than one page");
    }
    // on the drawing's own page the line has a third of the usable height and no more, so the picture keeps two thirds
    let [top, _, bottom, _] = paper.margins();
    let third = bottom + (paper.page_size()[1] - top - bottom) / 3.0;
    let first = &small_runs(&drawing)[0];
    assert!(!first.is_empty() && first.iter().all(|r| r.1 >= bottom - 1.0 && r.1 <= third + 1.0), "{first:?}");
}

// spec: SHAPE-113
#[test]
fn shape_113_a_library_that_is_not_there_is_said_to_have_no_known_maker_on_every_way_out() {
    let json = labelled(vec![device("oldlib", None), device("demo", Some(("Bright Light", "https://bright.example")))]);
    let f = Fixture::with("makers-old", "\"include_tags\": [\"pub\"]", &[("N.md", "#pub\n![[m.excalidraw]]\n"), ("m.excalidraw", &json)]);
    let data = text(&f.export(), "data/drawing_credits.json");
    for word in ["whose maker is not known: ‘oldlib’.", "Bright Light", "bright.example"] {
        assert!(data.contains(word), "website: {word}: {data}");
    }
    // `export pdf` of a note and of a folder as a book
    let (_v, dir) = vault(&[("m.excalidraw", &json)]);
    std::fs::create_dir_all(dir.join("Sub")).unwrap();
    std::fs::write(dir.join("Sub/C.md"), "![[m.excalidraw]]\n").unwrap();
    let out = test_dir::TestDir::new("credits-old-out");
    for (source, file) in [("Sub/C.md", "note.pdf"), ("Sub", "book.pdf")] {
        let pdf = command(&dir, &out, source, file, &[]);
        for word in ["oldlib", "Bright", "bright.example"] {
            assert!(said(&pdf, word) > 0, "{source}: {word}");
        }
    }
}

/// The file `export pdf <source> -o <out>/<file>` writes, run in the vault `dir`.
fn command(dir: &Path, out: &Path, source: &str, file: &str, more: &[&str]) -> Vec<u8> {
    use crate::actions::test_support::{cli, env};
    let target = out.join(file);
    let (target_text, vault_text) = (target.to_string_lossy(), dir.to_string_lossy());
    let mut args = vec!["export", "pdf", source, "-o", &target_text, "--vault", &vault_text];
    args.extend(more);
    let mut world = env(out);
    world.cwd = dir.to_path_buf();
    let (code, _, err) = cli(&args, world);
    assert_eq!(code, 0, "{args:?}: {err}");
    std::fs::read(target).unwrap()
}

// spec: SHAPE-113, CLI-021
#[test]
fn shape_113_export_pdf_takes_no_notices_for_a_note_and_for_a_folder_as_a_book() {
    let (_v, dir) = vault(&[("m.excalidraw", &drawing())]);
    std::fs::create_dir_all(dir.join("Sub")).unwrap();
    std::fs::write(dir.join("Sub/C.md"), "![[m.excalidraw]]\n").unwrap();
    let out = test_dir::TestDir::new("credits-cli-out");
    for (source, name) in [("Sub/C.md", "note"), ("Sub", "book")] {
        assert!(said(&command(&dir, &out, source, &format!("{name}.pdf"), &[]), "Bright") > 0, "{name}");
        assert_eq!(said(&command(&dir, &out, source, &format!("{name}-without.pdf"), &["--no-notices"]), "Bright"), 0, "{name}");
    }
    let (code, help, _) = crate::actions::test_support::cli(&["export", "pdf", "--help"], crate::actions::test_support::env(&out));
    assert!(code == 0 && help.contains("--no-notices"), "{help}");
}

/// Frames until the control `key` of the export dialog has held still.
fn control(hl: &mut Headless, app: &mut ShaleApp, key: &str) -> eframe::egui::Rect {
    let (mut last, mut still) = (None, 0);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        hl.frames(app, 1);
        let now = match &app.modal {
            Some(Modal::Export(d)) if d.book.as_ref().is_none_or(|b| b.can_export()) => d.rects.iter().find(|r| r.0 == key).map(|r| r.1),
            _ => None,
        };
        still = if now.is_some() && now == last { still + 1 } else { 0 };
        if let (Some(rect), true) = (now, still >= 8) {
            return rect;
        }
        last = now;
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no control {key} in the export dialog");
}

// spec: SHAPE-113
#[test]
fn shape_113_the_switch_in_the_dialog_of_a_drawing_a_note_a_board_and_a_folder_takes_the_line_out_of_the_file() {
    let json = drawing();
    let board = "---\ntype: board\n---\n## Pinned\n- [[m.excalidraw]]\n";
    for (source, written) in [("m.excalidraw", "m"), ("Note.md", "Note"), ("Board.md", "Board"), ("Sub", "Sub")] {
        for without in [false, true] {
            let (_v, dir) = vault(&[("m.excalidraw", &json), ("Note.md", "![[m.excalidraw]]\n"), ("Board.md", board)]);
            std::fs::create_dir_all(dir.join("Sub")).unwrap();
            std::fs::write(dir.join("Sub/C.md"), "![[m.excalidraw]]\n").unwrap();
            let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
            let mut hl = Headless::new_held();
            hl.set_size(eframe::egui::Vec2::new(1500.0, 2400.0));
            hl.settle(&mut app);
            match source {
                "Sub" => app.open_export_folder_dialog(Path::new(source)),
                _ => app.open_export_dialog(Path::new(source)),
            }
            if without {
                let at = control(&mut hl, &mut app, "notices").center();
                hl.click(&mut app, at, PointerButton::Primary);
            }
            let at = control(&mut hl, &mut app, "export").center();
            hl.click(&mut app, at, PointerButton::Primary);
            let target = dir.join("exports").join(format!("{written}.pdf"));
            crate::ui_test_support::poll_until("the PDF is written", || {
                hl.frames(&mut app, 1);
                target.exists() && app.modal.is_none()
            });
            let pdf = std::fs::read(&target).unwrap();
            assert_eq!(said(&pdf, "Bright") > 0, !without, "{source}, without {without}");
        }
    }
}

// spec: SHAPE-113
#[test]
fn shape_113_a_drawing_as_high_as_the_page_gets_smaller_for_its_line_and_no_row_leaves_the_page() {
    let names: Vec<(String, String)> = (0..40).map(|n| (format!("M{n:03} Industrial Electronics Company Limited"), format!("https://m{n:03}.example/products"))).collect();
    let mut scene = Scene::parse(&labelled(names.iter().map(|(name, url)| device("demo", Some((name, url)))).collect())).unwrap();
    for element in &mut scene.elements {
        (element.x, element.y, element.width, element.height) = (0.0, 0.0, 60.0, 4000.0);
    }
    let json = scene.to_json();
    let (v, _d) = vault(&[("tall.excalidraw", &json)]);
    for paper in [Paper::A4, Paper::A5] {
        // a narrow column in the editor: its drawing, 420 high at most there, is as high as the page here
        let opts = ExportOptions { paper, page_numbers: false, column: Some(300.0), ..ExportOptions::for_note() };
        let [top, _, bottom, _] = opts.margins();
        let (height, usable) = (opts.page_size()[1], opts.page_size()[1] - top - bottom);
        // the caption of the file's name, a written one, and a numbered figure
        for text in ["![[tall.excalidraw]]\n", "![[tall.excalidraw|A tall shape]]\n", "![[tall.excalidraw|A tall shape]]{#fig:tall}\n"] {
            let pdf = export_note(&v, Path::new("Note.md"), text, &opts).unwrap();
            let pages = small_runs(&pdf);
            let all: Vec<_> = pages.iter().flatten().collect();
            assert!((0..40).all(|n| all.iter().any(|r| r.2.contains(&hex(&format!("M{n:03}"))))), "{paper:?} {text}: a name is missing");
            assert!(all.iter().all(|r| r.1 >= bottom - 1.0 && r.1 <= height - top), "{paper:?} {text}: a row outside the text area");
            // the first rows are below a picture of two thirds of the page at least
            let first = pages.iter().find(|p| p.iter().any(|r| r.2.contains(&hex("M000")))).unwrap();
            let highest = first.iter().filter(|r| r.2.contains(&hex("M000"))).map(|r| r.1).fold(0.0, f32::max);
            assert!(highest <= height - top - usable * 2.0 / 3.0, "{paper:?} {text}: {highest}");
        }
    }
}

// spec: SHAPE-113
#[test]
fn shape_113_a_picture_is_never_made_lower_than_a_third_of_the_page_for_what_stands_below_it() {
    let lowered = |height: f32, other: f32| crate::pdf::export::lowered(eframe::egui::Vec2::new(height / 2.0, height), 600.0, other);
    for (height, other, want) in [(500.0, 50.0, 500.0), (600.0, 150.0, 450.0), (600.0, 500.0, 200.0), (600.0, 900.0, 200.0), (120.0, 900.0, 120.0)] {
        let size = lowered(height, other);
        assert_eq!((size.x, size.y), (want / 2.0, want), "{height} beside {other}");
    }
}

/// A made-up maker and their address.
const MADE: (&str, &str) = ("Copper Lamp Works", "https://copper.example");

/// A `set.toml`, with `maker` as name and address.
fn set_toml(maker: Option<(&str, &str)>) -> String {
    let maker = maker.map_or_else(String::new, |(name, url)| format!("maker = \"{name}\"\nmaker_url = \"{url}\"\n"));
    format!("format = 1\nname = \"Set\"\nversion = \"1\"\nlicence = \"CC0\"\nsource = \"made up\"\n{maker}")
}

/// A device of the library `folder` as a shape placed with an older Shale has it: without a maker.
fn old(origin: &str, folder: &str) -> DeviceLabel {
    DeviceLabel { origin: Some(origin.into()), ..device(folder, None) }
}

/// A published vault that shows the drawing `json` in a note, on a board and in a folder.
fn shown(tag: &str, json: &str) -> Fixture {
    let board = "---\ntype: board\n---\n## Pinned\n- [[m.excalidraw]]\n";
    let note = "![[m.excalidraw]]\n";
    Fixture::with(tag, "\"include_tags\": [\"pub\"]", &[("N.md", "#pub\n![[m.excalidraw]]\n"), ("m.excalidraw", json), ("Note.md", note), ("Board.md", board), ("Sub/C.md", note)])
}

/// Whether what one way out wrote has a word.
type Says = Box<dyn Fn(&str) -> bool>;

fn in_pdf(bytes: Vec<u8>) -> Says {
    let text = contents(&bytes);
    Box::new(move |word| text.contains(&hex(word)))
}

fn in_text(text: String) -> Says {
    Box::new(move |word| text.contains(word))
}

/// What every way out writes for the drawing of `f`, asked through `makers`.
fn ways_out(f: &Fixture, json: &str, makers: &Arc<Lookup>) -> Vec<(&'static str, Says)> {
    let v = f.vault();
    let scene = Scene::parse(json).unwrap();
    let opts = ExportOptions { paper: Paper::A4, ..ExportOptions::drawing(&scene, makers.clone()) };
    let drawing = export_drawing(&scene, "m", &opts, &HashMap::new()).unwrap();
    let note = export_note(&v, Path::new("Note.md"), "![[m.excalidraw]]\n", &ExportOptions::note(makers.clone())).unwrap();
    let board = crate::pdf::board::export_board(&v, Path::new("Board.md"), &ExportOptions::note(makers.clone()), None).unwrap().bytes;
    let folder = crate::pdf::book_export::export_folder_made(&f.dir, Path::new("Sub"), ExportOptions::note(makers.clone())).unwrap().bytes;
    let latex = crate::pdf::tex::writer_tests::doc_with("![[m.excalidraw]]\n", "pub", &ExportOptions::note(makers.clone()), &[("author", "Ada")], &[("m.excalidraw", json.as_bytes())]).unwrap().tex;
    let site = crate::site_export::plan::build_with(&v, false, makers, &Default::default()).unwrap();
    let data = if crate::site_export::test_support::has(&site, "data/drawing_credits.json") { text(&site, "data/drawing_credits.json") } else { String::new() };
    vec![("drawing", in_pdf(drawing)), ("note", in_pdf(note)), ("board", in_pdf(board)), ("folder", in_pdf(folder)), ("latex", in_text(latex)), ("website", in_text(data))]
}

/// Every way out of `f` has each of `there` and none of `not`.
fn every_way(f: &Fixture, json: &str, makers: Arc<Lookup>, there: &[&str], not: &[&str]) {
    for (way, says) in ways_out(f, json, &makers) {
        for word in there {
            assert!(says(word), "{way}: {word:?} is missing");
        }
        for word in not {
            assert!(!says(word), "{way}: {word:?} is said");
        }
    }
    assert_eq!(std::fs::read_to_string(f.dir.join("m.excalidraw")).unwrap(), json, "nothing is written into the drawing");
}

/// The libraries of the vault of `f` alone.
fn of_vault(f: &Fixture) -> Arc<Lookup> {
    Arc::new(Lookup::new(f.dir.clone(), Vec::new()))
}

// spec: SHAPE-113
#[test]
fn shape_113_an_old_shape_of_a_vault_library_names_its_maker_on_every_way_out() {
    let json = labelled(vec![old("vault", "zzmine")]);
    let f = shown("makers-vault", &json);
    f.file(".shale/shapes/zzmine/set.toml", &set_toml(Some(MADE)));
    every_way(&f, &json, of_vault(&f), &["Copper", "copper.example"], &["zzmine"]);
}

// spec: SHAPE-113
#[test]
fn shape_113_an_old_shape_of_an_installed_add_on_names_its_maker_also_while_the_add_on_is_off() {
    use crate::extension::package::installer::{BundledInstaller, Kind};
    use crate::extension::package::target::Target;
    let installed = test_dir::TestDir::new("makers-add-on");
    let target = Target::current().expect("a system with packages");
    let manifest = "id = \"drawings\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n[[shape_sets]]\nid = \"zztheirs\"\nname = \"Theirs\"\ndir = \"shapes/zztheirs\"\n";
    crate::fsutil::write_atomic(&installed.join(target.helper_name("drawings")), b"helper").unwrap();
    crate::fsutil::write_atomic(&installed.join("shale-source-drawings.toml"), manifest.as_bytes()).unwrap();
    let set = installed.join("shale-source-drawings.shapes").join("zztheirs");
    std::fs::create_dir_all(&set).unwrap();
    crate::fsutil::write_atomic(&set.join("set.toml"), set_toml(Some(MADE)).as_bytes()).unwrap();
    let installer = BundledInstaller::new(Kind::MacBundle, installed.to_path_buf(), "0.1.0", target);
    let json = labelled(vec![old("drawings", "zztheirs")]);
    let f = shown("makers-off", &json);
    // (an export asks every installed add-on: which are on is not part of the question)
    every_way(&f, &json, crate::app::makers_lookup(&installer, &f.dir), &["Copper", "copper.example"], &["zztheirs"]);
}

// spec: SHAPE-111, SHAPE-113
#[test]
fn shape_113_libraries_that_name_no_maker_leave_every_way_out_without_a_line() {
    let json = labelled(vec![old("vault", "zzplain")]);
    let f = shown("makers-none", &json);
    f.file(".shale/shapes/zzplain/set.toml", &set_toml(None));
    every_way(&f, &json, of_vault(&f), &[], &["trademarks", "zzplain"]);
    assert!(!crate::site_export::test_support::has(&f.export(), "data/drawing_credits.json"), "no file on the website");
}

// spec: SHAPE-111, SHAPE-113
#[test]
fn shape_113_a_library_that_is_not_there_has_its_own_sentence_alone_and_after_a_maker() {
    let json = labelled(vec![old("vault", "goneaway")]);
    let f = shown("makers-gone", &json);
    every_way(&f, &json, of_vault(&f), &["goneaway", "known"], &["trademarks"]);
    let json = labelled(vec![old("vault", "goneaway"), device("demo", Some(MADE))]);
    let f = shown("makers-gone-after", &json);
    every_way(&f, &json, of_vault(&f), &["goneaway", "known", "Copper", "copper.example", "trademarks"], &[]);
}

// spec: SHAPE-113
#[test]
fn shape_113_a_set_file_that_is_broken_counts_as_not_there_and_the_export_succeeds() {
    let json = labelled(vec![old("vault", "goneaway")]);
    let f = shown("makers-broken", &json);
    f.file(".shale/shapes/goneaway/set.toml", "maker = \"Copper Lamp Works\"\nnot toml at all [");
    every_way(&f, &json, of_vault(&f), &["goneaway", "known"], &["Copper"]);
}

// spec: SHAPE-113
// (a link without extra rights is a Unix thing; the load refuses a link on every system by the same test)
#[cfg(unix)]
#[test]
fn shape_113_a_set_file_that_is_a_link_counts_as_not_there_and_the_export_succeeds() {
    let json = labelled(vec![old("vault", "goneaway")]);
    let f = shown("makers-linked", &json);
    f.file("elsewhere.toml", &set_toml(Some(MADE)));
    let set = f.dir.join(".shale").join("shapes").join("goneaway");
    std::fs::create_dir_all(&set).unwrap();
    std::os::unix::fs::symlink(f.dir.join("elsewhere.toml"), set.join("set.toml")).unwrap();
    every_way(&f, &json, of_vault(&f), &["goneaway", "known"], &["Copper"]);
}

// spec: SHAPE-113, CLI-021
#[test]
fn shape_113_the_command_line_names_the_maker_of_an_old_shape_of_a_vault_library() {
    use crate::actions::test_support::{cli, env};
    let json = labelled(vec![old("vault", "mine")]);
    let f = shown("makers-cli-old", &json);
    f.file(".shale/shapes/mine/set.toml", &set_toml(Some(MADE)));
    // a note with a print setting of its own goes the same way
    f.file("Set.md", "---\nprint-toc: false\n---\n![[m.excalidraw]]\n");
    let out = test_dir::TestDir::new("credits-cli-old");
    for (source, file) in [("Note.md", "note.pdf"), ("Set.md", "set.pdf"), ("Sub", "book.pdf")] {
        let pdf = command(&f.dir, &out, source, file, &[]);
        assert!(said(&pdf, "Copper") > 0 && said(&pdf, "copper.example") > 0, "{source}");
    }
    let site = out.join("site");
    let (site_text, vault_text) = (site.to_string_lossy(), f.dir.to_string_lossy());
    let (code, _, err) = cli(&["export", "site", &site_text, "--vault", &vault_text], env(&out));
    assert_eq!(code, 0, "{err}");
    let data = std::fs::read_to_string(site.join("data").join("drawing_credits.json")).unwrap();
    assert!(data.contains("Copper Lamp Works") && data.contains("copper.example"), "{data}");
}

// spec: SHAPE-113
#[test]
fn shape_113_a_dialog_opened_before_the_libraries_are_read_gets_the_right_count_and_file() {
    let folders: Vec<String> = (0..8).map(|n| format!("made-up-library-number-{n}")).collect();
    let mut scene = Scene::parse(&labelled(folders.iter().map(|folder| old("vault", folder)).collect())).unwrap();
    for element in &mut scene.elements {
        (element.x, element.y, element.width, element.height) = (0.0, 0.0, 60.0, 1000.0);
    }
    let (_v, dir) = vault(&[("m.excalidraw", &scene.to_json())]);
    for folder in &folders {
        let set = dir.join(".shale").join("shapes").join(folder);
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join("set.toml"), set_toml(None)).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let mut hl = Headless::new_held();
    hl.set_size(eframe::egui::Vec2::new(1500.0, 2400.0));
    // before the first frame: the window has read no library yet
    app.open_export_dialog(Path::new("m.excalidraw"));
    let pages = |app: &ShaleApp| {
        let Some(Modal::Export(d)) = &app.modal else { panic!("the export dialog") };
        crate::pdf::export::pages::said(d.facts.as_ref().expect("a drawing"), &d.opts).unwrap()
    };
    let Some(Modal::Export(d)) = &mut app.modal else { panic!("the export dialog") };
    assert!(d.opts.shape_makers.known().is_none(), "nothing is read yet");
    d.opts.paper = Paper::A4;
    d.opts.landscape = false;
    d.opts.tiles = Some(Tiles { percent: 100.0, anchor: None, overlap: false });
    // without the libraries the eight of them would be named as unknown, on a page of their own
    assert!(pages(&app).starts_with("2 "), "{}", pages(&app));
    crate::ui_test_support::poll_until("the libraries are read", || {
        hl.frames(&mut app, 1);
        matches!(&app.modal, Some(Modal::Export(d)) if d.opts.shape_makers.known().is_some())
    });
    assert!(pages(&app).starts_with("1 "), "{}", pages(&app));
    let at = control(&mut hl, &mut app, "export").center();
    hl.click(&mut app, at, PointerButton::Primary);
    let target = dir.join("exports").join("m.pdf");
    crate::ui_test_support::poll_until("the PDF is written", || {
        hl.frames(&mut app, 1);
        target.exists() && app.modal.is_none()
    });
    let pdf = std::fs::read(&target).unwrap();
    assert_eq!(String::from_utf8_lossy(&pdf).matches("/Type /Page /Parent").count(), 1);
    assert_eq!(said(&pdf, "made-up-library"), 0);
}
