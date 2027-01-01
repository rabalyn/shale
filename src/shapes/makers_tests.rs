use super::*;
use crate::shapes::label::{DeviceLabel, Label};

fn mark(folder: &str, maker: Option<&str>, url: Option<&str>) -> Mark {
    Mark { origin: Some("demo".into()), folder: folder.into(), maker: maker.map(String::from), url: url.map(String::from) }
}

fn library(folder: &str, maker: &str, url: Option<&str>) -> Library {
    let notice = BTreeMap::from([("en".to_string(), "Theirs.".to_string())]);
    Library { origin: "demo".into(), folder: folder.into(), name: folder.into(), maker: maker.into(), url: url.map(String::from), notice, source: "made up".into() }
}

fn text(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|p| match p {
            Piece::Text(t) => t.clone(),
            Piece::Address { shown, after, .. } => format!("({shown}{after}"),
        })
        .collect()
}

fn names(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|e| match &e.who {
            Who::Maker(n) => n.clone(),
            Who::Library(n) => format!("library {n}"),
        })
        .collect()
}

// spec: SHAPE-111
#[test]
fn shape_111_every_maker_stands_once_and_sorted_however_many() {
    let none = Libraries::default();
    for count in [0, 1, 2, 12, 150] {
        let one = |n: usize| mark("f", Some(&format!("Maker {n:03}")), Some(&format!("https://m{n}.example")));
        let marks: Vec<Mark> = (0..count).rev().chain(0..count).map(one).collect();
        let entries = list(&marks, &none);
        assert_eq!(entries.len(), count);
        let shown = count.min(MOST_NAMED);
        assert!(names(&entries).windows(2).all(|w| w[0] < w[1]));
        let said = text(&sentence(&entries));
        assert_eq!(said.is_empty(), count == 0);
        assert_eq!(sentence(&entries).iter().filter(|p| matches!(p, Piece::Address { url: Some(_), .. })).count(), shown);
        assert_eq!(said.contains("and 50 more"), count == 150);
        assert_eq!(said.matches("trademarks").count(), usize::from(count > 0), "the sentence about the names stands once");
    }
}

// spec: SHAPE-111
#[test]
fn shape_111_one_name_with_two_addresses_stands_twice() {
    let a = Some("https://a.example");
    let marks = [mark("f", Some("Acme"), a), mark("f", Some("Acme"), a), mark("f", Some("Acme"), Some("https://b.example")), mark("f", Some("Acme"), None)];
    let entries = list(&marks, &Libraries::default());
    assert_eq!(text(&sentence(&entries)).matches("Acme").count(), 2);
    assert_eq!(list(&marks[3..], &Libraries::default()).len(), 1, "without any address it stands once");
}

// spec: SHAPE-111
#[test]
fn shape_111_the_drawing_comes_first_and_a_library_stands_in_for_what_it_does_not_keep() {
    let installed = Libraries(vec![library("f", "Newer", Some("https://newer.example")), library("own", "", None)]);
    let kept = list(&[mark("f", Some("Older"), Some("https://older.example"))], &installed);
    assert_eq!(text(&sentence(&kept)[..2]), "This drawing contains shapes of products by: Older (older.example).");
    let old = list(&[mark("f", None, None)], &installed);
    assert_eq!(text(&sentence(&old)[..2]), "This drawing contains shapes of products by: Newer (newer.example).");
    assert!(list(&[mark("own", None, None)], &installed).is_empty(), "an installed library without a maker names nobody");
    assert_eq!(names(&list(&[mark("gone", None, None)], &installed)), ["library gone"]);
    assert!(list(&[mark("gone", Some(""), None), mark("f", Some(""), None)], &installed).is_empty(), "the drawing says nobody, whatever is installed");
    assert_eq!(names(&list(&[mark("gone", None, None), mark("f", None, None)], &installed)), ["Newer", "library gone"]);
    // the library's address only for the same maker
    assert_eq!(list(&[mark("f", Some("Newer"), None)], &installed)[0].address.as_ref().map(|a| a.shown.as_str()), Some("newer.example"));
    assert_eq!(list(&[mark("f", Some("Other"), None)], &installed)[0].address, None);
    let without_origin = Mark { origin: None, ..mark("f", None, None) };
    assert_eq!(names(&list(std::slice::from_ref(&without_origin), &installed)), ["Newer"]);
    let twice = Libraries(vec![library("f", "One", None), Library { origin: "vault".into(), ..library("f", "Two", None) }]);
    assert_eq!(names(&list(&[without_origin], &twice)), ["library f"], "which of two cannot be told");
}

// spec: SHAPE-112
#[test]
fn shape_112_only_a_plain_web_address_is_a_link_and_it_is_written_as_it_is_followed() {
    let of = |raw: &str| list(&[mark("f", Some("A"), Some(raw))], &Libraries::default()).remove(0).address;
    let linked = |shown: &str, link: &str| Some(Address { shown: shown.into(), link: Some(link.into()) });
    assert_eq!(of("https://www.acme.example"), linked("www.acme.example", "https://www.acme.example/"));
    assert_eq!(of("http://acme.example/av"), linked("http://acme.example/av", "http://acme.example/av"));
    assert_eq!(of("http://acme.example"), linked("http://acme.example", "http://acme.example/"));
    assert_eq!(of("https://acme.example:8443/x"), linked("acme.example:8443/x", "https://acme.example:8443/x"));
    assert_eq!(of("https://ac\u{0430}e.example"), linked("xn--ace-7cd.example", "https://xn--ace-7cd.example/"));
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "https://acme.example@evil.example", "https://u:p@evil.example", "not an address"] {
        assert_eq!(of(bad), Some(Address { shown: bad.into(), link: None }), "{bad}");
    }
    assert_eq!(of(""), None);
}

