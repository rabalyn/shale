use super::*;
use crate::v1::{feature, negotiate, Hello, Manifest, ProtocolVersion};
use serde_json::json;

const TOML: &str = r#"
id = "drawio"
version = "0.1.0"

[protocol]
min = "1.0"
max = "1.1"

[[file_formats]]
id = "drawio"
name = "draw.io"
kind = "diagram"
suffixes = [".drawio", ".dio", ".drawio.svg", ".drawio.png"]
read_only_suffixes = [".drawio.png"]
new_suffix = ".drawio"
menu_label = "New draw.io diagram"
external_name = "draw.io"
limits = { max_bytes = 33554432, max_pages = 200, max_items = 20000 }
future_field = 3
"#;

fn manifest() -> Manifest {
    toml::from_str(TOML).unwrap()
}

fn format() -> FileFormatDecl {
    manifest().file_formats[0].clone()
}

/// A TOML list of strings.
fn list(items: &[&str]) -> toml::Value {
    toml::Value::Array(items.iter().map(|s| toml::Value::String((*s).to_string())).collect())
}

/// The first format of the manifest with `f` applied to its TOML table, read again: what a manifest that says something else gives.
fn changed(f: impl Fn(&mut toml::Table)) -> Result<Manifest, String> {
    let mut table: toml::Table = toml::from_str(TOML).unwrap();
    let decl = table.get_mut("file_formats").and_then(|e| e.as_array_mut()).and_then(|a| a[0].as_table_mut()).unwrap();
    f(decl);
    table.try_into::<Manifest>().map_err(|e| e.to_string())
}

fn refused(f: impl Fn(&mut toml::Table)) -> String {
    match changed(f) {
        Ok(m) => m.validate().expect_err("the manifest is invalid").to_string(),
        Err(why) => why,
    }
}

fn set(key: &'static str, value: toml::Value) -> impl Fn(&mut toml::Table) {
    move |t| drop(t.insert(key.to_string(), value.clone()))
}

/// A format whose only suffixes are `items`: no read-only suffix and no new suffix.
fn only(items: &[&str]) -> impl Fn(&mut toml::Table) {
    let value = list(items);
    move |t| {
        t.insert("suffixes".to_string(), value.clone());
        t.remove("read_only_suffixes");
        t.remove("new_suffix");
    }
}

// spec: EXT-340
#[test]
fn ext_340_a_manifest_with_a_file_format_reads_validates_and_round_trips_and_an_old_one_still_reads() {
    let m = manifest();
    assert_eq!(m.file_formats.len(), 1);
    let f = &m.file_formats[0];
    assert_eq!((f.id.as_str(), f.name.as_str(), f.kind.clone()), ("drawio", "draw.io", FileFormatKind::Diagram));
    assert_eq!(f.suffixes, [".drawio", ".dio", ".drawio.svg", ".drawio.png"]);
    assert_eq!(f.read_only_suffixes, [".drawio.png"]);
    assert_eq!((f.new_suffix.as_deref(), f.menu_label.as_deref(), f.external_name.as_deref()), (Some(".drawio"), Some("New draw.io diagram"), Some("draw.io")));
    assert_eq!(f.limits, FileFormatLimits { max_bytes: 32 << 20, max_pages: 200, max_items: 20_000 });
    m.validate().unwrap();
    check_file_formats(&m.file_formats).unwrap();
    // the JSON of the manifest round trips; the unknown field is dropped
    let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(again.file_formats, m.file_formats);
    // a manifest without the table has none, writes none, and the table is plain data under an unknown key for a reader that does not know it
    let none: Manifest = toml::from_str("id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n").unwrap();
    assert!(none.file_formats.is_empty());
    none.validate().unwrap();
    assert!(serde_json::to_value(&none).unwrap().get("file_formats").is_none());
    assert!(toml::from_str::<toml::Table>(TOML).unwrap().contains_key("file_formats"));
}

