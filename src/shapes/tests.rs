use super::fit::{fitting_ports, ports_fit, shape_fits_port, Fit, KINDS};
use super::load::{self, Package, READS};
use super::model::*;
use super::parse::{self, Refusal};
use super::search::{lookup, search, Query};
use super::{Now, Shelf};
use crate::limits::*;
use std::path::Path;
use test_dir::TestDir;

const SET: &str = "format = 1\nname = \"Test set\"\nversion = \"1\"\nlicence = \"CC0\"\nsource = \"made up\"\n";

fn port(id: &str, kind: &str, dir: &str, side: &str) -> String {
    format!("[[ports]]\nid = \"{id}\"\nkind = \"{kind}\"\ndir = \"{dir}\"\nside = \"{side}\"\nlabel = \"{id}\"\n")
}

fn parse_shape(extra: &str) -> Result<parse::ShapeFile, Refusal> {
    parse::shape_file(&format!("format = 1\nname = \"N\"\n{extra}"), "s/f/x".into())
}

fn reason(extra: &str) -> String {
    parse_shape(extra).expect_err("refused").reason
}

/// A vault folder with the files `(path below .shale/shapes, text)`.
fn vault(tag: &str, files: &[(&str, &str)]) -> TestDir {
    let dir = TestDir::new(tag);
    write(&dir.join(".shale").join("shapes"), files);
    dir
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let file = name.split('/').fold(root.to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&file, text.as_bytes()).unwrap();
    }
}

fn load_vault(root: &Path) -> Catalogue {
    load::read(load::scan(root, &[]))
}

fn ids(c: &Catalogue) -> Vec<&str> {
    c.sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes).map(|s| s.id.as_str()).collect()
}

fn problem<'a>(c: &'a Catalogue, file: &str) -> &'a Problem {
    c.problems.iter().find(|p| p.file == file).unwrap_or_else(|| panic!("no problem of {file}: {:?}", c.problems))
}

// spec: SHAPE-005
#[test]
fn shape_005_a_newer_format_is_listed_as_needing_a_newer_shale_and_unknown_keys_and_kinds_are_taken() {
    let newer = parse::shape_file("format = 2\nname = \"N\"\n", "s/f/x".into()).unwrap_err();
    assert_eq!((newer.line, newer.reason.as_str()), (Some(1), "needs a newer Shale"));
    assert_eq!(parse::set_file("format = 9\n").unwrap_err().reason, "needs a newer Shale");
    assert_eq!(parse::shape_file("name = \"N\"\n", "s/f/x".into()).unwrap_err().reason, "has no format = 1");
    let read = parse_shape(&format!("future = 3\n{}", port("a", "warp", "in", "left"))).unwrap();
    assert_eq!(read.shape.ports[0].kind, "warp");
}

// spec: SHAPE-006
#[test]
fn shape_006_the_fields_of_a_shape_and_the_defaults() {
    assert_eq!(parse::shape_file("format = 1\n", "s/f/x".into()).unwrap_err().reason, "has no name");
    let s = parse_shape("status = \"old\"\n").unwrap().shape;
    assert_eq!((s.status, s.body, s.role), (Status::Unknown, Body::Box, "other"));
    let s = parse_shape("title = \"T\"\ndescription = \"D\"\nurl = \"https://example.org/x\"\nstatus = \"retired\"\nbody = \"rack-2u\"\nkeywords = [\"k\"]\nsource = \"S\"\n").unwrap().shape;
    assert_eq!((s.status, s.body, s.title.as_str(), s.url.as_deref()), (Status::Retired, Body::Rack2u, "T", Some("https://example.org/x")));
}

// spec: SHAPE-007
#[test]
fn shape_007_a_role_of_the_list_is_kept_and_another_one_is_read_as_other() {
    for role in ROLES {
        assert_eq!(parse_shape(&format!("role = \"{role}\"\n")).unwrap().shape.role, role);
    }
    assert_eq!(parse_shape("role = \"toaster\"\n").unwrap().shape.role, "other");
}

