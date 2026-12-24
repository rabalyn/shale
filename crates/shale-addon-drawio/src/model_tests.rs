use crate::error::Error;
use crate::limits::Limits;
use crate::model::{assign_item_ids, is_safe_id, CellKind, Diagram, Page, Point, Repairs};
use crate::testkit::{compressed_mxfile, drawio_png, drawio_svg, model, mxfile, small, vertex, FLOWCHART, TWO_PAGES};

fn read_with(cells: &str, limits: &Limits) -> Result<Page, Error> {
    let mut diagram = Diagram::read(mxfile(&[("P", &model(cells))]).as_bytes(), limits)?;
    Ok(diagram.pages.remove(0))
}

fn page_of(cells: &str) -> Page {
    read_with(cells, &small()).unwrap()
}

fn position(page: &Page, id: &str) -> usize {
    page.cells.iter().position(|c| c.id == id).unwrap()
}

// spec: DIO-030
#[test]
fn dio_030_the_settings_of_the_model_are_read_with_the_defaults_of_draw_io() {
    let page = page_of("");
    let s = &page.settings;
    assert_eq!((s.dx, s.dy, s.grid, s.grid_size, s.page, s.page_width, s.page_height), (10.0, 20.0, true, 10.0, true, 300.0, 200.0));
    assert_eq!((s.background.as_deref(), s.math, s.shadow), (None, false, false));
    let flow_diagram = Diagram::read(FLOWCHART.as_bytes(), &small()).unwrap();
    let flow = &flow_diagram.pages[0].settings;
    assert_eq!((flow.background.as_deref(), flow.page_width, flow.page_height, flow.dx, flow.dy), (Some("#ffffff"), 850.0, 1100.0, 1100.0, 700.0));
    let bare = Diagram::read(b"<mxGraphModel grid=\"0\" page=\"0\" math=\"1\" shadow=\"1\" pageWidth=\"x\"/>", &small()).unwrap();
    let b = &bare.pages[0].settings;
    assert_eq!((b.grid, b.page, b.math, b.shadow, b.page_width, b.page_height), (false, false, true, true, 827.0, 1169.0));
    assert_eq!(bare.pages[0].repairs.bad_numbers, 1);
}

// spec: DIO-031, DIO-032, DIO-035
#[test]
fn dio_031_a_flowchart_gives_its_layers_cells_geometry_and_links_in_document_order() {
    let diagram = Diagram::read(FLOWCHART.as_bytes(), &small()).unwrap();
    assert!(diagram.notes().is_empty(), "{:?}", diagram.notes());
    let page = &diagram.pages[0];
    assert_eq!((page.name.as_str(), page.item_id.as_str(), page.root_id.as_str(), page.compressed), ("Order flow", "page-flow", "0", false));
    let ids: Vec<&str> = page.cells.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["1", "lane", "start", "check", "ship", "e1", "e2", "e3", "wait", "note", "layer2", "hidden"]);
    assert!(page.cells.iter().all(|c| c.item_id == c.id));
    assert_eq!(page.layers, [0, 10]);
    let kinds: Vec<CellKind> = page.cells.iter().map(|c| c.kind).collect();
    assert_eq!((kinds[0], kinds[1], kinds[5], kinds[10]), (CellKind::Plain, CellKind::Vertex, CellKind::Edge, CellKind::Plain));
    let start = &page.cells[2];
    assert_eq!((start.parent, start.layer), (Some(1), 0));
    assert_eq!(page.cells[1].parent, Some(0));
    assert!(page.cells[0].is_layer() && !start.is_layer());
    let e1 = &page.cells[5];
    assert_eq!((e1.source.as_deref(), e1.source_cell, e1.target_cell), (Some("start"), Some(2), Some(3)));
    let lane = page.cells[1].geometry.as_ref().unwrap();
    assert_eq!((lane.x, lane.y, lane.width, lane.height, lane.relative), (40.0, 40.0, 360.0, 220.0, false));
    let e2 = page.cells[6].geometry.as_ref().unwrap();
    assert_eq!((e2.relative, e2.x, e2.offset, e2.points.clone()), (true, -0.2, Some(Point { x: 0.0, y: 0.0 }), vec![Point { x: 260.0, y: 75.0 }]));
    let e3 = page.cells[7].geometry.as_ref().unwrap();
    assert_eq!((e3.source_point, e3.target_point), (Some(Point { x: 200.0, y: 300.0 }), Some(Point { x: 200.0, y: 340.0 })));
    assert_eq!(page.cells[7].target_cell, Some(8), "an edge may name the id of a wrapper");
    assert_eq!(page.cells[3].value, "<b>Stock</b> available?");
    assert_eq!(page.cells[9].value, "Draft\nsecond line");
    let (layer2, hidden) = (&page.cells[10], &page.cells[11]);
    assert!(!layer2.visible && hidden.visible);
    assert_eq!(hidden.layer, 10);
}