// spec: EXT-340
#[test]
fn ext_340_the_optional_fields_are_optional_and_the_read_only_list_defaults_to_empty() {
    let f = changed(|t| {
        for key in ["read_only_suffixes", "new_suffix", "menu_label", "external_name"] {
            t.remove(key);
        }
    })
    .unwrap()
    .file_formats
    .remove(0);
    assert!(f.read_only_suffixes.is_empty() && f.new_suffix.is_none() && f.menu_label.is_none() && f.external_name.is_none());
    f.validate().unwrap();
    let text = serde_json::to_string(&f).unwrap();
    assert!(!text.contains("read_only_suffixes") && !text.contains("new_suffix") && !text.contains("menu_label") && !text.contains("external_name"), "{text}");
}

// spec: EXT-342
#[test]
fn ext_342_an_unknown_kind_a_bad_id_or_name_a_missing_field_or_a_limit_out_of_range_makes_the_manifest_invalid_and_names_the_field() {
    assert!(refused(set("kind", "map".into())).contains("file_formats.kind"));
    assert!(refused(set("id", "Big One".into())).contains("file_formats.id"));
    for bad in ["", "   ", "a\nb"] {
        assert!(refused(set("name", bad.into())).contains("file_formats.name"), "{bad:?}");
    }
    assert!(refused(set("name", "x".repeat(81).into())).contains("file_formats.name"));
    assert!(refused(set("menu_label", "".into())).contains("file_formats.menu_label"));
    assert!(refused(set("menu_label", "x".repeat(81).into())).contains("file_formats.menu_label"));
    assert!(refused(set("external_name", "a\u{7}b".into())).contains("file_formats.external_name"));
    for (field, ceiling) in [("max_bytes", MAX_FORMAT_BYTES), ("max_pages", MAX_FORMAT_PAGES), ("max_items", MAX_FORMAT_ITEMS)] {
        for bad in [0, ceiling + 1] {
            let why = refused(|t| {
                let limits = t.get_mut("limits").and_then(|l| l.as_table_mut()).unwrap();
                limits.insert(field.to_string(), toml::Value::Integer(i64::try_from(bad).unwrap()));
            });
            assert!(why.contains(&format!("file_formats.limits.{field}")), "{field} {bad}: {why}");
        }
        let at_ceiling = changed(|t| drop(t.get_mut("limits").and_then(|l| l.as_table_mut()).unwrap().insert(field.to_string(), toml::Value::Integer(i64::try_from(ceiling).unwrap())))).unwrap();
        at_ceiling.validate().unwrap();
    }
    assert_eq!((MAX_FORMAT_BYTES, MAX_FORMAT_PAGES, MAX_FORMAT_ITEMS), (32 << 20, 200, 20_000), "the ceilings of EXT-360");
    for field in ["id", "name", "kind", "suffixes", "limits"] {
        let why = refused(|t| drop(t.remove(field)));
        assert!(why.contains(field), "{field}: {why}");
    }
    let why = refused(|t| drop(t.get_mut("limits").and_then(|l| l.as_table_mut()).unwrap().remove("max_items")));
    assert!(why.contains("max_items"), "{why}");
}

// spec: EXT-342
#[test]
fn ext_342_a_suffix_must_be_a_dot_and_lower_case_parts_of_letters_and_digits_of_at_most_32_characters() {
    let too_long = format!(".{}", "a".repeat(MAX_SUFFIX_LEN));
    for bad in ["drawio", ".DrawIO", ".a..b", ".", ".a.", "..a", ".draw io", ".dr\u{e4}wio", ".a-b", ".a/b", ".a\n", "", too_long.as_str()] {
        let why = refused(only(&[bad]));
        assert!(why.contains("file_formats.suffixes"), "{bad:?}: {why}");
    }
    let longest = format!(".{}", "a".repeat(MAX_SUFFIX_LEN - 1));
    assert_eq!(longest.len(), 32);
    for good in [".drawio", ".d", ".a1.b2.c3", ".7z", longest.as_str()] {
        changed(only(&[good])).unwrap().validate().unwrap_or_else(|e| panic!("{good:?}: {e}"));
    }
    assert!(refused(only(&[])).contains("file_formats.suffixes"), "a format needs a suffix");
}