// spec: SHAPE-008
#[test]
fn shape_008_variants_slots_and_boards_are_read() {
    let s = parse_shape("source = \"S\"\nfits = \"xtp-board\"\n[[variants]]\narticle = \"60-1-01\"\nlabel = \"black\"\n[[slots]]\nid = \"slot-1\"\nlabel = \"Slot 1\"\ntakes = \"xtp-board\"\n").unwrap().shape;
    assert_eq!(s.variants, [Variant { article: "60-1-01".into(), label: Some("black".into()) }]);
    assert_eq!(s.slots, [Slot { id: "slot-1".into(), label: "Slot 1".into(), takes: "xtp-board".into() }]);
    assert_eq!(s.fits.as_deref(), Some("xtp-board"));
    assert_eq!(reason("[[variants]]\narticle = \"1\"\n"), "has an article number and no source");
    assert!(reason("[[slots]]\nid = \"a\"\n[[slots]]\nid = \"a\"\n").contains("slot"));
}

// spec: SHAPE-009
#[test]
fn shape_009_a_repeated_or_incomplete_port_refuses_the_file_and_says_the_line() {
    let twice = format!("{}{}", port("a", "hdmi", "in", "left"), port("a", "hdmi", "out", "right"));
    let r = parse_shape(&twice).unwrap_err();
    assert_eq!(r.reason, "the port id a is there twice");
    assert_eq!(r.line, Some(9), "the line of the second port");
    assert!(reason(&port("a", "hdmi", "sideways", "left")).contains("no dir"));
    assert!(reason(&port("a", "hdmi", "in", "front")).contains("no side"));
    assert!(reason("[[ports]]\nid = \"a\"\ndir = \"in\"\nside = \"left\"\n").contains("needs a kind and a label"));
    assert!(reason(&port("A B", "hdmi", "in", "left")).contains("no id"));
}

// spec: SHAPE-010
#[test]
fn shape_010_every_kind_of_the_list_is_read_and_offered_except_other() {
    assert_eq!(KINDS.len(), 23);
    for kind in KINDS {
        let s = parse_shape(&port("a", kind, "both", "left")).unwrap().shape;
        assert_eq!(s.ports[0].kind, kind);
        assert_eq!(ports_fit(&s.ports[0], &s.ports[0]).is_some(), kind != "other", "{kind}");
    }
}

// spec: SHAPE-024
#[test]
fn shape_024_control_and_direction_characters_are_removed_and_only_http_links_are_kept() {
    let s = parse_shape("title = \"a\\u202Eb\\u0007c\\u200Bd\\ne\"\n").unwrap().shape;
    assert_eq!(s.title, "abcd e");
    for bad in ["file:///etc/passwd", "javascript:alert(1)", "https://", "http:///x", "https://a b", "data:text/html,x", "ftp://x"] {
        let read = parse_shape(&format!("url = \"{bad}\"\n")).unwrap();
        assert_eq!(read.shape.url, None, "{bad}");
        assert_eq!(read.dropped.len(), 1, "{bad}: said, and the shape stays");
    }
    assert_eq!(parse_shape("url = \"HTTP://example.org\"\n").unwrap().shape.url.as_deref(), Some("HTTP://example.org"));
    for bad in ["[nan, 0.5]", "[inf, 0.5]", "[1.5, 0.5]", "[-0.1, 0.5]", "[0.5]", "[0.1, 0.2, 0.3]"] {
        assert!(reason(&format!("{}at = {bad}\n", port("a", "hdmi", "in", "left"))).contains("at of the port"), "{bad}");
    }
}

// spec: SHAPE-025
#[test]
fn shape_025_each_limit_refuses_with_its_reason() {
    let long = "x".repeat(MAX_SHAPE_LABEL + 1);
    assert!(reason(&format!("title = \"{long}\"\n")).contains("title is longer than 200"));
    let text = "x".repeat(MAX_SHAPE_TEXT + 1);
    assert!(reason(&format!("description = \"{text}\"\n")).contains("longer than 1000"));
    let ports = |n: usize| (0..n).map(|i| port(&format!("p{i}"), "hdmi", "in", "left")).collect::<String>();
    assert!(parse_shape(&ports(MAX_SHAPE_PORTS)).is_ok());
    assert!(reason(&ports(MAX_SHAPE_PORTS + 1)).contains("more than 256 entries in ports"));
    let slots = (0..=MAX_SHAPE_SLOTS).map(|i| format!("[[slots]]\nid = \"s{i}\"\n")).collect::<String>();
    assert!(reason(&slots).contains("more than 64 entries in slots"));
    let keywords = vec!["\"k\""; MAX_SHAPE_KEYWORDS + 1].join(",");
    assert!(reason(&format!("keywords = [{keywords}]\n")).contains("more than 64 entries in keywords"));
    let modes = vec!["\"hdmi\""; MAX_SHAPE_PORT_LIST + 1].join(",");
    assert!(reason(&format!("{}modes = [{modes}]\n", port("a", "hdmi", "in", "left"))).contains("modes"));
}

