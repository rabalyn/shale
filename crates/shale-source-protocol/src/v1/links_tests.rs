//! Tests of the manifest's `[[links]]` (EXT-238 to EXT-240): the entries as the manifest parses them and as `read_links` checks them.

use super::*;
use crate::v1::Manifest;
use serde_json::json;

const HEAD: &str = "id = \"wiki\"\nversion = \"1.0.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n";

fn manifest(tail: &str) -> Manifest {
    toml::from_str(&format!("{HEAD}{tail}")).unwrap()
}

fn raw(list: Vec<Value>) -> Links {
    read_links(&list, None)
}

// spec: EXT-238
#[test]
fn ext_238_a_manifest_with_links_in_two_places_parses_to_its_entries_with_the_defaults() {
    let m = manifest(
        "[[importers]]\nid = \"import\"\nname = \"Wiki\"\nmenu_label = \"Wiki import\"\ninput = \"folder\"\n\
         [[links]]\nplace = \"settings.import\"\nlabel = \"Wiki import…\"\nsection = \"importer.import\"\n\
         [[links]]\nplace = \"dialog.import\"\nlabel = \"Wiki import…\"\ntarget = \"section\"\nsection = \"importer.import\"\nid = \"dlg\"\n\
         [[links]]\nplace = \"view.chat\"\nlabel = \"Chat\"\n",
    );
    let links = m.read_links();
    assert!(links.refused.is_empty(), "{:?}", links.refused);
    let list: Vec<_> = links.accepted.iter().map(|l| (l.id.as_str(), l.place, l.label.as_str(), l.section())).collect();
    assert_eq!(list, [("link-1", Place::SettingsImport, "Wiki import…", Some("importer.import")), ("dlg", Place::DialogImport, "Wiki import…", Some("importer.import")), ("link-3", Place::ViewChat, "Chat", None),]);
    assert_eq!(links.accepted[2].target, LinkTarget::Page, "the page is the default target");
    // a manifest without the table has none, and one that the table was written back from reads the same
    assert!(manifest("").links.is_empty() && manifest("").read_links() == Links::default());
    let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(again.read_links(), links);
}

// spec: EXT-238
#[test]
fn ext_238_a_label_is_cut_at_60_characters_a_blank_one_refuses_the_entry_and_a_marked_up_one_stays_text() {
    let long = "é".repeat(61);
    let links = raw(vec![json!({"place": "view.chat", "label": long}), json!({"place": "view.chat", "label": " \t "}), json!({"place": "view.chat", "label": "a [[x]]\nb"})]);
    assert_eq!(links.accepted[0].label.chars().count(), 60, "cut at a character, not at a byte");
    assert_eq!(links.accepted[1].label, "a [[x]] b", "a line break is a blank; the host makes the brackets inert when it draws");
    assert_eq!(links.refused.len(), 1);
    assert_eq!(links.refused[0].reason, "has an empty label");
}

// spec: EXT-238
#[test]
fn ext_238_an_unknown_field_is_ignored_and_no_field_leads_out_of_the_add_on() {
    let links = raw(vec![json!({"place": "view.chat", "label": "A", "addon": "other", "url": "https://example.org", "command": "rm", "icon": "x"})]);
    assert_eq!(links.accepted.len(), 1);
    assert_eq!(links.accepted[0].target, LinkTarget::Page);
    assert_eq!(links.accepted[0], LinkDecl { id: "link-1".into(), place: Place::ViewChat, label: "A".into(), labels: Default::default(), target: LinkTarget::Page });
}

// spec: EXT-238
#[test]
fn ext_238_labels_pick_the_language_fall_back_to_label_and_drop_a_bad_entry_alone() {
    let long = "x".repeat(61);
    let links = raw(vec![json!({"place": "view.chat", "label": "Open", "labels": {"de": "Öffnen", "pt-BR": "Abrir", "fr": long, "DE": "x", "english": "x", "es": "", "it": 3}})]);
    let l = &links.accepted[0];
    assert!(links.refused.is_empty());
    assert_eq!(l.labels.keys().map(String::as_str).collect::<Vec<_>>(), ["de", "pt-BR"], "only the good languages are kept");
    assert_eq!(links.dropped_labels.len(), 5, "{:?}", links.dropped_labels);
    assert_eq!(l.label_for("de"), "Öffnen");
    assert_eq!(l.label_for("de-AT"), "Öffnen", "the base language");
    assert_eq!(l.label_for("pt_br"), "Abrir", "case and `_` do not matter");
    assert_eq!(l.label_for("pt"), "Open", "another region of a language only the region is given for: the label");
    assert_eq!(l.label_for("fr"), "Open", "a dropped value falls back to the label");
    assert_eq!(l.label_for("en"), "Open");
    // a labels value that is not a table drops the table, the link stays
    let links = raw(vec![json!({"place": "view.chat", "label": "Open", "labels": "de"})]);
    assert_eq!((links.accepted.len(), links.dropped_labels.len()), (1, 1));
}

