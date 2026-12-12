//! Tests of the links the host reads per place (EXT-238 to EXT-242): the places of the spec, the order, the states, the labels per language and the refused entries.
//! The add-ons are the fixture of `extension::app::testkit`: `paper` is downloaded (its manifest has what a test adds), `zammad` ships (no manifest).

use super::{drawn, LinkState, PlacedLink};
use crate::extension::app::testkit::with_manifest;
use shale_source_protocol::{read_links, LinkDecl, Place, MAX_LINKS_DRAWN};

fn on(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

/// The checked links of raw entries, as an index entry would give them.
fn decls(raw: &[serde_json::Value]) -> Vec<LinkDecl> {
    read_links(raw, None).accepted
}

const TWO_PLACES: &str = "\n[[links]]\nplace = \"settings.import\"\nlabel = \"Wiki import\"\nlabels = { de = \"Wiki-Import\" }\nsection = \"status\"\n[[links]]\nplace = \"dialog.import\"\nlabel = \"A [[x]]\"\n";

// spec: EXT-239
#[test]
fn ext_239_the_places_are_the_ones_of_the_row() {
    let spec = include_str!("../../../docs/spec/addon-api.md");
    let row = spec.lines().find(|l| l.starts_with("| EXT-239 |")).expect("the row is in the spec");
    for place in Place::ALL {
        assert!(row.contains(&format!("**`{}`**", place.as_str())), "{} is in the row", place.as_str());
    }
    assert_eq!(row.matches("**`").count(), Place::ALL.len(), "the row lists no place the code does not have");
}

// spec: EXT-238
#[test]
fn ext_238_the_links_of_a_place_have_the_label_of_the_language_and_the_state_of_the_add_on() {
    let f = with_manifest("links-238", "paper", "name = \"Aardvark\"", TWO_PLACES);
    let at = |place: Place, enabled: &[&str], lang: &str| f.app.links_at(place, &on(enabled), lang);
    let en = at(Place::SettingsImport, &["paper"], "en");
    assert_eq!(en, vec![PlacedLink { addon: "paper".into(), addon_name: "Aardvark".into(), id: "link-1".into(), label: "Wiki import".into(), section: Some("status".into()), state: LinkState::On }]);
    assert_eq!(en[0].key(), "paper/link-1");
    assert_eq!(at(Place::SettingsImport, &["paper"], "de")[0].label, "Wiki-Import");
    assert_eq!(at(Place::SettingsImport, &["paper"], "fr")[0].label, "Wiki import", "a language the add-on gives no label for falls back to `label`");
    assert_eq!(at(Place::SettingsImport, &[], "en")[0].state, LinkState::Off, "an installed add-on that is switched off still has its link");
    assert!(at(Place::ViewChat, &["paper"], "en").is_empty(), "no link at a place the manifest did not name");
    // the label is untrusted: the link syntax of a label stays text (EXT-116) and a page link has no section
    let dialog = at(Place::DialogImport, &["paper"], "en");
    assert_eq!((dialog[0].label.as_str(), dialog[0].section.clone()), ("A \\[[x]]", None));
}

// spec: EXT-241
#[test]
fn ext_241_two_add_ons_give_the_order_by_name_then_by_manifest_and_an_installed_add_on_hides_its_index_entry() {
    let mut f = with_manifest("links-241", "paper", "name = \"zeta\"", &format!("{TWO_PLACES}[[links]]\nplace = \"settings.import\"\nlabel = \"Second\"\n"));
    let one = |label: &str| decls(&[serde_json::json!({"place": "settings.import", "label": label})]);
    f.app.offer_with_links("beta", "Beta", [one("B1"), one("B2")].concat());
    f.app.offer_with_links("alpha", "alpha", one("A"));
    f.app.offer_with_links("paper", "Paper again", one("Not shown"));
    f.app.offer_with_links("gamma", "Gamma", decls(&[serde_json::json!({"place": "view.chat", "label": "Elsewhere"})]));
    let list = f.app.links_at(Place::SettingsImport, &on(&["paper"]), "en");
    let seen: Vec<(&str, &str, LinkState)> = list.iter().map(|l| (l.addon_name.as_str(), l.label.as_str(), l.state)).collect();
    assert_eq!(
        seen,
        [("alpha", "A", LinkState::NotInstalled), ("Beta", "B1", LinkState::NotInstalled), ("Beta", "B2", LinkState::NotInstalled), ("zeta", "Wiki import", LinkState::On), ("zeta", "Second", LinkState::On),],
        "case ignored, then the manifest's order; the index entry of an installed add-on is not used"
    );
    assert_eq!(f.app.links_at(Place::ViewChat, &[], "en").iter().map(|l| (l.addon.as_str(), l.state)).collect::<Vec<_>>(), [("gamma", LinkState::NotInstalled)]);
}

// spec: EXT-240
#[test]
fn ext_240_a_place_draws_at_most_eight_links_and_counts_the_rest() {
    let link = |n: usize| PlacedLink { addon: "a".into(), addon_name: "A".into(), id: format!("l{n}"), label: format!("L{n}"), section: None, state: LinkState::On };
    let (shown, more) = drawn((0..MAX_LINKS_DRAWN + 3).map(link).collect());
    assert_eq!((shown.len(), more), (MAX_LINKS_DRAWN, 3));
    assert_eq!(shown[7].id, "l7", "the first ones stay, in order");
    let (shown, more) = drawn((0..2).map(link).collect());
    assert_eq!((shown.len(), more), (2, 0));
}

// spec: EXT-240
#[test]
fn ext_240_the_refused_entries_of_an_installed_add_on_are_kept_with_their_reason_and_the_add_on_still_loads() {
    let tail = "\n[[links]]\nplace = \"on.the.moon\"\nlabel = \"Far\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"\"\nid = \"empty\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"Nowhere\"\nsection = \"importer.nope\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"Fine\"\nlabels = { de = \"Gut\", xx-yy = \"Bad\" }\n";
    let f = with_manifest("links-240", "paper", "", tail);
    let links = f.app.links_of("paper");
    assert_eq!(links.accepted.iter().map(|l| l.label.as_str()).collect::<Vec<_>>(), ["Fine"]);
    let refused: Vec<(&str, &str)> = links.refused.iter().map(|r| (r.name.as_str(), r.reason.as_str())).collect();
    assert_eq!(refused, [("Far", "the place \"on.the.moon\" is not one this Shale has"), ("empty", "has an empty label"), ("Nowhere", "the page has no section \"importer.nope\"")]);
    assert_eq!(links.dropped_labels.len(), 1, "a bad language code drops that label alone");
    assert!(f.app.is_installed("paper") && f.app.manifest("paper").is_some(), "the add-on is installed and its manifest is read");
    assert_eq!(f.app.links_at(Place::ViewChat, &on(&["paper"]), "de")[0].label, "Gut");
    assert!(f.app.links_of("zammad").accepted.is_empty() && f.app.links_of("ghost").refused.is_empty(), "no manifest, no links");
}