struct Map(std::collections::HashMap<&'static str, String>);

impl crate::shapes::label::Fields for Map {
    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
    fn list(&self, _: &str, _: usize) -> Option<Vec<&str>> {
        None
    }
}

// spec: SHAPE-111
#[test]
fn shape_111_a_broken_maker_leaves_the_label_and_names_no_maker() {
    let read = |maker: &str, url: &str| {
        let fields = Map([("device", "f/a/b"), ("set", "1"), ("maker", maker), ("maker_url", url)].into_iter().map(|(k, v)| (k, v.to_string())).collect());
        match Label::from_fields(&fields) {
            Some(Label::Device(d)) => d,
            other => panic!("no device label: {other:?}"),
        }
    };
    assert_eq!(read("Acme", "https://a.example").maker.as_deref(), Some("Acme"));
    let long = "a".repeat(10_000);
    let nobody = read("", "");
    assert_eq!((nobody.maker.as_deref(), nobody.maker_url), (Some(""), None), "the library names nobody");
    assert!(Label::Device(read("", "")).fields().iter().any(|(k, _)| *k == "maker"), "and it is written again");
    for bad in ["a\u{7}b", "a\u{202e}b", long.as_str()] {
        let label = read(bad, bad);
        assert_eq!((label.maker, label.maker_url, label.device.as_str()), (None, None, "f/a/b"), "{bad:.20}");
    }
    let written: DeviceLabel = read("Acme", "https://a.example");
    let fields = Label::Device(written).fields();
    assert!(fields.iter().any(|(k, _)| *k == "maker") && fields.iter().any(|(k, _)| *k == "maker_url"));
}

// spec: SHAPE-112, SHAPE-113
#[test]
fn shape_113_the_window_holds_the_libraries_of_those_the_line_names_and_no_other() {
    let installed = Libraries(vec![library("general", "", None), library("maker", "Acme", None)]);
    let held = |folder: &str, maker: Option<&str>| {
        let marks = [mark(folder, maker, None)];
        let (libraries, missing) = noticed(&marks, &installed);
        (libraries.keys().map(|k| k.to_string()).collect::<Vec<_>>(), names(&missing))
    };
    let nobody = (Vec::<String>::new(), Vec::<String>::new());
    assert_eq!(held("general", None), nobody, "an installed library without a maker");
    assert_eq!(held("maker", Some("")), nobody, "the drawing says nobody, though the library has a maker by now");
    assert_eq!(held("maker", None), (vec!["maker".to_string()], vec![]), "an older label");
    assert_eq!(held("gone", Some("Other")), (vec![], vec!["Other".to_string()]), "named by the drawing, library not installed");
    assert_eq!(held("gone", None), (vec![], vec!["library gone".to_string()]));
}

// spec: SHAPE-112
#[test]
fn shape_112_each_maker_of_a_missing_library_is_an_entry_with_its_address() {
    let marks = [mark("gone", Some("Bright"), Some("https://bright.example")), mark("gone", Some("Acme"), Some("https://acme.example")), mark("gone", Some("Acme"), None)];
    let libraries = Libraries::default();
    let (installed, missing) = noticed(&marks, &libraries);
    assert!(installed.is_empty());
    assert_eq!(names(&missing), ["Acme", "Bright"]);
    assert_eq!(missing[0].address.as_ref().map(|a| a.shown.as_str()), Some("acme.example"));
}

// spec: SHAPE-111
#[test]
fn shape_111_the_bound_of_names_holds_over_both_sentences() {
    let makers = (0..60).map(|n| mark("f", Some(&format!("Maker {n:03}")), Some(&format!("https://m{n}.example"))));
    let unknown = (0..60).map(|n| mark(&format!("folder-{n:03}"), None, None));
    let said = text(&sentence(&list(&makers.chain(unknown).collect::<Vec<_>>(), &Libraries::default())));
    assert_eq!((said.matches("Maker ").count(), said.matches("folder-").count()), (60, MOST_NAMED - 60), "{said}");
    assert_eq!(said.matches("and 20 more").count(), 1, "{said}");
}

// spec: SHAPE-113
#[test]
fn shape_113_marks_that_keep_maker_and_address_read_no_file() {
    let dir = test_dir::TestDir::new("makers-no-read");
    let set = dir.join(".shale").join("shapes").join("f");
    std::fs::create_dir_all(&set).unwrap();
    crate::fsutil::write_atomic(&set.join("set.toml"), b"format = 1\nname = \"S\"\nversion = \"1\"\nlicence = \"CC0\"\nsource = \"made up\"\n").unwrap();
    let lookup = Lookup::new(dir.to_path_buf(), Vec::new());
    let reads = || crate::shapes::load::READS.with(std::cell::Cell::get);
    let before = reads();
    let full = [mark("f", Some("Acme"), Some("https://acme.example")), mark("f", Some(""), None)];
    assert!(lookup.of(&full).0.is_empty() && lookup.known().is_none());
    assert_eq!(reads(), before, "no file was opened");
    // an old mark reads the file, once
    let old = [mark("f", None, None)];
    assert_eq!(lookup.of(&old).0.len(), 1);
    assert_eq!(lookup.of(&old).0.len(), 1);
    assert_eq!(reads(), before + 1);
}