// spec: SHAPE-003
#[test]
fn shape_003_folders_are_the_order_and_a_family_file_titles_and_sorts() {
    let v =
        vault("shape-order", &[("a/set.toml", SET), ("a/zeta/family.toml", "title = \"First\"\norder = 1\n"), ("a/zeta/x.toml", "format = 1\nname = \"X\"\n"), ("a/beta/y.toml", "format = 1\nname = \"Y\"\n"), ("a/empty/family.toml", "")]);
    let c = load_vault(&v);
    assert_eq!(c.problems, []);
    let set = &c.sets[0];
    assert_eq!((set.id.as_str(), set.name.as_str(), set.version.as_str(), set.licence.as_str()), ("a", "Test set", "1", "CC0"));
    assert_eq!(set.families.iter().map(|f| (f.name.as_str(), f.title.as_str())).collect::<Vec<_>>(), [("zeta", "First"), ("beta", "beta")]);
    assert_eq!(ids(&c), ["a/zeta/x", "a/beta/y"]);
}

// spec: SHAPE-004
#[test]
fn shape_004_a_bad_name_is_refused_with_its_reason_and_a_former_id_finds_the_shape() {
    let v = vault(
        "shape-ids",
        &[
            ("a/set.toml", SET),
            ("a/f/new.toml", "format = 1\nname = \"N\"\naliases = [\"a/f/old\"]\n"),
            ("a/f/Bad_Name.toml", "format = 1\nname = \"B\"\n"),
            ("a/f/two.toml", "format = 1\nname = \"T\"\naliases = [\"a/f/old\"]\n"),
            ("a/loose.toml", ""),
            ("a/Fam_x/x.toml", ""),
        ],
    );
    let c = load_vault(&v);
    assert_eq!(ids(&c), ["a/f/new", "a/f/two"]);
    assert!(problem(&c, "a/f/Bad_Name.toml").reason.contains("other than a-z"));
    assert!(problem(&c, "a/loose.toml").reason.contains("family folder"));
    assert!(problem(&c, "a/Fam_x").reason.contains("other than a-z"));
    assert!(problem(&c, "a/f/two.toml").reason.contains("the former id a/f/old is also a/f/new"));
    assert_eq!(lookup(&c, &Origin::Vault, "a/f/old").map(|s| s.id.as_str()), Some("a/f/new"));
    assert_eq!(lookup(&c, &Origin::Vault, "a/f/new").map(|s| s.name.as_str()), Some("N"));
    assert!(lookup(&c, &Origin::Addon("x".into()), "a/f/new").is_none());
}

// spec: SHAPE-002
#[test]
fn shape_002_an_add_on_set_and_a_vault_set_of_the_same_name_are_both_listed_and_a_vault_set_needs_no_add_on() {
    let shipped = TestDir::new("shape-shipped");
    write(&shipped, &[("a/set.toml", SET), ("a/f/x.toml", "format = 1\nname = \"Shipped\"\n")]);
    let v = vault("shape-two", &[("a/set.toml", SET), ("a/f/x.toml", "format = 1\nname = \"Mine\"\n")]);
    let package = Package { addon: "drawings".into(), dir: Some(shipped.to_path_buf()), sets: vec![("a".into(), "Named by the add-on".into()), ("gone".into(), "Gone".into())], refused: vec!["shape set \"z\": bad".into()] };
    let c = load::read(load::scan(&v, &[package]));
    assert_eq!(c.sets.iter().map(|s| (s.origin.clone(), s.name.as_str())).collect::<Vec<_>>(), [(Origin::Addon("drawings".into()), "Named by the add-on"), (Origin::Vault, "Test set")]);
    assert_eq!(lookup(&c, &Origin::Addon("drawings".into()), "a/f/x").unwrap().name, "Shipped");
    assert_eq!(lookup(&c, &Origin::Vault, "a/f/x").unwrap().name, "Mine");
    assert!(problem(&c, "gone").reason.contains("missing"));
    assert!(problem(&c, "manifest.toml").reason.contains("bad"));
    assert_eq!(load_vault(&v).sets.len(), 1);
}