// spec: DIO-032
#[test]
fn dio_032_a_wrapper_gives_the_label_the_link_the_tooltip_and_the_user_data() {
    let page = Diagram::read(FLOWCHART.as_bytes(), &small()).unwrap().pages.remove(0);
    let wait = &page.cells[8];
    assert_eq!((wait.kind, wait.value.as_str(), wait.style.as_str()), (CellKind::Vertex, "Wait for %supplier%", "rounded=0;whiteSpace=wrap;html=1;"));
    let w = wait.wrapper.as_ref().unwrap();
    assert_eq!((w.placeholders, w.link.as_deref(), w.tooltip.as_deref(), w.tags.as_deref()), (true, Some("https://example.org/acme"), Some("Supplier lead time"), None));
    assert_eq!(w.data, [("supplier".to_string(), "ACME".to_string())]);
    assert_eq!(wait.geometry.as_ref().unwrap().width, 120.0);
    assert_eq!((wait.attribute("supplier"), wait.attribute("id"), wait.attribute("label"), wait.attribute("nope")), (Some("ACME"), Some("wait"), Some("Wait for %supplier%"), None));
    assert_eq!(page.cells[2].attribute("id"), None, "a cell with no wrapper has no attributes");
}

// spec: DIO-032
#[test]
fn dio_032_the_other_wrappers_the_flags_and_the_elements_that_are_no_cells() {
    let cells = "<UserObject id=\"u\" label=\"L\" tooltip=\"\" tags=\"a b\" extra=\"1\"><mxCell vertex=\"1\" parent=\"1\" value=\"ignored\"/></UserObject>\
        <object id=\"o\"><mxCell value=\"V\" vertex=\"1\" parent=\"1\"/></object>\
        <mxCell id=\"both\" vertex=\"1\" edge=\"1\" parent=\"1\"/><mxCell id=\"t\" edge=\"true\" parent=\"1\" visible=\"false\" collapsed=\"1\"/><foo id=\"x\"/>";
    let page = page_of(cells);
    let u = &page.cells[position(&page, "u")];
    assert_eq!(u.value, "L");
    let w = u.wrapper.as_ref().unwrap();
    assert_eq!((w.tooltip.as_deref(), w.tags.as_deref(), w.placeholders), (None, Some("a b"), false));
    assert_eq!(w.data, [("extra".to_string(), "1".to_string())]);
    assert_eq!(page.cells[position(&page, "o")].value, "V");
    assert_eq!(page.cells[position(&page, "both")].kind, CellKind::Edge, "a cell that is a vertex and an edge is an edge");
    let t = &page.cells[position(&page, "t")];
    assert_eq!((t.kind, t.visible, t.collapsed), (CellKind::Edge, false, true));
    assert_eq!(page.repairs.skipped_elements, 1);
}

// spec: DIO-033
#[test]
fn dio_033_missing_duplicate_and_unsafe_ids_get_a_safe_unique_item_id() {
    let long = "q".repeat(300);
    let cells = format!(
        "<mxCell id=\"a\" vertex=\"1\" parent=\"1\"/><mxCell id=\"a\" vertex=\"1\" parent=\"1\"/><mxCell vertex=\"1\" parent=\"1\"/><mxCell id=\"cell-3\" vertex=\"1\" parent=\"1\"/>\
         <mxCell id=\"x&#10;y\" vertex=\"1\" parent=\"1\"/><mxCell id=\"{long}\" vertex=\"1\" parent=\"1\"/><mxCell id=\"e\" edge=\"1\" parent=\"1\" source=\"a\" target=\"a\"/>"
    );
    let page = page_of(&cells);
    let items: Vec<&str> = page.cells.iter().map(|c| c.item_id.as_str()).collect();
    assert_eq!(items, ["1", "a", "cell-2", "cell-3-1", "cell-3", "cell-5", "cell-6", "e"]);
    assert_eq!((page.repairs.missing_ids, page.repairs.duplicate_ids), (1, 1));
    assert!(page.cells.iter().all(|c| is_safe_id(&c.item_id)));
    assert_eq!(page.cells[7].source_cell, Some(1), "the first cell with an id is the one that is referred to");
    assert_eq!(page.cells[5].id, "x\ny", "the id of the file is kept as it is");
    assert_eq!(page_of(&cells), page, "the same file gives the same ids");
}

