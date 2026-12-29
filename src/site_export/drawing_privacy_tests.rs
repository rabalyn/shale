//! What a drawing, a canvas card and a `.bib` file may put into the site (SITE-108, SITE-106, SITE-037, SITE-077, #1513): the files they name pass the privacy test
//! every other file passes before they are read, and no name or folder of a note or file that is not published reaches a file of the site.

use super::test_support::{everything, has, page, paths, svg_words, text, Fixture};
use crate::drawing::{excalidraw_md, Scene};
use crate::markdown::export_scope::{FILE_NOT_AVAILABLE, NOT_AVAILABLE};

const PRIVATE: [u8; 4] = [201, 17, 99, 255];
const OPEN: [u8; 4] = [10, 200, 30, 255];

/// A mail that is a private note (SITE-056), so every file it links is private (ADDON-036); `extra` is more of its front matter.
fn mail(extra: &str) -> String {
    format!("---\ntype: email\n{extra}---\nsee [[Geheim/photo.png]] and [[Geheimzeichnung.excalidraw]] and [[refs.bib]]\n")
}

fn png(c: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(8, 6, image::Rgba(c)).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// A drawing of the Obsidian plugin with one picture, `file` as its embedded file.
fn drawing_of(file: &str) -> String {
    let scene = Scene::parse(r#"{"type":"excalidraw","version":2,"elements":[{"id":"a","type":"image","x":0,"y":0,"width":40,"height":30,"fileId":"f1"},{"id":"t","type":"text","x":0,"y":50,"width":80,"height":20,"text":"label","fontSize":20,"fontFamily":2}],"files":{}}"#).unwrap();
    excalidraw_md::new_file(&scene).replace("\n%%\n## Drawing", &format!("\n## Embedded Files\nf1: [[{file}]]\n\n%%\n## Drawing"))
}

/// The colour of the first pixel of every picture written into the SVG, found by decoding the PNG: what a name search cannot see.
fn pictures_in(svg: &str) -> Vec<[u8; 4]> {
    svg.split("href=\"data:image/png;base64,")
        .skip(1)
        .map(|r| {
            let bytes = crate::encoding::base64_decode(r.split('"').next().unwrap().as_bytes());
            image::load_from_memory(&bytes).unwrap().to_rgba8().get_pixel(0, 0).0
        })
        .collect()
}

fn vault(tag: &str, mail_text: &str) -> Fixture {
    let f = Fixture::with(
        tag,
        "\"all_notes\": true",
        &[("N.md", "![[Plan.excalidraw.md]]\n\n![[Open.excalidraw.md]]\n"), ("Plan.excalidraw.md", &drawing_of("Geheim/photo.png")), ("Open.excalidraw.md", &drawing_of("Pics/open.png")), ("Mail1.md", mail_text)],
    );
    f.bytes("Geheim/photo.png", &png(PRIVATE));
    f.bytes("Pics/open.png", &png(OPEN));
    f
}

// spec: SITE-108
#[test]
fn site_108_a_picture_of_a_drawing_that_does_not_pass_the_privacy_test_is_the_dashed_box_and_is_not_read() {
    let e = vault("s108a", &mail("")).export();
    let plan = text(&e, "static/media/drawings/Plan.excalidraw.md.svg");
    assert!(pictures_in(&plan).is_empty() && !plan.contains("<image") && plan.contains("<line"), "the picture is the dashed box: {plan}");
    // a picture that passes the test is in the SVG, found by its colour
    assert_eq!(pictures_in(&text(&e, "static/media/drawings/Open.excalidraw.md.svg")), [OPEN]);
    // no file of the site holds the name or the folder, and the picture's bytes are in no copied file either
    let all = everything(&e).to_lowercase();
    assert!(!all.contains("photo.png") && !all.contains("geheim"), "{all}");
    assert!(!paths(&e).iter().any(|p| p.contains("photo")), "{:?}", paths(&e));
    // the summary says which drawing and which file, once
    let said: Vec<&String> = e.warnings.iter().filter(|w| w.contains("Plan.excalidraw.md") && w.contains("Geheim/photo.png")).collect();
    assert_eq!(said.len(), 1, "{:?}", e.warnings);
    assert!(said[0].contains("a private note links it"), "{said:?}");
}

// spec: SITE-108
#[test]
fn site_108_a_private_note_that_is_published_itself_brings_its_picture() {
    let e = vault("s108b", &mail("publish: true\n")).export();
    assert_eq!(pictures_in(&text(&e, "static/media/drawings/Plan.excalidraw.md.svg")), [PRIVATE]);
    assert!(!e.warnings.iter().any(|w| w.contains("photo.png")), "{:?}", e.warnings);
}

// spec: SITE-108
#[test]
fn site_108_a_picture_stored_in_the_drawing_stays_when_the_file_is_held_back() {
    let d = test_dir::TestDir::new("s108c");
    std::fs::create_dir_all(d.join("Geheim")).unwrap();
    std::fs::write(d.join("Geheim/photo.png"), png(PRIVATE)).unwrap();
    let v = crate::vault::Vault::open(&d).unwrap();
    let url = format!("data:image/png;base64,{}", super::svg::base64(&png(OPEN)));
    let mut scene = Scene::parse(&format!(
        r#"{{"type":"excalidraw","version":2,"elements":[
            {{"id":"a","type":"image","x":0,"y":0,"width":20,"height":10,"fileId":"f1"}},
            {{"id":"b","type":"image","x":30,"y":0,"width":20,"height":10,"fileId":"f2"}}],
          "files":{{"f2":{{"mimeType":"image/png","id":"f2","dataURL":"{url}"}}}}}}"#
    ))
    .unwrap();
    scene.embedded = vec![("f1".into(), "Geheim/photo.png".into())];
    let rel = std::path::Path::new("S.excalidraw");
    let all = crate::drawing::pictures::images_where(&scene, &v, rel, &|_| true);
    assert_eq!(all["f1"].get_pixel(0, 0).0, PRIVATE);
    let held = crate::drawing::pictures::images_where(&scene, &v, rel, &|_| false);
    assert_eq!(held.len(), 1, "the file is not read, the picture of the drawing is its own");
    assert_eq!(held["f2"].get_pixel(0, 0).0, OPEN);
    assert_eq!(crate::drawing::pictures::images(&scene, &v, rel).len(), 2, "the other exports ask nothing");
}