// spec: SHAPE-026
#[test]
fn shape_026_a_broken_file_is_listed_with_file_line_and_reason_and_hides_no_other() {
    let v = vault(
        "shape-broken",
        &[
            ("a/set.toml", SET),
            ("a/f/good.toml", "format = 1\nname = \"G\"\n"),
            ("a/f/bad.toml", "format = 1\nname = \"B\"\nthis is not toml\n"),
            ("a/f/family.toml", "order = \"x\"\n"),
            ("b/set.toml", "format = 1\nname = \"B\"\n"),
            ("b/f/x.toml", "format = 1\nname = \"X\"\n"),
            ("c/f/x.toml", "format = 1\nname = \"X\"\n"),
        ],
    );
    let c = load_vault(&v);
    assert_eq!(ids(&c), ["a/f/good"]);
    let bad = problem(&c, "a/f/bad.toml");
    assert_eq!((bad.line, bad.origin.clone()), (Some(3), Origin::Vault));
    assert!(bad.to_string().starts_with("vault: a/f/bad.toml, line 3: "), "{bad}");
    problem(&c, "a/f/family.toml");
    assert!(problem(&c, "b/set.toml").reason.contains("has no version"));
    assert!(problem(&c, "c/set.toml").reason.contains("missing"));
}

// spec: SHAPE-025
#[test]
fn shape_025_a_file_over_the_size_limit_is_not_read_and_the_others_stay() {
    let big = format!("format = 1\nname = \"B\"\n#{}\n", "x".repeat(MAX_SHAPE_FILE_BYTES));
    let fits = format!("format = 1\nname = \"F\"\n#{}", "x".repeat(MAX_SHAPE_FILE_BYTES - 23));
    assert_eq!(fits.len(), MAX_SHAPE_FILE_BYTES);
    let v = vault("shape-size", &[("a/set.toml", SET), ("a/f/big.toml", &big), ("a/f/fits.toml", &fits)]);
    crate::fsutil::write_atomic(&v.join(".shale").join("shapes").join("a").join("f").join("bytes.toml"), &[0xff, 0xfe]).unwrap();
    let c = load_vault(&v);
    assert_eq!(ids(&c), ["a/f/fits"]);
    assert!(problem(&c, "a/f/big.toml").reason.contains("larger than 64 KiB"));
    assert!(problem(&c, "a/f/bytes.toml").reason.contains("UTF-8"));
}

// spec: SHAPE-024
#[test]
fn shape_024_folders_are_walked_to_a_fixed_depth_and_hidden_names_are_passed_over() {
    let v = vault("shape-depth", &[("a/set.toml", SET), ("a/f/g/h/deep.toml", "format = 1\nname = \"D\"\n"), ("a/.hidden/x.toml", "nonsense"), ("a/f/.x.toml", "nonsense"), ("a/f/readme.md", "text")]);
    let c = load_vault(&v);
    assert_eq!(ids(&c), Vec::<&str>::new());
    assert_eq!(c.problems.len(), 1, "{:?}", c.problems);
    assert!(problem(&c, "a/f/g").reason.contains("this deep"));
}

// spec: SHAPE-024
#[cfg(unix)]
#[test]
fn shape_024_a_link_is_not_followed_at_any_level() {
    use std::os::unix::fs::symlink;
    let outside = TestDir::new("shape-outside");
    write(&outside, &[("set.toml", SET), ("f/x.toml", "format = 1\nname = \"Outside\"\n")]);
    let v = vault("shape-links", &[("a/set.toml", SET), ("a/f/ok.toml", "format = 1\nname = \"Ok\"\n")]);
    let shapes = v.join(".shale").join("shapes");
    symlink(&outside, shapes.join("linked-set")).unwrap();
    symlink(outside.join("f"), shapes.join("a").join("linked-family")).unwrap();
    symlink(outside.join("f").join("x.toml"), shapes.join("a").join("f").join("linked.toml")).unwrap();
    let c = load_vault(&v);
    assert_eq!(ids(&c), ["a/f/ok"]);
    for at in ["/linked-set", "a/linked-family", "a/f/linked.toml"] {
        assert!(problem(&c, at).reason.contains("link"), "{at}");
    }
    // the folder of the sets itself, and `.shale`, as links
    let linked = TestDir::new("shape-links-root");
    std::fs::create_dir_all(linked.join(".shale")).unwrap();
    symlink(&shapes, linked.join(".shale").join("shapes")).unwrap();
    let c = load_vault(&linked);
    assert_eq!(c.sets.len(), 0);
    assert!(c.problems[0].reason.contains("link"));
}