// spec: EXT-342
#[test]
fn ext_342_a_format_has_at_most_eight_suffixes_and_none_twice() {
    let eight = [".s1", ".s2", ".s3", ".s4", ".s5", ".s6", ".s7", ".s8"];
    changed(only(&eight)).unwrap().validate().unwrap();
    let nine = [".s1", ".s2", ".s3", ".s4", ".s5", ".s6", ".s7", ".s8", ".s9"];
    assert!(refused(only(&nine)).contains("file_formats.suffixes"));
    let why = refused(only(&[".a", ".b", ".a"]));
    assert!(why.contains("file_formats.suffixes") && why.contains("twice"), "{why}");
}

// spec: EXT-342
#[test]
fn ext_342_read_only_suffixes_and_the_new_suffix_are_among_the_suffixes_and_a_new_file_is_not_read_only() {
    assert!(refused(set("read_only_suffixes", list(&[".other"]))).contains("file_formats.read_only_suffixes"));
    assert!(refused(set("read_only_suffixes", list(&[".drawio.png", ".drawio.png"]))).contains("twice"));
    assert!(refused(set("read_only_suffixes", list(&[".DIO"]))).contains("file_formats.read_only_suffixes"));
    assert!(refused(set("new_suffix", ".other".into())).contains("file_formats.new_suffix"));
    let why = refused(set("new_suffix", ".drawio.png".into()));
    assert!(why.contains("file_formats.new_suffix") && why.contains("read-only"), "{why}");
    changed(set("new_suffix", ".drawio.svg".into())).unwrap().validate().unwrap();
}

// spec: EXT-341, EXT-342
#[test]
fn ext_341_a_suffix_that_shale_opens_itself_is_refused_alone_and_a_longer_one_is_fine() {
    for owned in [".md", ".excalidraw", ".excalidraw.md", ".canvas", ".base", ".ics", ".svg", ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".pdf", ".mp3", ".mp4", ".txt", ".json", ".xml", ".toml"] {
        let why = refused(only(&[owned]));
        assert!(why.contains("file_formats.suffixes") && why.contains("opens itself"), "{owned}: {why}");
    }
    // one among others is refused too, and a read-only claim is a claim
    assert!(refused(only(&[".drawio", ".svg"])).contains("opens itself"));
    for fine in [".drawio.svg", ".drawio.png", ".excalidraw.svg", ".dio", ".mxfile", ".md.bak"] {
        changed(only(&[fine])).unwrap().validate().unwrap_or_else(|e| panic!("{fine}: {e}"));
    }
}

// spec: EXT-341
#[test]
fn ext_341_the_longest_suffix_of_a_name_wins_and_the_case_is_ignored() {
    let mut f = format();
    f.suffixes = vec![".a".into(), ".b.a".into(), ".c".into()];
    f.read_only_suffixes = vec![".b.a".into()];
    assert_eq!(f.suffix_of("x.b.a"), Some(".b.a"));
    assert_eq!(f.suffix_of("X.B.A"), Some(".b.a"));
    assert_eq!(f.suffix_of("x.a"), Some(".a"));
    assert_eq!(f.suffix_of("x.d"), None);
    assert_eq!(f.suffix_of(".a"), None, "a name with no stem has no suffix");
    assert!(f.is_read_only(".b.a") && !f.is_read_only(".a"));
}

