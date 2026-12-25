//! The registry of the file formats of the installed add-ons (EXT-340, EXT-341, EXT-343, EXT-365). The add-ons are the fixture of `extension::app::testkit` and the made-up format `.boxes`
//! of the test kit; no add-on of Shale is named.

use super::formats::{Disabled, Format, Formats, Unavailable};
use super::testkit::{format_of, ADDON};
use crate::extension::app::testkit::{strings, with_manifest};
use std::path::Path;

const FORMAT: &str =
    "\n[[file_formats]]\nid = \"boxes\"\nname = \"Boxes\"\nkind = \"diagram\"\nsuffixes = [\".boxes\", \".boxes.png\"]\nread_only_suffixes = [\".boxes.png\"]\nlimits = { max_bytes = 1048576, max_pages = 10, max_items = 100 }\n";

fn key_of(formats: &Formats, name: &str) -> Option<(String, String, bool)> {
    formats.format_for(Path::new(name)).map(|m| (m.format.key(), m.suffix.to_string(), m.read_only))
}

// spec: EXT-340
#[test]
fn ext_340_the_formats_of_an_installed_add_on_are_listed_with_key_name_version_and_state() {
    let f = with_manifest("diagram-formats-340", "paper", "name = \"Paper\"", FORMAT);
    let disabled = Disabled::default();
    let on = f.app.file_formats(&strings(&["paper"]), &disabled);
    assert_eq!(on.all().len(), 1);
    let format = &on.all()[0];
    assert_eq!((format.key().as_str(), format.addon_name.as_str(), format.on, format.usable()), ("paper/boxes", "Paper", true, true));
    assert!(!format.version.is_empty());
    assert_eq!(Some(&format.helper), f.app.installer().helper("paper").as_ref());
    assert!(format.capabilities.network, "the manifest of the fixture says what the helper asks for, and the sandbox is made without it (EXT-359)");
    assert_eq!(key_of(&on, "Plan.Boxes"), Some(("paper/boxes".into(), ".boxes".into(), false)));
    assert_eq!(on.find("paper/boxes"), Some(format));
    assert_eq!(on.find("boxes"), None, "the key has the add-on's id");
    // an add-on that is off keeps its formats, marked off, and opens nothing
    let off = f.app.file_formats(&[], &disabled);
    assert!(!off.all()[0].on && key_of(&off, "Plan.boxes").is_none());
    assert_eq!(off.unavailable_for(Path::new("Plan.boxes")), Some(Unavailable::Off { addon: "paper".into(), addon_name: "Paper".into() }));
    // a helper that lacked the feature stays disabled when the list is made again, for the version it was asked at
    let version = format.version.clone();
    disabled.set("paper", &version, "no `diagrams`".to_string());
    let again = f.app.file_formats(&strings(&["paper"]), &disabled);
    assert_eq!(again.all()[0].disabled.as_deref(), Some("no `diagrams`"));
    // ... and an add-on that is updated is asked again by itself: the entry of the old version does not count for the new one
    let other = Disabled::default();
    other.set("paper", "0.0.0-older", "no `diagrams`".to_string());
    assert!(f.app.file_formats(&strings(&["paper"]), &other).all()[0].usable());
    assert_eq!(disabled.get("paper", "0.0.0-older"), None);
}

// spec: EXT-340, EXT-342
#[test]
fn ext_340_an_add_on_with_a_format_that_is_not_valid_has_none_and_one_without_the_table_has_none() {
    let bad = with_manifest("diagram-formats-340-bad", "paper", "", &FORMAT.replace("max_pages = 10", "max_pages = 201"));
    assert!(bad.app.file_formats(&strings(&["paper"]), &Disabled::default()).all().is_empty(), "a limit above its ceiling");
    let owned = with_manifest("diagram-formats-340-owned", "paper", "", &FORMAT.replace("\".boxes\"", "\".md\""));
    assert!(owned.app.file_formats(&strings(&["paper"]), &Disabled::default()).all().is_empty(), "a suffix Shale opens itself");
    let none = with_manifest("diagram-formats-340-none", "paper", "", "");
    assert!(none.app.file_formats(&strings(&["paper"]), &Disabled::default()).all().is_empty());
}

// spec: EXT-341
#[test]
fn ext_341_the_longest_suffix_wins_the_case_is_ignored_and_a_bare_suffix_is_no_file() {
    let alpha = format_of("alpha", "boxes", &[".boxes", ".boxes.png"], &[".boxes.png"]);
    let formats = Formats::from_formats(vec![alpha]);
    assert_eq!(key_of(&formats, "notes/Plan.BOXES.PNG"), Some(("alpha/boxes".into(), ".boxes.png".into(), true)), "the longer suffix, and it opens read-only");
    assert_eq!(key_of(&formats, "Plan.boxes"), Some(("alpha/boxes".into(), ".boxes".into(), false)));
    assert_eq!(key_of(&formats, "Plan.Boxes"), Some(("alpha/boxes".into(), ".boxes".into(), false)));
    for none in [".boxes", "boxes", "Plan.boxes.bak", "Plan.png", "Plan.boxes.png.txt", ""] {
        assert_eq!(key_of(&formats, none), None, "{none:?}");
    }
    // another add-on claims the longer suffix of the same family: it wins for its own files only
    let beta = format_of("beta", "pictures", &[".boxes.png"], &[]);
    let two = Formats::from_formats(vec![format_of("alpha", "boxes", &[".boxes"], &[]), beta]);
    assert_eq!(key_of(&two, "a.boxes.png").map(|k| k.0), Some("beta/pictures".into()));
    assert_eq!(key_of(&two, "a.boxes").map(|k| k.0), Some("alpha/boxes".into()));
    assert!(two.refusals().is_empty(), "two different suffixes are no clash");
}