// spec: SITE-108, SITE-106
#[test]
fn site_108_a_drawing_that_a_private_note_links_is_not_read_and_is_one_phrase() {
    let f = vault("s108d", &mail(""));
    f.file("Geheimzeichnung.excalidraw", r#"{"type":"excalidraw","version":2,"elements":[{"id":"t","type":"text","x":0,"y":0,"width":90,"height":20,"text":"GEHEIMZEICHNUNG","fontSize":20,"fontFamily":2}]}"#);
    f.file("N.md", "![[Geheimzeichnung.excalidraw]]\n\n![[Geheimzeichnung.excalidraw|my own words]]\n");
    let e = f.export();
    let b = page(&e, "n.md");
    assert!(b.contains(FILE_NOT_AVAILABLE) && b.contains("my own words") && !b.contains("Geheimzeichnung"), "{b}");
    assert!(!has(&e, "static/media/drawings/Geheimzeichnung.excalidraw.svg"), "{:?}", paths(&e));
    assert!(!everything(&e).contains("GEHEIMZEICHNUNG") && !everything(&e).to_lowercase().contains("geheimzeichnung"));
    assert!(e.warnings.iter().any(|w| w.contains("N.md") && w.contains("Geheimzeichnung.excalidraw") && w.contains("a private note links it")), "{:?}", e.warnings);
    // the private note published itself: the drawing comes
    f.file("Mail1.md", &mail("publish: true\n"));
    let e = f.export();
    assert!(has(&e, "static/media/drawings/Geheimzeichnung.excalidraw.svg") && text(&e, "static/media/drawings/Geheimzeichnung.excalidraw.svg").contains("GEHEIMZEICHNUNG"));
}

const BOARD: &str = r##"{"nodes":[
{"id":"c1","type":"file","file":"Geheim/Plan for Anna.md","subpath":"#Haushalt","x":0,"y":0,"width":200,"height":60},
{"id":"c2","type":"file","file":"Geheim/photo.png","x":0,"y":100,"width":200,"height":60},
{"id":"c3","type":"file","file":"Fehlt/Nirgends.md","x":0,"y":200,"width":200,"height":60},
{"id":"c4","type":"file","file":"Public.md","subpath":"#Goals","x":300,"y":0,"width":200,"height":60},
{"id":"c5","type":"text","text":"see [[Geheim/Plan for Anna|Annas plan]]","x":300,"y":100,"width":200,"height":60}
],"edges":[]}"##;