// spec: DIO-033
#[test]
fn dio_033_the_rules_of_a_safe_id_and_the_generated_ids() {
    assert!(is_safe_id("a") && is_safe_id(&"a".repeat(256)) && is_safe_id(&"\u{e9}".repeat(128)));
    assert!(!is_safe_id("") && !is_safe_id(&"a".repeat(257)) && !is_safe_id("a\tb") && !is_safe_id("a\u{7f}"));
    assert_eq!(assign_item_ids(&["a", "a", "", "page-2"], "page"), ["a", "page-1", "page-2-1", "page-2"]);
}

// spec: DIO-037
#[test]
fn dio_037_pages_get_safe_ids_and_names() {
    let text = "<mxfile><diagram id=\"p\" name=\"A\"><mxGraphModel/></diagram><diagram id=\"p\"><mxGraphModel/></diagram><diagram name=\"C&#9;&#10;x\"/></mxfile>";
    let diagram = Diagram::read(text.as_bytes(), &small()).unwrap();
    let ids: Vec<&str> = diagram.pages.iter().map(|p| p.item_id.as_str()).collect();
    assert_eq!(ids, ["p", "page-1", "page-2"]);
    let names: Vec<&str> = diagram.pages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["A", "Page-2", "Cx"]);
    assert_eq!(diagram.pages[1].id.as_deref(), Some("p"));
    assert_eq!(diagram.pages[2].cells.len(), 0, "a page with no content is an empty page");
    assert!(!diagram.pages[2].repairs.no_root);
}

// spec: DIO-034
#[test]
fn dio_034_a_parent_that_is_missing_or_unknown_moves_the_cell_to_the_first_layer() {
    let page = page_of("<mxCell id=\"u\" vertex=\"1\" parent=\"nowhere\"/><mxCell id=\"m\" vertex=\"1\"/>");
    for id in ["u", "m"] {
        let c = &page.cells[position(&page, id)];
        assert_eq!((c.parent, c.layer), (Some(0), 0), "{id}");
    }
    assert_eq!((page.repairs.unknown_parents, page.repairs.missing_parents), (1, 1));
}

// spec: DIO-034
#[test]
fn dio_034_parents_that_loop_are_cut_and_the_walk_ends() {
    let page = page_of("<mxCell id=\"A\" vertex=\"1\" parent=\"B\"/><mxCell id=\"B\" vertex=\"1\" parent=\"A\"/><mxCell id=\"S\" vertex=\"1\" parent=\"S\"/>");
    let (a, b, s) = (position(&page, "A"), position(&page, "B"), position(&page, "S"));
    assert_eq!((page.cells[a].parent, page.cells[b].parent, page.cells[s].parent), (Some(0), Some(a), Some(0)));
    assert!(page.cells.iter().all(|c| c.layer == 0));
    assert_eq!(page.repairs.cut_parents, 2);
}

// spec: DIO-034
#[test]
fn dio_034_a_chain_of_parents_deeper_than_the_limit_is_cut() {
    let cells: String = (1..=5).map(|i| format!("<mxCell id=\"c{i}\" vertex=\"1\" parent=\"{}\"/>", if i == 1 { "1".to_string() } else { format!("c{}", i - 1) })).collect();
    let limits = Limits { parent_depth: 3, ..small() };
    let page = read_with(&cells, &limits).unwrap();
    let parent_of = |id: &str| page.cells[position(&page, id)].parent;
    assert_eq!((parent_of("c3"), parent_of("c4"), parent_of("c5")), (Some(position(&page, "c2")), Some(0), Some(position(&page, "c4"))));
    assert_eq!(page.repairs.cut_parents, 1);
    let deep = read_with(&cells, &small()).unwrap();
    assert_eq!(deep.repairs.cut_parents, 0, "five levels are well within the standard");
}

