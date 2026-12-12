//! The one call of the compile service against the add-ons the host knows (EXT-221, EXT-227): with no engine to use nothing is started and nothing is left behind.

use super::call::{check_job, ticket, today_option};
use super::run::EngineError;
use crate::extension::app::testkit::{strings, with_manifest, with_settings};
use crate::extension::engine::catalog::Missing;
use shale_source_protocol::EngineAccepts;

const ENGINE: &str = "\n[[engines]]\nid = \"typst\"\nname = \"Typst\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = { wall_seconds = 60, max_pages = 2000, max_bytes = 536870912 }\n";

// spec: EXT-227
#[test]
fn ext_227_a_ticket_with_no_engine_to_use_says_why_and_makes_no_folder() {
    let none = with_settings("engine-call-none", "");
    let made = ticket(&none.app, &strings(&["paper"]), &EngineAccepts::Typst);
    assert!(matches!(made, Err(EngineError::Missing(Missing::NotInstalled))));
    // an engine of an add-on that is switched off
    let off = with_manifest("engine-call-off", "paper", "name = \"Paper\"", ENGINE);
    let made = ticket(&off.app, &[], &EngineAccepts::Typst);
    assert!(matches!(made, Err(EngineError::Missing(Missing::Off { ref addon, ref addon_name })) if addon == "paper" && addon_name == "Paper"));
    // (nothing was made below the data folder of either)
    assert!(!none.data.join("shale").join("engines").exists() && !off.data.join("shale").join("engines").exists());
}

// spec: EXT-223
#[test]
fn ext_223_a_ticket_makes_the_folder_below_the_data_folder_and_removes_it_when_it_is_dropped() {
    let f = with_manifest("engine-call-ticket", "paper", "name = \"Paper\"", ENGINE);
    let mut made = ticket(&f.app, &strings(&["paper"]), &EngineAccepts::Typst).unwrap_or_else(|e| panic!("{e}"));
    let base = made.folder().dirs().base.clone();
    assert!(base.starts_with(&f.data) && base.join("in").is_dir() && base.join("out").is_dir(), "{}", base.display());
    drop(made);
    assert!(!base.exists(), "the folders of a ticket that was not used are gone");
}

// spec: EXT-221
#[test]
fn ext_221_an_engine_that_is_not_there_or_is_off_is_not_asked_for_its_version() {
    let f = with_manifest("engine-call-check", "paper", "name = \"Paper\"", ENGINE);
    assert!(matches!(check_job(&f.app, &strings(&["paper"]), "paper/other"), Err(EngineError::Missing(Missing::NotInstalled))));
    assert!(matches!(check_job(&f.app, &[], "paper/typst"), Err(EngineError::Missing(Missing::Off { .. }))));
    assert!(check_job(&f.app, &strings(&["paper"]), "paper/typst").is_ok());
}

// spec: EXT-222
#[test]
fn ext_222_the_option_today_is_a_local_date_and_nothing_else() {
    assert_eq!(today_option("2026-12-12").unwrap()["today"], "2026-12-12");
    for bad in ["", "2026-1-12", "12.12.2026", "2026-12-12T00", "20261212x0"] {
        assert!(today_option(bad).is_err(), "{bad:?}");
    }
}