// spec: SITE-108, SITE-007, SITE-037
#[test]
fn site_108_a_file_card_of_a_canvas_names_no_note_or_file_that_is_not_published() {
    let f = Fixture::with(
        "s108e",
        "\"include_tags\": [\"pub\"]",
        &[("N.md", "#pub\n![[Board.canvas]]\n"), ("Public.md", "#pub\n# Goals\nA public note.\n"), ("Geheim/Plan for Anna.md", "# Anna\n## Haushalt\nTEXTDERNOTIZ\n"), ("Board.canvas", BOARD)],
    );
    f.bytes("Geheim/photo.png", &png(PRIVATE));
    let e = f.export();
    let board = text(&e, "static/media/drawings/Board.canvas.svg");
    let words = svg_words(&board);
    assert_eq!(words.matches(NOT_AVAILABLE).count(), 2, "a note that is not published and one that is not there: {board}");
    assert_eq!(words.matches(FILE_NOT_AVAILABLE).count(), 1, "{board}");
    assert!(words.contains("Public &gt; Goals") && board.contains("<a href=\"../../public/#goals\""), "a published note is its title and its heading, and a link: {board}");
    assert!(words.contains("see Annas plan"), "what the person typed keeps its shown text: {board}");
    assert_eq!(board.matches("<a href").count(), 2, "the shape and its label of the published card: {board}");
    // the words fit their cards: one or two lines each, and the size said in the page is that of the picture
    assert!(board.matches("<text").count() <= 8, "{board}");
    let size = board.split("viewBox=\"0 0 ").nth(1).unwrap().split('"').next().unwrap().replace(' ', "x");
    assert!(page(&e, "n.md").contains(&format!("shale:drawing={size}")), "{size}");
    let all = everything(&e).to_lowercase();
    for word in ["plan for anna", "geheim", "photo.png", "nirgends", "fehlt", "haushalt"] {
        assert!(!all.contains(word), "{word} is in a file of the site: {all}");
    }
    for card in ["Geheim/Plan for Anna", "Geheim/photo.png", "Fehlt/Nirgends"] {
        assert_eq!(e.warnings.iter().filter(|w| w.contains("Board.canvas") && w.contains(card) && w.contains("not published")).count(), 1, "{card}: {:?}", e.warnings);
    }
}

// spec: SITE-108, SITE-037
#[test]
fn site_108_a_canvas_that_was_converted_to_a_drawing_is_held_back_the_same_way() {
    let board = crate::drawing::canvas::converted_file(std::path::Path::new("Board.canvas"), BOARD).unwrap();
    let f = Fixture::with("s108f", "\"include_tags\": [\"pub\"]", &[("N.md", "#pub\n![[Board.excalidraw.md]]\n"), ("Public.md", "#pub\n# Goals\n"), ("Geheim/Plan for Anna.md", "# Anna\n"), ("Board.excalidraw.md", &board)]);
    let e = f.export();
    let svg = text(&e, "static/media/drawings/Board.excalidraw.md.svg");
    assert!(svg_words(&svg).contains(NOT_AVAILABLE) && svg_words(&svg).contains("Public &gt; Goals"), "{svg}");
    let all = everything(&e).to_lowercase();
    assert!(!all.contains("plan for anna") && !all.contains("geheim"), "{all}");
}

