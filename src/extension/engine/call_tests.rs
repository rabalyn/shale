//! The one call of the compile service against the add-ons the host knows (EXT-221, EXT-227): with no engine to use nothing is started and nothing is left behind.

use super::call::{check_engine, compile, today_option, Run};
use super::folder::InputFolder;
use super::run::EngineError;
use crate::busy::Cancel;
use crate::extension::app::testkit::{strings, with_manifest, with_settings};
use crate::extension::engine::catalog::Missing;
use shale_source_protocol::EngineAccepts;
use test_dir::TestDir;

const ENGINE: &str = "\n[[engines]]\nid = \"typst\"\nname = \"Typst\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = { wall_seconds = 60, max_pages = 2000, max_bytes = 536870912 }\n";

fn run(cancel: &Cancel) -> Run<'_> {
    Run { cancel, progress: &|_| {}, options: Default::default() }
}

// spec: EXT-227
#[test]
fn ext_227_a_compile_with_no_engine_to_use_says_why_starts_nothing_and_removes_the_folder() {
    let cancel = Cancel::default();
    let dir = TestDir::new("engine-call-missing");
    let none = with_settings("engine-call-none", "");
    let input = InputFolder::create(&dir.join("data")).unwrap();
    let base = input.dirs().base.clone();
    let got = compile(&none.app, &strings(&["paper"]), &EngineAccepts::Typst, input, run(&cancel));
    assert_eq!(got, Err(EngineError::Missing(Missing::NotInstalled)));
    assert!(!base.exists());
    // an engine of an add-on that is switched off
    let off = with_manifest("engine-call-off", "paper", "name = \"Paper\"", ENGINE);
    let input = InputFolder::create(&dir.join("data")).unwrap();
    let got = compile(&off.app, &[], &EngineAccepts::Typst, input, run(&cancel));
    assert_eq!(got, Err(EngineError::Missing(Missing::Off { addon: "paper".into(), addon_name: "Paper".into() })));
}

// spec: EXT-221
#[test]
fn ext_221_an_engine_that_is_not_there_or_is_off_is_not_asked_for_its_version() {
    let cancel = Cancel::default();
    let f = with_manifest("engine-call-check", "paper", "name = \"Paper\"", ENGINE);
    assert_eq!(check_engine(&f.app, &strings(&["paper"]), "paper/other", &cancel), Err(EngineError::Missing(Missing::NotInstalled)));
    assert!(matches!(check_engine(&f.app, &[], "paper/typst", &cancel), Err(EngineError::Missing(Missing::Off { .. }))));
}

// spec: EXT-222
#[test]
fn ext_222_the_option_today_is_a_local_date_and_nothing_else() {
    assert_eq!(today_option("2026-12-12").unwrap()["today"], "2026-12-12");
    for bad in ["", "2026-1-12", "12.12.2026", "2026-12-12T00", "20261212x0"] {
        assert!(today_option(bad).is_err(), "{bad:?}");
    }
}