// spec: SHAPE-025
#[test]
fn shape_025_five_thousand_shapes_are_each_read_once_and_more_are_refused_and_a_look_at_unchanged_files_reads_none() {
    let v = vault("shape-many", &[("a/set.toml", SET)]);
    let family = v.join(".shale").join("shapes").join("a").join("f");
    std::fs::create_dir_all(&family).unwrap();
    for i in 0..MAX_SHAPES_PER_SET + 3 {
        crate::fsutil::create_new_scratch(&family.join(format!("s{i}.toml")), b"format = 1\nname = \"N\"\n").unwrap();
    }
    READS.with(|c| c.set(0));
    let listing = load::scan(&v, &[]);
    let stamp = listing.stamp();
    assert_eq!(READS.with(std::cell::Cell::get), 0, "a look reads no file");
    let c = load::read(listing);
    assert_eq!(c.shapes(), MAX_SHAPES_PER_SET);
    assert_eq!(READS.with(std::cell::Cell::get), MAX_SHAPES_PER_SET + 1, "each file once, and set.toml");
    assert!(problem(&c, "a/f").reason.contains("more than 5000 shapes"));
    assert_eq!(load::scan(&v, &[]).stamp(), stamp, "nothing changed");
    crate::fsutil::write_atomic(&family.join("s0.toml"), b"format = 1\nname = \"Longer\"\n").unwrap();
    assert_ne!(load::scan(&v, &[]).stamp(), stamp, "a changed file is seen");
}

fn shape(name: &str, ports: &str) -> Shape {
    parse::shape_file(&format!("format = 1\nname = \"{name}\"\n{ports}"), format!("s/f/{}", name.to_lowercase())).unwrap().shape
}

/// The fit of a port of `a` (kind, dir, extra lines) with one of `b`.
fn fit(a: (&str, &str, &str), b: (&str, &str, &str)) -> Option<Fit> {
    let one = |(kind, dir, extra): (&str, &str, &str)| shape("S", &format!("{}{extra}", port("p", kind, dir, "left"))).ports.remove(0);
    ports_fit(&one(a), &one(b))
}

// spec: SHAPE-011
#[test]
fn shape_011_ports_fit_when_they_share_a_kind_and_the_directions_allow_a_cable() {
    assert_eq!(fit(("hdmi", "out", ""), ("hdmi", "in", "")), Some(Fit::Direct));
    assert_eq!(fit(("hdmi", "both", ""), ("hdmi", "in", "")), Some(Fit::Direct));
    assert_eq!(fit(("hdmi", "out", ""), ("hdmi", "out", "")), None);
    assert_eq!(fit(("hdmi", "in", ""), ("hdmi", "in", "")), None);
    assert_eq!(fit(("hdmi", "out", ""), ("sdi", "in", "")), None);
    for kind in ["other", "warp"] {
        assert_eq!(fit((kind, "out", ""), (kind, "in", "")), None, "{kind}");
    }
}

// spec: SHAPE-030
#[test]
fn shape_030_a_port_with_modes_fits_each_of_them_and_is_one_port() {
    let output = shape("Matrix", &format!("{}modes = [\"xtp\", \"hdbaset\"]\n", port("o", "dtp", "out", "right")));
    assert_eq!(output.ports.len(), 1);
    for kind in ["dtp", "xtp", "hdbaset"] {
        let input = shape("R", &port("i", kind, "in", "left")).ports.remove(0);
        assert_eq!(shape_fits_port(&output, &input), Some(Fit::Direct), "{kind}");
    }
}

// spec: SHAPE-031
#[test]
fn shape_031_works_with_fits_with_its_note_and_not_between_two_ports_of_one_protocol() {
    let works = "protocol = \"DTP3\"\nworks_with = [{ kind = \"dtp\", note = \"up to 4K at 30 Hz\" }]\n";
    assert_eq!(fit(("dtp", "out", works), ("dtp", "in", "")), Some(Fit::DirectWithNote("up to 4K at 30 Hz".into())));
    assert_eq!(fit(("dtp", "out", works), ("dtp", "in", "protocol = \"DTP3\"\n")), Some(Fit::Direct));
    let other = "works_with = [{ kind = \"hdbaset\", note = \"video only\" }]\n";
    assert_eq!(fit(("dtp", "out", other), ("hdbaset", "in", "")), Some(Fit::DirectWithNote("video only".into())));
}