// spec: SITE-108, SITE-077
#[test]
fn site_108_a_bib_file_that_does_not_pass_the_privacy_test_is_no_bibliography() {
    const BIB: &str = "@book{a, author = {Meier, Anna}, title = {Alpha}, date = {2020}, publisher = {P}}\n";
    let note = "---\nbibliography: refs.bib\n---\nAs [@a] says.\n";
    let f = Fixture::with("s108g", "\"all_notes\": true", &[("Paper.md", note), ("Plain.md", "As [@a] says.\n"), ("refs.bib", BIB), ("Mail1.md", &mail(""))]);
    // the settings name it as the default of every note
    f.file(".shale/settings.json", r#"{"version": 1, "bibliography": "refs.bib", "publish": {"enabled": true, "all_notes": true}}"#);
    let e = f.export();
    // as if there were no such file: the same pages
    let without = Fixture::with("s108g2", "\"all_notes\": true", &[("Paper.md", note), ("Plain.md", "As [@a] says.\n")]);
    without.file(".shale/settings.json", r#"{"version": 1, "bibliography": "refs.bib", "publish": {"enabled": true, "all_notes": true}}"#);
    let none = without.export();
    for name in ["paper.md", "plain.md"] {
        let p = page(&e, name);
        assert!(!p.contains("Meier") && !p.contains("Alpha") && !p.contains("bib-entry"), "{name}: {p}");
        // (the two vaults are written at two moments, so the date of the last change may differ)
        let undated = |t: String| t.lines().filter(|l| !l.contains("lastmod")).map(str::to_string).collect::<Vec<_>>();
        assert!(undated(p.clone()).iter().any(|l| l.contains("says.")), "{p}");
        assert_eq!(undated(p), undated(page(&none, name)), "the citations are written as without a bibliography");
    }
    assert!(!everything(&e).contains("Meier"));
    for note in ["Paper.md", "Plain.md"] {
        let said = e.warnings.iter().filter(|w| w.contains(note) && w.contains("refs.bib") && w.contains("a private note links it") && w.contains("No bibliography is in effect")).count();
        assert_eq!(said, 1, "{note}: {:?}", e.warnings);
    }
    // the private note published itself: the file is read
    f.file("Mail1.md", &mail("publish: true\n"));
    let e = f.export();
    assert!(page(&e, "paper.md").contains("Meier") && page(&e, "plain.md").contains("Meier"), "{}", page(&e, "paper.md"));
}

// spec: SITE-108
#[test]
fn site_108_the_other_exports_read_a_bib_file_as_before() {
    let d = test_dir::TestDir::new("s108h");
    std::fs::write(d.join("refs.bib"), "@book{a, author = {Meier, Anna}, title = {Alpha}, date = {2020}, publisher = {P}}\n").unwrap();
    std::fs::write(d.join("Paper.md"), "---\nbibliography: refs.bib\n---\nAs [@a] says.\n").unwrap();
    let v = crate::vault::Vault::open(&d).unwrap();
    let text = std::fs::read_to_string(d.join("Paper.md")).unwrap();
    let view = crate::thesis::export::Bibliographies::new(&v).view(&v, std::path::Path::new("Paper.md"), &text, None).unwrap();
    assert!(view.references().iter().any(|r| r.text.contains("Meier")), "{:?}", view.warnings(&text));
    let private = std::collections::BTreeSet::from([std::path::PathBuf::from("refs.bib")]);
    let site = crate::thesis::export::Bibliographies::for_site(&v, &private).view(&v, std::path::Path::new("Paper.md"), &text, None).unwrap();
    assert!(site.references().is_empty() && site.warnings(&text).iter().any(|w| w.contains("refs.bib")));
}