// spec: EXT-341
#[test]
fn ext_341_a_suffix_two_add_ons_claim_stays_with_the_first_and_the_second_is_refused_naming_both() {
    let alpha = format_of("alpha", "boxes", &[".boxes"], &[]);
    let beta = format_of("beta", "more", &[".boxes", ".beta"], &[]);
    let formats = Formats::from_formats(vec![alpha.clone(), beta.clone()]);
    assert_eq!(key_of(&formats, "a.boxes").map(|k| k.0), Some("alpha/boxes".into()));
    assert_eq!(key_of(&formats, "a.beta").map(|k| k.0), Some("beta/more".into()), "the refused format keeps its other suffixes");
    let refusal = &formats.refusals()[0];
    for named in [".boxes", "Add-on alpha", "alpha/boxes", "Add-on beta", "beta/more", "refused"] {
        assert!(refusal.contains(named), "{named}: {refusal}");
    }
    assert_eq!(formats.refusals().len(), 1);
    // the order of the list is the order of the claims: the other way round, the other add-on keeps it
    let other_way = Formats::from_formats(vec![beta.clone(), alpha.clone()]);
    assert_eq!(key_of(&other_way, "a.boxes").map(|k| k.0), Some("beta/more".into()));
    assert!(other_way.refusals()[0].contains("the claim of Add-on alpha is refused"), "{}", other_way.refusals()[0]);
    // only formats that can be used claim: while the first add-on is off the second has the suffix and nobody is refused
    let mut off = alpha;
    off.on = false;
    let second = Formats::from_formats(vec![off, beta]);
    assert_eq!(key_of(&second, "a.boxes").map(|k| k.0), Some("beta/more".into()));
    assert!(second.refusals().is_empty());
}

// spec: EXT-365
#[test]
fn ext_365_a_path_no_format_opens_says_why_without_naming_an_add_on_in_the_code() {
    let mut off = format_of("alpha", "boxes", &[".boxes"], &[]);
    off.on = false;
    let mut lacking = format_of("beta", "more", &[".more"], &[]);
    lacking.disabled = Some("Add-on beta does not speak the feature `diagrams`".to_string());
    let clash_first = format_of("gamma", "one", &[".clash"], &[]);
    let clash_second = format_of("delta", "two", &[".clash"], &[]);
    let formats = Formats::from_formats(vec![off, lacking, clash_first, clash_second]);
    let why = |name: &str| formats.unavailable_for(Path::new(name));
    assert_eq!(why("a.boxes"), Some(Unavailable::Off { addon: "alpha".into(), addon_name: "Add-on alpha".into() }), "installed and switched off: the note says enable");
    match why("a.more") {
        Some(Unavailable::Disabled { addon, why, .. }) => assert_eq!((addon.as_str(), why.contains("`diagrams`")), ("beta", true)),
        other => panic!("{other:?}"),
    }
    assert!(formats.format_for(Path::new("a.clash")).is_some() && why("a.clash").is_none(), "a suffix that is opened needs no note");
    assert_eq!(why("a.far"), None, "the catalogue has no suffix information: a file nobody claims has no note");
    assert_eq!(why("a.unknown"), None);
}

// spec: EXT-343
#[test]
fn ext_343_a_format_whose_helper_lacks_the_feature_opens_nothing_and_the_note_names_the_feature() {
    let mut lacking: Format = format_of(ADDON, "boxes", &[".boxes"], &[]);
    lacking.disabled = Some("it needs `diagrams`".to_string());
    assert!(!lacking.usable());
    let formats = Formats::from_formats(vec![lacking]);
    assert!(formats.format_for(Path::new("a.boxes")).is_none());
    match formats.unavailable_for(Path::new("a.boxes")) {
        Some(Unavailable::Disabled { why, .. }) => assert!(why.contains("`diagrams`")),
        other => panic!("{other:?}"),
    }
}

// spec: EXT-518
#[test]
fn ext_518_the_root_element_of_a_head_is_found_and_only_a_usable_format_that_names_it_is_offered() {
    for (head, root) in [
        ("<boxes/>", Some("boxes")),
        ("\u{feff}<?xml version=\"1.0\"?>\n<!-- <other> -->\n<!DOCTYPE boxes>\n <boxes a=\"1\">", Some("boxes")),
        ("<boxesmore/>", Some("boxesmore")),
        ("<boxes", None),
        ("<!DOCTYPE x [ <!ENTITY a \"b\"> ]><boxes/>", None),
        ("<?xml version=\"1.0\"?> text <boxes/>", None),
        ("<!-- never closed <boxes/>", None),
        ("", None),
        ("< boxes/>", None),
        ("<boxes!>", None),
    ] {
        assert_eq!(super::root_element(head), root, "{head:?}");
    }
    let mut format = crate::extension::diagram::testkit::format(&[]);
    format.decl.new_suffix = Some(".boxes".into());
    format.decl.xml_roots = vec!["boxes".into()];
    let on = super::Formats::from_formats(vec![format.clone()]);
    assert!(on.for_xml_root("boxes").is_some() && on.for_xml_root("Boxes").is_none() && on.for_xml_root("other").is_none());
    format.on = false;
    assert!(super::Formats::from_formats(vec![format.clone()]).for_xml_root("boxes").is_none());
    (format.on, format.decl.new_suffix) = (true, None);
    assert!(super::Formats::from_formats(vec![format]).for_xml_root("boxes").is_none());
}