// spec: DIO-034
#[test]
fn dio_034_a_page_without_layers_or_without_a_root_cell_still_has_its_cells() {
    let text = "<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"v\" vertex=\"1\" parent=\"0\"/></root></mxGraphModel>";
    let page = Diagram::read(text.as_bytes(), &small()).unwrap().pages.remove(0);
    assert_eq!((page.layers.clone(), page.cells[0].layer, page.cells[0].is_layer()), (vec![0], 0, true));
    let text = "<mxGraphModel><root><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"v\" vertex=\"1\" parent=\"1\"/></root></mxGraphModel>";
    let page = Diagram::read(text.as_bytes(), &small()).unwrap().pages.remove(0);
    assert!(page.repairs.no_root);
    assert_eq!((page.root_id.as_str(), page.layers.clone(), page.cells[1].parent), ("0", vec![0], Some(0)));
}

// spec: DIO-035
#[test]
fn dio_035_an_edge_end_that_names_no_cell_stays_free() {
    let page = page_of("<mxCell id=\"v\" vertex=\"1\" parent=\"1\"/><mxCell id=\"e\" edge=\"1\" parent=\"1\" source=\"nope\" target=\"v\"/>");
    let e = &page.cells[position(&page, "e")];
    assert_eq!((e.source.as_deref(), e.source_cell, e.target_cell), (Some("nope"), None, Some(1)));
    assert_eq!(page.repairs.dangling_ends, 1);
}

// spec: DIO-036
#[test]
fn dio_036_numbers_that_are_not_finite_or_not_numbers_are_read_as_zero_and_counted() {
    let cells = "<mxCell id=\"v\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"NaN\" y=\"inf\" width=\"1e400\" height=\"-Infinity\" as=\"geometry\"/></mxCell>\
        <mxCell id=\"w\" vertex=\"1\" parent=\"1\"><mxGeometry x=\" 12.5 \" y=\"1e9\" width=\"abc\" height=\"1.0000001e9\" as=\"geometry\"/></mxCell>\
        <mxCell id=\"e\" edge=\"1\" parent=\"1\"><mxGeometry relative=\"1\" as=\"geometry\"><mxPoint x=\"NaN\" y=\"1\" as=\"sourcePoint\"/><mxPoint x=\"7\" as=\"offset\"/>\
        <Array as=\"points\"><mxPoint x=\"inf\" y=\"1\"/><mxPoint x=\"5\"/><mxPoint x=\"6\" y=\"6\"/></Array></mxGeometry></mxCell>";
    let page = page_of(cells);
    let v = page.cells[position(&page, "v")].geometry.clone().unwrap();
    assert_eq!((v.x, v.y, v.width, v.height), (0.0, 0.0, 0.0, 0.0));
    let w = page.cells[position(&page, "w")].geometry.clone().unwrap();
    assert_eq!((w.x, w.y, w.width, w.height), (12.5, 1.0e9, 0.0, 0.0));
    let e = page.cells[position(&page, "e")].geometry.clone().unwrap();
    assert_eq!((e.source_point, e.offset, e.points), (None, Some(Point { x: 7.0, y: 0.0 }), vec![Point { x: 5.0, y: 0.0 }, Point { x: 6.0, y: 6.0 }]));
    assert_eq!(page.repairs.bad_numbers, 4 + 2 + 2);
    for cell in &page.cells {
        if let Some(g) = &cell.geometry {
            assert!([g.x, g.y, g.width, g.height].iter().all(|n| n.is_finite()));
        }
    }
}

// spec: DIO-036
#[test]
fn dio_036_the_waypoints_of_an_edge_are_limited() {
    let points: String = (0..5).map(|i| format!("<mxPoint x=\"{i}\" y=\"{i}\"/>")).collect();
    let cells = format!("<mxCell id=\"e\" edge=\"1\" parent=\"1\"><mxGeometry relative=\"1\" as=\"geometry\"><Array as=\"points\">{points}</Array></mxGeometry></mxCell>");
    let page = read_with(&cells, &Limits { points_per_edge: 2, ..small() }).unwrap();
    assert_eq!(page.cells[1].geometry.as_ref().unwrap().points.len(), 2);
    assert_eq!(page.repairs.cut_points, 3);
}