// spec: EXT-342
#[test]
fn ext_342_a_format_declared_twice_a_suffix_claimed_twice_or_too_many_formats_are_refused() {
    let e = format();
    assert!(check_file_formats(&[e.clone(), e.clone()]).unwrap_err().to_string().contains("twice"));
    let other = FileFormatDecl { id: "other".into(), ..e.clone() };
    let why = check_file_formats(&[e.clone(), other]).unwrap_err();
    assert_eq!(why.field, "file_formats.suffixes", "{why}");
    let distinct = |i: usize| FileFormatDecl { id: format!("f{i}"), suffixes: vec![format!(".f{i}")], read_only_suffixes: vec![], new_suffix: None, ..e.clone() };
    let many: Vec<FileFormatDecl> = (0..=MAX_FILE_FORMATS).map(distinct).collect();
    assert!(check_file_formats(&many).is_err());
    check_file_formats(&many[..MAX_FILE_FORMATS]).unwrap();
    let mut m = manifest();
    m.file_formats.push(e);
    assert_eq!(m.validate().unwrap_err().field, "file_formats.id", "Manifest::validate checks the table");
}

// spec: EXT-343
#[test]
fn ext_343_the_diagram_methods_have_their_names_and_belong_to_the_feature_diagrams() {
    assert_eq!(DIAGRAM_METHODS, ["diagram/open", "diagram/page", "diagram/index", "diagram/close", "diagram/edit", "diagram/save"]);
    assert_eq!(feature::DIAGRAMS, "diagrams");
    assert!(!crate::methods::ALL.iter().any(|m| m.starts_with("diagram/")), "the diagram methods are listed with their point, as the engine methods are");
    assert!(!feature::V1_1.contains(&feature::DIAGRAMS) && !feature::V1_2.contains(&feature::DIAGRAMS) && !feature::V1_3.contains(&feature::DIAGRAMS), "no minor of its own");
    assert!(!DIAGRAM_METHODS.contains(&"diagram/relink"), "comes later");
}

// spec: EXT-343
#[test]
fn ext_343_the_diagram_methods_are_used_only_when_both_sides_list_the_feature() {
    let hello = |features: &[&str]| Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], features);
    let both = negotiate(&hello(&[feature::DIAGRAMS]), &hello(&[feature::DIAGRAMS, feature::ENGINES])).unwrap();
    assert!(both.has(feature::DIAGRAMS));
    assert!(!negotiate(&hello(&[feature::DIAGRAMS]), &hello(&[feature::ENGINES])).unwrap().has(feature::DIAGRAMS), "a helper without the feature has no formats");
    assert!(!negotiate(&hello(&[]), &hello(&[feature::DIAGRAMS])).unwrap().has(feature::DIAGRAMS), "nor a host without it");
}

fn open() -> DiagramOpen {
    DiagramOpen { session: "s1".into(), format: "drawio".into(), in_dir: "/spool/in".into(), file: "a.drawio".into(), out_dir: "/spool/out".into(), editing: false, new: false }
}