// spec: SHAPE-032
#[test]
fn shape_032_hdmi_and_dvi_fit_with_an_adapter_after_the_direct_fits() {
    assert_eq!(fit(("hdmi", "out", ""), ("dvi", "in", "")), Some(Fit::Adapter));
    assert_eq!(fit(("dvi", "out", ""), ("hdmi", "in", "")), Some(Fit::Adapter));
    let sink = shape("D", &format!("{}{}", port("dvi", "dvi", "in", "left"), port("hdmi", "hdmi", "in", "left")));
    let out = shape("P", &port("o", "hdmi", "out", "right")).ports.remove(0);
    let found: Vec<(&str, Fit)> = fitting_ports(&sink, &out).into_iter().map(|(p, f)| (p.id.as_str(), f)).collect();
    assert_eq!(found, [("hdmi", Fit::Direct), ("dvi", Fit::Adapter)]);
    assert_eq!(shape_fits_port(&sink, &out), Some(Fit::Direct));
}

// spec: SHAPE-033
#[test]
fn shape_033_network_ports_fit_any_switch_and_dante_never_meets_nav() {
    let dante = ("ethernet", "both", "protocol = \"Dante\"\n");
    let nav = ("ethernet", "both", "protocol = \"NAV\"\n");
    let switch = ("ethernet", "both", "");
    assert_eq!(fit(dante, switch), Some(Fit::Direct));
    assert_eq!(fit(nav, switch), Some(Fit::Direct));
    assert_eq!(fit(dante, nav), None);
    assert_eq!(fit(("fibre-sm", "both", "protocol = \"NAV\"\n"), ("fibre-sm", "both", "protocol = \"Dante\"\n")), None);
    assert_eq!(fit(("dtp", "out", "protocol = \"DTP2\"\n"), ("dtp", "in", "protocol = \"DTP3\"\n")), Some(Fit::Direct), "only network kinds look at the protocol");
}

// spec: SHAPE-034, SHAPE-035, SHAPE-036
#[test]
fn shape_034_dmx_goes_out_to_in_and_shape_035_and_shape_036_say_how_many_cables() {
    assert_eq!(fit(("dmx", "out", ""), ("dmx", "in", "")), Some(Fit::Direct));
    assert_eq!(fit(("dmx", "out", ""), ("dmx", "out", "")), None);
    let knx = shape("K", &format!("{}cables = \"several\"\n{}", port("bus", "knx", "both", "bottom"), port("one", "knx", "both", "bottom")));
    assert_eq!(knx.ports.iter().map(|p| p.cables).collect::<Vec<_>>(), [Cables::Several, Cables::One]);
}

// spec: SHAPE-019
#[test]
fn shape_019_every_word_starts_a_word_or_is_part_of_an_article_and_the_chips_filter() {
    let v = vault(
        "shape-search",
        &[
            ("a/set.toml", SET),
            ("a/nav/nav-d.toml", &format!("format = 1\nname = \"NAV SD 101\"\nrole = \"decoder\"\nsource = \"s\"\n[[variants]]\narticle = \"60-1525-01\"\n{}", port("n", "ethernet", "both", "bottom"))),
            ("a/plates/p.toml", &format!("format = 1\nname = \"Plate\"\nbody = \"wallplate\"\nrole = \"plate\"\nkeywords = [\"Table box\"]\n{}", port("h", "hdmi", "in", "left"))),
            ("b/set.toml", SET),
            ("b/other/z.toml", "format = 1\nname = \"Zed decoder\"\n"),
        ],
    );
    let c = load_vault(&v);
    let hits = |query: Query| search(&c, &query).iter().flat_map(|g| g.shapes.iter().map(|s| s.id.as_str())).collect::<Vec<_>>();
    let text = |t| hits(Query { text: t, ..Query::default() });
    assert_eq!(text("nav dec"), ["a/nav/nav-d"]);
    assert_eq!(text("60-1525"), ["a/nav/nav-d"]);
    assert_eq!(text("1525"), ["a/nav/nav-d"], "any part of an article number");
    assert_eq!(text("WALLPLATE hdmi"), ["a/plates/p"]);
    assert_eq!(text("box"), ["a/nav/nav-d", "a/plates/p", "b/other/z"], "the body template and a keyword");
    assert_eq!(text("late"), Vec::<&str>::new(), "not from the middle of a word");
    assert_eq!(text("nav hdmi"), Vec::<&str>::new(), "every word must match");
    assert_eq!(hits(Query { set: Some((&Origin::Vault, "b")), ..Query::default() }), ["b/other/z"]);
    assert_eq!(hits(Query { role: Some("plate"), ..Query::default() }), ["a/plates/p"]);
    assert_eq!(hits(Query { kind: Some("ethernet"), ..Query::default() }), ["a/nav/nav-d"]);
    let groups = search(&c, &Query::default());
    assert_eq!(groups.iter().map(|g| (g.set.id.as_str(), g.family.name.as_str())).collect::<Vec<_>>(), [("a", "nav"), ("a", "plates"), ("b", "other")]);
}