// spec: DIO-018
#[test]
fn dio_018_a_label_source_and_an_attribute_over_their_limits_are_cut_and_a_style_is_dropped() {
    for ch in ["a", "\u{e9}", "\u{1f600}"] {
        let page = page_of(&vertex("v", &ch.repeat(100_001)));
        let v = &page.cells[1];
        assert_eq!(v.value.chars().count(), 100_000, "{ch}");
        assert!(v.value.chars().all(|c| c.to_string() == ch));
        assert_eq!(page.repairs.cut_texts, 1);
    }
    let exact = page_of(&vertex("v", &"a".repeat(10_000)));
    assert_eq!((exact.cells[1].value.len(), exact.repairs.cut_texts), (10_000, 0));
    let wrapped = page_of(&format!("<object id=\"o\" label=\"x\" tooltip=\"{}\"><mxCell vertex=\"1\" parent=\"1\"/></object>", "t".repeat(10_001)));
    let tooltip = wrapped.cells[1].wrapper.as_ref().and_then(|w| w.tooltip.as_deref()).map(str::len);
    assert_eq!((tooltip, wrapped.repairs.cut_texts), (Some(10_000), 1), "an attribute other than a label keeps the shorter limit");
    let limits = Limits { style_chars: 50, ..small() };
    let styled = |style: &str| format!("<mxCell id=\"v\" vertex=\"1\" parent=\"1\" style=\"{style}\"/>");
    let ok = read_with(&styled(&"k=v;".repeat(12)), &limits).unwrap();
    assert_eq!((ok.cells[1].style.len(), ok.repairs.dropped_styles), (48, 0));
    let dropped = read_with(&styled(&"k=v;".repeat(13)), &limits).unwrap();
    assert_eq!((dropped.cells[1].style.as_str(), dropped.repairs.dropped_styles), ("", 1));
}

// spec: DIO-017
#[test]
fn dio_017_the_cells_of_a_page_are_limited() {
    let three = "<mxCell id=\"a\" parent=\"1\"/>".repeat(3);
    let limits = Limits { cells_per_page: 5, ..small() };
    assert_eq!(read_with(&three, &limits).unwrap().cells.len(), 4, "the root cell, the layer and three cells are five");
    let four = "<mxCell id=\"a\" parent=\"1\"/>".repeat(4);
    assert_eq!(read_with(&four, &limits), Err(Error::InPage { page: 1, cause: Box::new(Error::TooManyCells { limit: 5 }) }));
}

// spec: DIO-017
#[test]
fn dio_017_the_standard_limit_is_20000_cells_including_the_root_cell_and_the_layer() {
    let fits = "<mxCell parent=\"1\"/>".repeat(19_998);
    assert_eq!(read_with(&fits, &Limits::STANDARD).unwrap().cells.len(), 19_999);
    let over = "<mxCell parent=\"1\"/>".repeat(19_999);
    assert_eq!(read_with(&over, &Limits::STANDARD), Err(Error::InPage { page: 1, cause: Box::new(Error::TooManyCells { limit: 20_000 }) }));
}

// spec: DIO-038
#[test]
fn dio_038_what_was_repaired_is_said_in_plain_sentences_that_name_the_page() {
    let text = mxfile(&[("Plan", &model("<mxCell id=\"a\" parent=\"1\"/><mxCell id=\"a\" parent=\"zz\"/>"))]);
    let notes = Diagram::read(text.as_bytes(), &small()).unwrap().notes();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].starts_with("Page \"Plan\": 1 cells share an id"), "{notes:?}");
    assert!(notes[1].contains("name no parent that exists"), "{notes:?}");
    assert!(Repairs::default().sentences().is_empty());
    assert!(Diagram::read(TWO_PAGES.as_bytes(), &small()).unwrap().notes().is_empty());
}

