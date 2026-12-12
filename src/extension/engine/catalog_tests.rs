//! Tests of the engines the host keeps per add-on (EXT-220, EXT-221, EXT-227). The add-ons are the fixture of `extension::app::testkit`: `paper` is downloaded
//! (its manifest has what a test adds).

use super::catalog::{find, pick, require_feature, Missing};
use crate::extension::app::testkit::{strings, with_manifest, with_settings};
use crate::extension::package::installer::Installer;
use shale_source_protocol::{feature, negotiate, EngineAccepts, EngineOutput, Hello, ProtocolVersion};

const ENGINE: &str = "\n[[engines]]\nid = \"typst\"\nname = \"Typst\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = { wall_seconds = 60, max_pages = 2000, max_bytes = 536870912 }\n";

// spec: EXT-220
#[test]
fn ext_220_the_engines_of_an_installed_add_on_are_kept_with_their_key_helper_and_state() {
    let f = with_manifest("engines-220", "paper", "name = \"Paper\"", ENGINE);
    let on = f.app.engines(&strings(&["paper"]));
    assert_eq!(on.len(), 1);
    let e = &on[0];
    assert_eq!((e.key().as_str(), e.addon_name.as_str(), e.decl.output.clone(), e.decl.limits.wall_seconds, e.on), ("paper/typst", "Paper", EngineOutput::Pdf, 60, true));
    assert_eq!(Some(&e.helper), f.app.installer().helper("paper").as_ref());
    assert!(e.capabilities.network, "the fixture's manifest says what the helper may do, and the sandbox is made from it");
    assert_eq!(e.off_reason(), None);
    let off = f.app.engines(&[]);
    assert!(!off[0].on && off[0].off_reason().unwrap().contains("Paper is switched off"), "{:?}", off[0].off_reason());
    assert_eq!(find(&on, "paper/typst"), Some(e));
    assert_eq!(find(&on, "paper/other"), None);
    assert_eq!(find(&on, "typst"), None, "the key has the add-on's id");
}

// spec: EXT-220
#[test]
fn ext_220_an_add_on_with_an_engine_that_is_not_valid_has_none_and_one_without_the_table_has_none() {
    let bad = with_manifest("engines-220-bad", "paper", "", &ENGINE.replace("wall_seconds = 60", "wall_seconds = 601"));
    assert!(bad.app.engines(&strings(&["paper"])).is_empty(), "a limit above its ceiling");
    let twice = with_manifest("engines-220-twice", "paper", "", &format!("{ENGINE}{ENGINE}"));
    assert!(twice.app.engines(&strings(&["paper"])).is_empty(), "an id twice");
    let none = with_settings("engines-220-none", "");
    assert!(none.app.engines(&strings(&["paper"])).is_empty());
}

// spec: EXT-227
#[test]
fn ext_227_the_engine_for_typst_is_found_when_its_add_on_is_on_and_else_the_reason_is_given() {
    let f = with_manifest("engines-227", "paper", "name = \"Paper\"", ENGINE);
    let typst = EngineAccepts::Typst;
    assert_eq!(f.app.engine_for(&typst, &strings(&["paper"])).unwrap().key(), "paper/typst");
    let off = f.app.engine_for(&typst, &[]).unwrap_err();
    assert_eq!(off, Missing::Off { addon: "paper".into(), addon_name: "Paper".into() });
    assert!(off.to_string().contains("Paper is switched off"), "{off}");
    let none = with_settings("engines-227-none", "");
    let missing = none.app.engine_for(&typst, &strings(&["paper"])).unwrap_err();
    assert_eq!(missing, Missing::NotInstalled);
    assert!(missing.to_string().contains("install"), "{missing}");
    assert_eq!(pick(&[], &typst), Err(Missing::NotInstalled));
    // another add-on that is on wins over one that is off, whatever their order
    let mut engines = f.app.engines(&strings(&["paper"]));
    let mut second = engines[0].clone();
    second.addon = "zeta".into();
    second.addon_name = "Zeta".into();
    engines[0].on = false;
    engines.push(second);
    assert_eq!(pick(&engines, &typst).unwrap().addon, "zeta");
}

// spec: EXT-221
#[test]
fn ext_221_a_helper_without_the_engines_feature_has_its_engines_refused_with_the_reason_to_update_together() {
    let hello = |features: &[&str]| Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], features);
    let both = negotiate(&hello(&[feature::ENGINES]), &hello(&[feature::ENGINES])).unwrap();
    assert_eq!(require_feature(Some(&both)), Ok(()));
    let without = negotiate(&hello(&[feature::ENGINES]), &hello(&[feature::SINKS])).unwrap();
    assert!(require_feature(Some(&without)).unwrap_err().contains("update the add-on and Shale together"));
    assert!(require_feature(None).unwrap_err().contains("did not say hello"));
}