// spec: EXT-238
#[test]
fn ext_238_a_section_the_manifest_does_not_give_is_refused_and_the_default_ids_are_by_order() {
    let m = manifest("[settings_schema]\ntype = \"object\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"A\"\nsection = \"settings\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"B\"\nsection = \"accounts\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"C\"\ntarget = \"section\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"D\"\ntarget = \"page\"\nsection = \"status\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"E\"\ntarget = \"elsewhere\"\n");
    assert_eq!(m.section_ids(), ["status", "settings"]);
    let links = m.read_links();
    assert_eq!(links.accepted.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["link-1"]);
    let reasons: Vec<_> = links.refused.iter().map(|r| (r.name.as_str(), r.reason.as_str())).collect();
    assert_eq!(reasons, [("B", "the page has no section \"accounts\""), ("C", "has the target \"section\" and no section"), ("D", "names a section but its target is the page"), ("E", "has a target that is not \"page\" or \"section\""),]);
    // an id is a registry-key part and unique in the package
    let links = raw(vec![json!({"place": "view.chat", "label": "A", "id": "x"}), json!({"place": "view.chat", "label": "B", "id": "x"}), json!({"place": "view.chat", "label": "C", "id": "X/y"})]);
    assert_eq!((links.accepted.len(), links.refused.len()), (1, 2));
    assert_eq!(links.refused[0].reason, "the id \"x\" is used twice");
}

// spec: EXT-239
#[test]
fn ext_239_the_places_are_the_ones_of_the_row() {
    let texts: Vec<_> = Place::ALL.iter().map(|p| p.as_str()).collect();
    assert_eq!(texts, ["settings.import", "dialog.import", "dialog.new-note", "view.chat", "settings.addons"]);
    for p in Place::ALL {
        assert_eq!(Place::parse(p.as_str()), Some(p), "the text of a place parses back");
    }
    for bad in ["Settings.Import", " settings.import", "settings.import ", "settings", "", "dialog.Import", "view.chat\n"] {
        assert_eq!(Place::parse(bad), None, "{bad:?} is not a place");
    }
}

// spec: EXT-240
#[test]
fn ext_240_an_unknown_place_an_empty_label_an_unknown_section_and_a_17th_entry_are_refused_alone() {
    let list = vec![
        json!({"place": "view.chat", "label": "Good"}),
        json!({"place": "on.the.moon", "label": "Far"}),
        json!({"place": "view.chat", "label": ""}),
        json!({"place": "view.chat", "label": "Nowhere", "section": "nope"}),
        json!({"place": 7, "label": "Typed"}),
        json!({"place": "dialog.import", "label": ["a"]}),
        json!("not a table"),
    ];
    let links = read_links(&list, Some(&["status".to_string()]));
    assert_eq!(links.accepted.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), ["Good"]);
    let names: Vec<_> = links.refused.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Far", "link 3", "Nowhere", "Typed", "link 6", "link 7"], "the label, else the id, else the number: {:?}", links.refused);
    assert_eq!(links.refused[0].reason, "the place \"on.the.moon\" is not one this Shale has");
    // the 17th entry and the 5th of one place are refused with the reason "too many", counted in order
    let many: Vec<Value> = (0..17).map(|n| json!({"place": Place::ALL[n % 4].as_str(), "label": format!("L{n}"), "id": format!("l{n}")})).collect();
    let links = raw(many);
    assert_eq!(links.accepted.len(), 16);
    assert_eq!(links.refused.iter().map(|r| (r.name.as_str(), r.reason.as_str())).collect::<Vec<_>>(), [("L16", "too many")]);
    let five: Vec<Value> = (0..5).map(|n| json!({"place": "view.chat", "label": format!("L{n}")})).collect();
    let links = raw(five);
    assert_eq!((links.accepted.len(), links.refused.len()), (MAX_LINKS_PER_PLACE, 1));
    assert_eq!(links.refused[0], LinkRefusal { name: "L4".into(), reason: "too many".into() });
    assert_eq!(MAX_LINKS_DRAWN, 8);
}

// spec: EXT-240
#[test]
fn ext_240_a_manifest_with_a_bad_links_value_still_parses() {
    let texts = ["links = 3\n".to_string() + HEAD, "links = \"x\"\n".to_string() + HEAD, "links = [1, \"a\", [2]]\n".to_string() + HEAD, HEAD.to_string() + "[links]\nplace = \"view.chat\"\n"];
    for text in texts {
        let m: Manifest = toml::from_str(&text).unwrap();
        let links = m.read_links();
        assert!(links.accepted.is_empty() && !links.refused.is_empty(), "{text:?}: {links:?}");
        assert!(crate::validate::Validate::validate(&m).is_ok(), "the manifest stays valid: {text:?}");
    }
}