// spec: EXT-343, EXT-344
#[test]
fn ext_343_the_params_have_the_json_shape_of_the_spec_and_unknown_fields_are_ignored() {
    assert_eq!(serde_json::to_string(&open()).unwrap(), r#"{"session":"s1","format":"drawio","in_dir":"/spool/in","file":"a.drawio","out_dir":"/spool/out"}"#);
    assert_eq!(serde_json::to_string(&DiagramPage { session: "s1".into(), page: "p1".into() }).unwrap(), r#"{"session":"s1","page":"p1"}"#);
    assert_eq!(serde_json::to_string(&DiagramPageFile { file: "p1.json".into(), bytes: 120, notes: Vec::new() }).unwrap(), r#"{"file":"p1.json","bytes":120}"#);
    let index = DiagramIndex { format: "drawio".into(), in_dir: "/spool/in".into(), files: vec!["a.drawio".into(), "b.dio".into()] };
    assert_eq!(serde_json::to_string(&index).unwrap(), r#"{"format":"drawio","in_dir":"/spool/in","files":["a.drawio","b.dio"]}"#);
    assert_eq!(serde_json::to_string(&DiagramClose { session: "s1".into() }).unwrap(), r#"{"session":"s1"}"#);
    // a field of a later minor is ignored (EXT-006), also the `new` of the editing
    let later = json!({"session": "s1", "format": "drawio", "in_dir": "/i", "file": "a.drawio", "out_dir": "/o", "new": true, "future": [1]});
    let read: DiagramOpen = serde_json::from_value(later).unwrap();
    assert_eq!(read.file, "a.drawio");
    assert!(serde_json::from_value::<DiagramPage>(json!({"session": "s1", "page": "p", "x": 1})).is_ok());
    assert!(serde_json::from_value::<DiagramOpen>(json!({"session": "s1"})).is_err(), "a missing field is an error");
}

// spec: EXT-343
#[test]
fn ext_343_params_that_make_no_sense_are_refused_and_name_the_field() {
    open().validate().unwrap();
    let bad = |f: &dyn Fn(&mut DiagramOpen)| {
        let mut o = open();
        f(&mut o);
        o.validate().expect_err("refused").field
    };
    assert_eq!(bad(&|o| o.session = String::new()), "diagram.session");
    assert_eq!(bad(&|o| o.session = "a\nb".into()), "diagram.session");
    assert_eq!(bad(&|o| o.format = "Draw IO".into()), "diagram.format");
    for file in ["", "../a.drawio", "d/a.drawio", "d\\a.drawio", "C:a.drawio", "..", "a\nb"] {
        assert_eq!(bad(&|o| o.file = file.to_string()), "diagram.file", "{file:?}");
    }
    assert_eq!(bad(&|o| o.in_dir = String::new()), "diagram.in_dir");
    assert_eq!(bad(&|o| o.out_dir = "a\u{0}b".into()), "diagram.out_dir");
    assert_eq!(bad(&|o| o.out_dir = "x".repeat(MAX_ID * 4 + 1)), "diagram.out_dir");
    assert_eq!(DiagramPage { session: "s".into(), page: String::new() }.validate().unwrap_err().field, "diagram.page");
    assert_eq!(DiagramClose { session: String::new() }.validate().unwrap_err().field, "diagram.session");
    let page_file = |file: &str, bytes: u64| DiagramPageFile { file: file.into(), bytes, notes: Vec::new() }.validate().map_err(|e| e.field);
    assert_eq!(page_file("p1.json", MAX_DISPLAY_LIST_BYTES), Ok(()));
    assert_eq!(page_file("p1.json", MAX_DISPLAY_LIST_BYTES + 1), Err("page.bytes".to_string()));
    assert_eq!(page_file("../p1.json", 1), Err("page.file".to_string()));
    // the notes of a page are bounded like the notes of an open (EXT-345)
    let with_notes = |notes: Vec<String>| DiagramPageFile { file: "p1.json".into(), bytes: 1, notes }.validate().map_err(|e| e.field);
    assert_eq!(with_notes(vec!["a shape is a box".into(); MAX_OPEN_NOTES]), Ok(()));
    assert_eq!(with_notes(vec!["x".into(); MAX_OPEN_NOTES + 1]), Err("page.notes".to_string()));
    assert_eq!(with_notes(vec!["x".repeat(MAX_OPEN_TEXT + 1)]), Err("page.notes".to_string()));
    assert_eq!(with_notes(vec!["bell\u{7}".into()]), Err("page.notes".to_string()));
    let json = serde_json::to_string(&DiagramPageFile { file: "p1.json".into(), bytes: 1, notes: vec!["n".into()] }).unwrap();
    assert_eq!(json, r#"{"file":"p1.json","bytes":1,"notes":["n"]}"#);
    assert_eq!(serde_json::from_str::<DiagramPageFile>(r#"{"file":"p1.json","bytes":1}"#).unwrap().notes, Vec::<String>::new(), "an answer without notes reads");
    let index = |files: Vec<String>| DiagramIndex { format: "drawio".into(), in_dir: "/i".into(), files }.validate().map_err(|e| e.field);
    assert_eq!(index(vec!["a.drawio".into(); MAX_INDEX_FILES]), Ok(()));
    assert_eq!(index(vec!["a.drawio".into(); MAX_INDEX_FILES + 1]), Err("index.files".to_string()));
    assert_eq!(index(vec!["x/a.drawio".into()]), Err("index.files".to_string()));
}

fn opened() -> DiagramOpened {
    DiagramOpened { pages: vec![DiagramPageInfo { id: "p1".into(), name: "Page-1".into() }, DiagramPageInfo { id: "p2".into(), name: "Second".into() }], read_only: None, notes: vec![], revision: 3 }
}

// spec: EXT-344
#[test]
fn ext_344_the_answer_of_open_has_the_json_shape_of_the_spec() {
    assert_eq!(serde_json::to_string(&opened()).unwrap(), r#"{"pages":[{"id":"p1","name":"Page-1"},{"id":"p2","name":"Second"}],"revision":3}"#);
    let full = DiagramOpened { read_only: Some("a picture with the diagram inside".into()), notes: vec!["one shape is shown as a placeholder".into()], ..opened() };
    assert_eq!(serde_json::to_string(&full).unwrap(), r#"{"pages":[{"id":"p1","name":"Page-1"},{"id":"p2","name":"Second"}],"read_only":"a picture with the diagram inside","notes":["one shape is shown as a placeholder"],"revision":3}"#);
    let read: DiagramOpened = serde_json::from_str(&serde_json::to_string(&full).unwrap()).unwrap();
    assert_eq!(read, full);
    // read_only may be null, notes and revision may be left out, unknown fields are ignored
    let sparse: DiagramOpened = serde_json::from_value(json!({"pages": [{"id": "p", "name": "P", "hidden": true}], "read_only": null, "later": 1})).unwrap();
    assert_eq!((sparse.read_only, sparse.notes, sparse.revision), (None, vec![], 0));
}

// spec: EXT-344
#[test]
fn ext_344_an_answer_with_no_page_a_page_twice_a_bad_text_or_too_much_is_refused() {
    opened().validate().unwrap();
    let bad = |f: &dyn Fn(&mut DiagramOpened)| {
        let mut o = opened();
        f(&mut o);
        o.validate().expect_err("refused").field
    };
    assert_eq!(bad(&|o| o.pages.clear()), "opened.pages");
    assert_eq!(bad(&|o| o.pages[1].id = "p1".into()), "opened.pages.id");
    assert_eq!(bad(&|o| o.pages[0].id = String::new()), "opened.pages.id");
    assert_eq!(bad(&|o| o.pages[0].name = "x".repeat(MAX_NAME_CHARS + 1)), "opened.pages.name");
    assert_eq!(bad(&|o| o.pages[0].name = "a\nb".into()), "opened.pages.name");
    assert_eq!(bad(&|o| o.read_only = Some("x".repeat(MAX_OPEN_TEXT + 1))), "opened.read_only");
    assert_eq!(bad(&|o| o.notes = vec!["n".into(); MAX_OPEN_NOTES + 1]), "opened.notes");
    assert_eq!(bad(&|o| o.notes = vec!["a\u{7}".into()]), "opened.notes");
    let many = |n: usize| DiagramOpened { pages: (0..n).map(|i| DiagramPageInfo { id: format!("p{i}"), name: "P".into() }).collect(), ..opened() };
    many(MAX_FORMAT_PAGES as usize).validate().unwrap();
    assert_eq!(many(MAX_FORMAT_PAGES as usize + 1).validate().unwrap_err().field, "opened.pages");
}

// spec: EXT-344
#[test]
fn ext_344_a_file_of_a_read_only_suffix_always_answers_a_reason_and_the_pages_fit_the_format() {
    let f = format();
    opened().validate_for(&f, "a.drawio").unwrap();
    assert_eq!(opened().validate_for(&f, "a.drawio.png").unwrap_err().field, "opened.read_only");
    assert_eq!(opened().validate_for(&f, "A.DRAWIO.PNG").unwrap_err().field, "opened.read_only", "the case is ignored");
    DiagramOpened { read_only: Some("a picture".into()), ..opened() }.validate_for(&f, "a.drawio.png").unwrap();
    let small = FileFormatDecl { limits: FileFormatLimits { max_pages: 1, ..f.limits }, ..f };
    assert_eq!(opened().validate_for(&small, "a.drawio").unwrap_err().field, "opened.pages");
}

// spec: EXT-363
#[test]
fn ext_363_the_answer_of_index_has_its_json_shape_and_names_only_the_files_asked_for() {
    let answer = DiagramIndexed {
        files: vec![
            IndexedFile { file: "a.drawio".into(), pages: vec![IndexedPage { id: "p1".into(), name: "P".into(), texts: vec!["Hello".into()], links: vec!["Other note".into()] }], error: None },
            IndexedFile { file: "b.drawio".into(), pages: vec![], error: Some("not a diagram".into()) },
        ],
    };
    let text = serde_json::to_string(&answer).unwrap();
    assert_eq!(text, r#"{"files":[{"file":"a.drawio","pages":[{"id":"p1","name":"P","texts":["Hello"],"links":["Other note"]}]},{"file":"b.drawio","pages":[],"error":"not a diagram"}]}"#);
    assert_eq!(serde_json::from_str::<DiagramIndexed>(&text).unwrap(), answer);
    let asked = DiagramIndex { format: "drawio".into(), in_dir: "/i".into(), files: vec!["a.drawio".into(), "b.drawio".into()] };
    answer.validate_for(&asked).unwrap();
    let only_a = DiagramIndex { files: vec!["a.drawio".into()], ..asked.clone() };
    assert_eq!(answer.validate_for(&only_a).unwrap_err().field, "indexed.files.file");
    let twice = DiagramIndexed { files: vec![answer.files[0].clone(), answer.files[0].clone()] };
    assert!(twice.validate_for(&asked).unwrap_err().reason.contains("twice"));
    let both = |f: &dyn Fn(&mut IndexedFile)| {
        let mut a = answer.clone();
        f(&mut a.files[0]);
        a.validate().expect_err("refused").field
    };
    assert_eq!(both(&|f| f.error = Some("x".into())), "indexed.files.pages", "a file with an error has no pages");
    assert_eq!(both(&|f| f.pages[0].texts = vec!["t".into(); MAX_DISPLAY_ITEMS + 1]), "indexed.pages.texts");
    assert_eq!(both(&|f| f.pages[0].texts = vec!["x".repeat(MAX_TEXT_CHARS + 1)]), "indexed.pages.texts");
    assert_eq!(both(&|f| f.pages[0].links = vec!["x".repeat(MAX_LINK_CHARS + 1)]), "indexed.pages.links");
    assert_eq!(both(&|f| f.pages[0].links = vec!["a\nb".into()]), "indexed.pages.links");
    assert_eq!(both(&|f| f.file = "../a".into()), "indexed.files.file");
    assert_eq!(both(&|f| f.pages[0].id = String::new()), "indexed.pages.id");
    let line_breaks = DiagramIndexed { files: vec![IndexedFile { file: "a".into(), pages: vec![IndexedPage { id: "p".into(), name: "P".into(), texts: vec!["two\nlines\tand a tab".into()], links: vec![] }], error: None }] };
    line_breaks.validate().unwrap();
    assert!(serde_json::from_value::<DiagramIndexed>(json!({"files": [{"file": "a", "extra": 1}], "more": 2})).is_ok(), "unknown fields are ignored");
}

// spec: EXT-518
#[test]
fn ext_518_the_xml_roots_of_a_format_are_optional_names_of_elements() {
    let of = |items: &[&str]| changed(set("xml_roots", list(items))).map(|m| (m.validate().is_ok(), m.file_formats[0].xml_roots.len()));
    assert_eq!(of(&["mxfile", "mxGraphModel", "a:b-c_d.e"]), Ok((true, 3)));
    assert!(format().xml_roots.is_empty());
    for bad in [&[""][..], &["a b"], &["<a>"], &[&"a".repeat(33)], &["a"; 9]] {
        assert!(refused(set("xml_roots", list(bad))).contains("xml_roots"), "{bad:?}");
    }
}