/// Run the shelf until the load is done; a fixed number of steps.
fn at<'a>(vault: Option<&'a Path>, enabled: &'a [String], installed: u64, focused: bool) -> Now<'a> {
    Now { vault, enabled, installed, focused }
}

fn settle(shelf: &mut Shelf, vault: &Path, enabled: &[String], packages: &[Package], busy: &crate::busy::Busy, focused: bool) -> Catalogue {
    for _ in 0..20_000 {
        shelf.tick(at(Some(vault), enabled, 0, focused), || packages.to_vec(), busy, || {});
        if let Some(c) = shelf.settled() {
            return c.clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the shapes were not loaded");
}

// spec: SHAPE-026
#[test]
fn shape_026_the_shelf_loads_off_the_thread_and_again_only_for_another_add_on_list_or_a_changed_file_at_focus() {
    let shipped = TestDir::new("shape-shelf-shipped");
    write(&shipped, &[("a/set.toml", SET), ("a/f/x.toml", "format = 1\nname = \"X\"\n")]);
    let v = vault("shape-shelf", &[("v/set.toml", SET), ("v/f/y.toml", "format = 1\nname = \"Y\"\n")]);
    let package = [Package { addon: "d".into(), dir: Some(shipped.to_path_buf()), sets: vec![("a".into(), "A".into())], refused: Vec::new() }];
    let (mut shelf, busy) = (Shelf::default(), crate::busy::Busy::default());
    let on = vec!["d".to_string()];
    let asked = std::cell::Cell::new(0);
    let packages = |list: &[Package]| {
        asked.set(asked.get() + 1);
        list.to_vec()
    };
    assert_eq!(settle(&mut shelf, &v, &on, &package, &busy, false).shapes(), 2);
    for _ in 0..50 {
        shelf.tick(at(Some(&v), &on, 0, false), || packages(&package), &busy, || {});
    }
    assert_eq!(asked.get(), 0, "a frame in which nothing changed asks no add-on");
    // a changed installed set asks the add-ons again
    shelf.tick(at(Some(&v), &on, 1, false), || packages(&package), &busy, || {});
    assert_eq!(asked.get(), 1);
    assert_eq!(settle(&mut shelf, &v, &on, &package, &busy, false).shapes(), 2);
    // switched off: the sets of the add-on are gone, the vault's stay
    assert_eq!(settle(&mut shelf, &v, &[], &[], &busy, false).shapes(), 1);
    assert_eq!(settle(&mut shelf, &v, &on, &package, &busy, false).shapes(), 2);
    // a new file is seen when the window gets the focus back, not before
    write(&v.join(".shale").join("shapes"), &[("v/f/z.toml", "format = 1\nname = \"Z\"\n")]);
    assert_eq!(settle(&mut shelf, &v, &on, &package, &busy, false).shapes(), 2);
    assert_eq!(settle(&mut shelf, &v, &on, &package, &busy, true).shapes(), 3);
    // another vault does not show the old one's sets, and no vault empties the shelf
    let other = TestDir::new("shape-shelf-other");
    assert_eq!(settle(&mut shelf, &other, &[], &[], &busy, true).shapes(), 0);
    shelf.tick(at(None, &[], 0, true), Vec::<Package>::new, &busy, || {});
    assert!(shelf.settled().is_none());
}

// spec: SHAPE-104
#[test]
fn shape_104_the_maker_its_address_and_the_notice_are_read_and_a_bad_one_refuses_the_set() {
    let set = |extra: &str| parse::set_file(&format!("{SET}{extra}"));
    let read = set("maker = \"Acme\\u0007\"\nmaker_url = \"https://example.com\"\n[notice]\nen = \"Theirs.\"\nde = \"Ihre.\"\nfr = \"  \"\n").unwrap();
    assert_eq!((read.maker.as_str(), read.maker_url.as_deref()), ("Acme", Some("https://example.com")));
    assert_eq!(read.notice.into_iter().collect::<Vec<_>>(), [("de".to_string(), "Ihre.".to_string()), ("en".to_string(), "Theirs.".to_string())]);
    let none = set("").unwrap();
    assert!(none.maker.is_empty() && none.maker_url.is_none() && none.notice.is_empty());
    for url in ["ftp://example.com", "javascript:alert(1)", "https://", "https://a b"] {
        let refused = set(&format!("maker_url = \"{url}\"\n")).unwrap_err();
        assert!(refused.reason.contains("maker_url"), "{url}: {}", refused.reason);
    }
    let long = "x".repeat(MAX_SHAPE_TEXT + 1);
    assert!(set(&format!("[notice]\nde = \"{long}\"\n")).unwrap_err().reason.contains("de is longer than"));
    assert!(set(&format!("maker = \"{long}\"\n")).unwrap_err().reason.contains("maker is longer than"));
}

// spec: SHAPE-104
#[test]
fn shape_104_a_language_without_a_notice_shows_the_english_one() {
    let both = format!("{SET}[notice]\nen = \"Theirs.\"\nde = \"Ihre.\"\n");
    let english = format!("{SET}[notice]\nen = \"Only.\"\n");
    let v = vault("shape-104-language", &[("a/set.toml", &both), ("a/f/x.toml", "format = 1\nname = \"X\"\n"), ("b/set.toml", &english), ("b/f/y.toml", "format = 1\nname = \"Y\"\n")]);
    let c = load_vault(&v);
    let notice = |id: &str, tag: &str| c.sets.iter().find(|s| s.id == id).unwrap().notice_in(tag);
    assert_eq!(notice("a", "de"), Some("Ihre."));
    assert_eq!(notice("a", "de-AT"), Some("Ihre."));
    assert_eq!(notice("a", "fr"), Some("Theirs."));
    assert_eq!(notice("b", "de"), Some("Only."));
}

// spec: SHAPE-026
#[test]
fn shape_026_no_library_is_said_only_when_a_read_settled_on_none() {
    let shipped = TestDir::new("shape-settle-shipped");
    write(&shipped, &[("a/set.toml", SET), ("a/f/x.toml", "format = 1\nname = \"X\"\n")]);
    let v = TestDir::new("shape-settle-vault");
    let package = [Package { addon: "d".into(), dir: Some(shipped.to_path_buf()), sets: vec![("a".into(), "A".into())], refused: Vec::new() }];
    let (mut shelf, busy, on) = (Shelf::default(), crate::busy::Busy::default(), vec!["d".to_string()]);
    let shapes = |shelf: &Shelf| shelf.current().map(|c| c.0.shapes());
    assert_eq!(shapes(&shelf), None, "nothing was read");
    settle(&mut shelf, &v, &[], &[], &busy, false);
    assert_eq!(shapes(&shelf), Some(0), "settled on none");
    // the add-on is on now; its read cannot start while the key of the load is taken
    let held = busy.begin(crate::busy::Key::new("shape-sets"), "test").unwrap();
    shelf.tick(at(Some(&v), &on, 0, false), || package.to_vec(), &busy, || {});
    assert_eq!(shapes(&shelf), None, "a read is due and there is no set yet");
    drop(held);
    shelf.tick(at(Some(&v), &on, 0, false), || package.to_vec(), &busy, || {});
    assert_eq!(shapes(&shelf), None, "the read runs and there is no set yet");
    settle(&mut shelf, &v, &on, &package, &busy, false);
    assert_eq!(shapes(&shelf), Some(1));
    // the sets stay in use during a new read
    let held = busy.begin(crate::busy::Key::new("shape-sets"), "test").unwrap();
    shelf.tick(at(Some(&v), &on, 1, false), || package.to_vec(), &busy, || {});
    assert_eq!(shapes(&shelf), Some(1), "a read is due");
    drop(held);
}