// spec: DIO-002, DIO-004, DIO-036
#[test]
fn dio_002_a_compressed_file_gives_the_same_model_as_the_plain_one() {
    let plain = Diagram::read(TWO_PAGES.as_bytes(), &small()).unwrap();
    let pages: Vec<(&str, String)> = crate::container::open(TWO_PAGES.as_bytes(), &small()).unwrap().pages.into_iter().map(|p| (if p.id.as_deref() == Some("p1") { "Overview" } else { "Details" }, p.xml)).collect();
    let pairs: Vec<(&str, &str)> = pages.iter().map(|(n, x)| (*n, x.as_str())).collect();
    let packed = Diagram::read(compressed_mxfile(&pairs).as_bytes(), &small()).unwrap();
    assert_eq!(packed.pages.len(), 2);
    for (a, b) in plain.pages.iter().zip(&packed.pages) {
        assert!(!a.compressed && b.compressed);
        assert_eq!((&a.cells, &a.settings, &a.name, &a.item_id), (&b.cells, &b.settings, &b.name, &b.item_id));
    }
    assert_eq!(plain.pages[0].cells[1].value, "Caf\u{e9} & Bar");
    assert!(!plain.pages[1].settings.grid);
}

// spec: DIO-020
#[test]
fn dio_020_a_good_file_cut_at_any_place_never_panics_in_any_container() {
    let xml = FLOWCHART.to_string();
    let inner: [(&str, String); 1] = [("A", crate::container::open(xml.as_bytes(), &small()).unwrap().pages.remove(0).xml)];
    let pairs: Vec<(&str, &str)> = inner.iter().map(|(n, x)| (*n, x.as_str())).collect();
    let files: [Vec<u8>; 4] = [xml.clone().into_bytes(), compressed_mxfile(&pairs).into_bytes(), drawio_svg(&xml).into_bytes(), drawio_png(&xml)];
    let mut whole = 0;
    for bytes in &files {
        for cut in 0..=bytes.len() {
            if Diagram::read(&bytes[..cut], &small()).is_ok() {
                whole += 1;
            }
        }
    }
    assert!(whole >= 4, "the whole of each file is read: {whole}");
}

// spec: DIO-020
#[test]
fn dio_020_a_file_with_one_byte_changed_never_panics() {
    let bytes = FLOWCHART.as_bytes();
    for at in (0..bytes.len()).step_by(7) {
        for value in [0u8, b'<', b'>', b'"', b'&', 0xFF] {
            let mut changed = bytes.to_vec();
            changed[at] = value;
            let _ = Diagram::read(&changed, &small());
        }
    }
}

// spec: DIO-022
#[test]
fn dio_022_the_cells_of_all_pages_together_are_limited_while_the_pages_are_built() {
    let four = "<mxCell parent=\"1\"/>".repeat(4);
    let page = model(&four);
    let limits = Limits { cells_per_file: 12, ..small() };
    let two = mxfile(&[("A", page.as_str()), ("B", page.as_str())]);
    assert_eq!(Diagram::read(two.as_bytes(), &limits).unwrap().pages.len(), 2, "twelve cells are within the limit");
    let three = mxfile(&[("A", page.as_str()), ("B", page.as_str()), ("C", page.as_str())]);
    assert_eq!(Diagram::read(three.as_bytes(), &limits), Err(Error::InPage { page: 3, cause: Box::new(Error::TooManyCellsInFile { limit: 12 }) }));
    assert_eq!(Limits::STANDARD.cells_per_file, 200_000);
}

// spec: DIO-022
#[test]
fn dio_022_the_attributes_of_the_file_and_of_all_its_pages_are_counted_together() {
    // the file has 6 attributes of its own and every page 9: the second page is the one that passes 20
    let page = model("");
    let pages = [("A", page.as_str()), ("B", page.as_str())];
    let file = compressed_mxfile(&pages);
    let limits = Limits { attributes_per_file: 20, ..small() };
    assert_eq!(Diagram::read(file.as_bytes(), &limits), Err(Error::InPage { page: 2, cause: Box::new(Error::TooManyAttributesInFile { limit: 20 }) }));
    assert_eq!(Diagram::read(file.as_bytes(), &Limits { attributes_per_file: 24, ..small() }).unwrap().pages.len(), 2);
    assert_eq!(Limits::STANDARD.attributes_per_file, 2_000_000);
}
