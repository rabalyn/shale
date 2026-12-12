use super::*;
use crate::v1::{feature, negotiate, Hello, Manifest, ProtocolVersion};
use serde_json::json;

const TOML: &str = r#"
id = "typst"
version = "0.9.0"

[protocol]
min = "1.0"
max = "1.1"

[[engines]]
id = "typst"
name = "Typst"
output = "pdf"
accepts = "typst"
limits = { wall_seconds = 60, max_pages = 2000, max_bytes = 536870912 }
future_field = 3
"#;

fn manifest() -> Manifest {
    toml::from_str(TOML).unwrap()
}

/// The first engine of the manifest with `f` applied to its TOML table, read again: what a manifest that says something else gives.
fn changed(f: impl Fn(&mut toml::Table)) -> Result<Manifest, String> {
    let mut table: toml::Table = toml::from_str(TOML).unwrap();
    let engine = table.get_mut("engines").and_then(|e| e.as_array_mut()).and_then(|a| a[0].as_table_mut()).unwrap();
    f(engine);
    table.try_into::<Manifest>().map_err(|e| e.to_string())
}

fn refused(f: impl Fn(&mut toml::Table)) -> String {
    match changed(f) {
        Ok(m) => m.validate().expect_err("the manifest is invalid").to_string(),
        Err(why) => why,
    }
}

// spec: EXT-220
#[test]
fn ext_220_a_manifest_with_an_engine_reads_validates_and_round_trips_and_an_old_reader_ignores_it() {
    let m = manifest();
    assert_eq!(m.engines.len(), 1);
    let e = &m.engines[0];
    assert_eq!((e.id.as_str(), e.name.as_str(), e.output.clone(), e.accepts.clone()), ("typst", "Typst", EngineOutput::Pdf, EngineAccepts::Typst));
    assert_eq!(e.limits, EngineLimits { wall_seconds: 60, max_pages: 2000, max_bytes: 536_870_912 });
    m.validate().unwrap();
    check_engines(&m.engines).unwrap();
    // a manifest without the table has none, and the table is plain data under an unknown key for a reader that does not know it
    let none: Manifest = toml::from_str("id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n").unwrap();
    assert!(none.engines.is_empty());
    assert!(toml::from_str::<toml::Table>(TOML).unwrap().contains_key("engines"));
    let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(again.engines, m.engines);
}

// spec: EXT-220
#[test]
fn ext_220_an_unknown_output_or_input_a_missing_field_or_a_limit_above_its_ceiling_makes_the_manifest_invalid_and_names_the_field() {
    let set = |key: &'static str, value: toml::Value| move |t: &mut toml::Table| drop(t.insert(key.to_string(), value.clone()));
    assert!(refused(set("output", "html".into())).contains("engines.output"));
    assert!(refused(set("accepts", "latex".into())).contains("engines.accepts"));
    assert!(refused(set("id", "Big One".into())).contains("engines.id"));
    assert!(refused(set("name", "".into())).contains("engines.name"));
    assert!(refused(set("name", "x".repeat(81).into())).contains("engines.name"));
    assert!(refused(set("name", "a\nb".into())).contains("engines.name"));
    for (field, ceiling) in [("wall_seconds", MAX_WALL_SECONDS), ("max_pages", MAX_PAGES), ("max_bytes", MAX_PDF_BYTES)] {
        for bad in [0, ceiling + 1] {
            let why = refused(|t| {
                let limits = t.get_mut("limits").and_then(|l| l.as_table_mut()).unwrap();
                limits.insert(field.to_string(), toml::Value::Integer(i64::try_from(bad).unwrap()));
            });
            assert!(why.contains(&format!("engines.limits.{field}")), "{field} {bad}: {why}");
        }
        let at_ceiling = changed(|t| drop(t.get_mut("limits").and_then(|l| l.as_table_mut()).unwrap().insert(field.to_string(), toml::Value::Integer(i64::try_from(ceiling).unwrap())))).unwrap();
        at_ceiling.validate().unwrap();
    }
    // a missing field is an error that names it
    for field in ["id", "name", "output", "accepts", "limits"] {
        let why = refused(|t| drop(t.remove(field)));
        assert!(why.contains(field), "{field}: {why}");
    }
    let why = refused(|t| drop(t.get_mut("limits").and_then(|l| l.as_table_mut()).unwrap().remove("max_pages")));
    assert!(why.contains("max_pages"), "{why}");
}

// spec: EXT-220
#[test]
fn ext_220_an_engine_declared_twice_or_too_many_engines_are_refused() {
    let e = manifest().engines[0].clone();
    assert!(check_engines(&[e.clone(), e.clone()]).unwrap_err().to_string().contains("twice"));
    let many: Vec<EngineDecl> = (0..=MAX_ENGINES).map(|i| EngineDecl { id: format!("e{i}"), ..e.clone() }).collect();
    assert!(check_engines(&many).is_err());
    assert!(check_engines(&many[..MAX_ENGINES]).is_ok());
    let mut m = manifest();
    m.engines.push(e);
    assert_eq!(m.validate().unwrap_err().field, "engines.id", "Manifest::validate checks the table");
}

// spec: EXT-221
#[test]
fn ext_221_the_engine_methods_have_their_names_and_belong_to_the_feature_engines() {
    assert_eq!(ENGINE_METHODS, ["engine/check", "engine/compile", "engine/result"]);
    assert_eq!(feature::ENGINES, "engines");
    assert!(!crate::methods::ALL.iter().any(|m| m.starts_with("engine/")), "the engine methods are listed with their point, as the sink methods are");
    assert_eq!(compile_task_key("typst", "typst"), "typst/typst-compile");
}

// spec: EXT-221
#[test]
fn ext_221_the_engine_methods_are_used_only_when_both_sides_list_the_feature() {
    let hello = |features: &[&str]| Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], features);
    let both = negotiate(&hello(&[feature::ENGINES]), &hello(&[feature::ENGINES, feature::SINKS])).unwrap();
    assert!(both.has(feature::ENGINES));
    assert!(!negotiate(&hello(&[feature::ENGINES]), &hello(&[feature::SINKS])).unwrap().has(feature::ENGINES), "a helper without the feature has no engines");
    assert!(!negotiate(&hello(&[]), &hello(&[feature::ENGINES])).unwrap().has(feature::ENGINES), "nor a host without it");
}

// spec: EXT-221
#[test]
fn ext_221_the_answer_of_engine_check_has_the_version_and_the_fonts_and_is_bounded() {
    let ok = EngineChecked { version: "0.13.1".into(), fonts: vec!["Libertinus Serif".into(), "New Computer Modern".into()] };
    ok.validate().unwrap();
    assert_eq!(serde_json::from_str::<EngineChecked>(&serde_json::to_string(&ok).unwrap()).unwrap(), ok);
    assert_eq!(serde_json::from_value::<EngineChecked>(json!({"version": "1", "future": 1})).unwrap().fonts, Vec::<String>::new());
    assert!(EngineChecked { version: "v".repeat(MAX_ENGINE_VERSION + 1), fonts: vec![] }.validate().is_err());
    assert!(EngineChecked { version: "1\n2".into(), fonts: vec![] }.validate().is_err());
    assert!(EngineChecked { version: "1".into(), fonts: vec!["F".into(); MAX_FONTS + 1] }.validate().is_err());
    assert!(EngineChecked { version: "1".into(), fonts: vec!["F".repeat(MAX_FONT_NAME + 1)] }.validate().is_err());
}

fn compile() -> EngineCompile {
    let mut c = EngineCompile::new("run-1", "typst", MAIN_TYPST, "in", "out", &EngineLimits { wall_seconds: 60, max_pages: 100, max_bytes: 1 << 20 });
    c.options.insert("pdf_standard".into(), json!("a-2b"));
    c
}

// spec: EXT-222
#[test]
fn ext_222_the_compile_request_round_trips_with_its_fields_and_refuses_any_other() {
    let c = compile();
    c.validate().unwrap();
    let text = serde_json::to_string(&c).unwrap();
    for key in ["run", "engine", "entry", "in_dir", "out_dir", "wall_seconds", "max_pages", "max_bytes", "options"] {
        assert!(text.contains(&format!("\"{key}\"")), "{key}: {text}");
    }
    assert_eq!(serde_json::from_str::<EngineCompile>(&text).unwrap(), c);
    // no options: the key is left out and read back as none
    let bare = EngineCompile { options: Map::new(), ..c.clone() };
    assert!(!serde_json::to_string(&bare).unwrap().contains("options"));
    assert_eq!(serde_json::from_str::<EngineCompile>(&serde_json::to_string(&bare).unwrap()).unwrap(), bare);
    // a field that is not in the shape is refused
    let mut with_extra: Value = serde_json::from_str(&text).unwrap();
    with_extra["network"] = json!(true);
    assert!(serde_json::from_value::<EngineCompile>(with_extra).is_err());
}

// spec: EXT-222
#[test]
fn ext_222_a_compile_request_with_a_path_for_entry_a_bad_folder_a_limit_out_of_range_or_bad_options_is_refused() {
    let bad = |f: &dyn Fn(&mut EngineCompile)| {
        let mut c = compile();
        f(&mut c);
        c.validate().unwrap_err().field
    };
    for entry in ["", "a/b.typ", "../main.typ", "..", ".", "a\\b.typ", "C:main.typ", "m\nain.typ", "/main.typ"] {
        assert_eq!(bad(&|c| c.entry = entry.to_string()), "compile.entry", "{entry:?}");
    }
    assert_eq!(bad(&|c| c.engine = "Typst".into()), "compile.engine");
    assert_eq!(bad(&|c| c.run = String::new()), "compile.run");
    assert_eq!(bad(&|c| c.in_dir = String::new()), "compile.in_dir");
    assert_eq!(bad(&|c| c.out_dir = "a\nb".into()), "compile.out_dir");
    assert_eq!(bad(&|c| c.wall_seconds = 0), "compile.wall_seconds");
    assert_eq!(bad(&|c| c.max_pages = MAX_PAGES + 1), "compile.max_pages");
    assert_eq!(bad(&|c| c.max_bytes = MAX_PDF_BYTES + 1), "compile.max_bytes");
    assert_eq!(bad(&|c| drop(c.options.insert("../x".into(), json!(1)))), "compile.options");
    assert_eq!(bad(&|c| drop(c.options.insert("big".into(), json!("x".repeat(MAX_OPTIONS_BYTES))))), "compile.options");
    assert_eq!(bad(&|c| (0..=MAX_OPTIONS).for_each(|i| drop(c.options.insert(format!("k{i}"), json!(1))))), "compile.options");
}

fn diagnostic(level: DiagnosticLevel, text: &str) -> Diagnostic {
    Diagnostic { level, file: Some("main.typ".into()), line: Some(3), text: text.into() }
}

// spec: EXT-222
#[test]
fn ext_222_the_result_round_trips_for_each_outcome_and_names_out_pdf_only() {
    let done = EngineResult::done(12, vec![diagnostic(DiagnosticLevel::Warning, "unknown font family")]);
    done.validate().unwrap();
    let text = serde_json::to_string(&done).unwrap();
    assert!(text.contains("\"outcome\":\"done\"") && text.contains("\"files\":[\"out.pdf\"]") && text.contains("\"level\":\"warning\""), "{text}");
    assert_eq!(serde_json::from_str::<EngineResult>(&text).unwrap(), done);
    for outcome in [EngineOutcome::Failed, EngineOutcome::Cancelled, EngineOutcome::Limit] {
        let r = EngineResult { outcome, pages: None, diagnostics: vec![diagnostic(DiagnosticLevel::Error, "x")], files: vec![] };
        r.validate().unwrap();
        assert_eq!(serde_json::from_str::<EngineResult>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
    }
    let failed = EngineResult::failed("no entry");
    failed.validate().unwrap();
    assert_eq!((failed.outcome, failed.files.len(), failed.diagnostics[0].level.clone()), (EngineOutcome::Failed, 0, DiagnosticLevel::Error));
    // a result with only the outcome is read (the other fields default) and an old helper's `done` without pages is fine
    let minimal: EngineResult = serde_json::from_value(json!({"outcome": "failed"})).unwrap();
    minimal.validate().unwrap();
}

// spec: EXT-222
#[test]
fn ext_222_a_result_with_another_outcome_level_file_field_or_too_much_is_refused() {
    let ok = || EngineResult::done(1, vec![]);
    let err = |r: EngineResult| r.validate().unwrap_err().field;
    assert_eq!(err(EngineResult { outcome: EngineOutcome::Other("maybe".into()), ..ok() }), "result.outcome");
    assert_eq!(err(EngineResult { files: vec!["other.pdf".into()], ..ok() }), "result.files");
    assert_eq!(err(EngineResult { files: vec!["../out.pdf".into()], ..ok() }), "result.files");
    assert_eq!(err(EngineResult { files: vec![], ..ok() }), "result.files", "a done compile has its file");
    assert_eq!(err(EngineResult { files: vec![OUT_FILE.into(); 2], ..ok() }), "result.files");
    assert_eq!(err(EngineResult { outcome: EngineOutcome::Failed, files: vec![OUT_FILE.into()], ..ok() }), "result.files", "only a done compile has a file");
    assert_eq!(err(EngineResult { diagnostics: vec![diagnostic(DiagnosticLevel::Other("fatal".into()), "x")], ..ok() }), "diagnostic.level");
    assert_eq!(err(EngineResult { diagnostics: vec![diagnostic(DiagnosticLevel::Error, &"x".repeat(MAX_DIAGNOSTIC_TEXT + 1))], ..ok() }), "diagnostic.text");
    assert!(EngineResult { diagnostics: vec![diagnostic(DiagnosticLevel::Error, &"x".repeat(MAX_DIAGNOSTIC_TEXT))], ..ok() }.validate().is_ok());
    assert_eq!(err(EngineResult { diagnostics: vec![diagnostic(DiagnosticLevel::Error, "x"); MAX_DIAGNOSTICS + 1], ..ok() }), "result.diagnostics");
    assert!(EngineResult { diagnostics: vec![diagnostic(DiagnosticLevel::Error, "x"); MAX_DIAGNOSTICS], ..ok() }.validate().is_ok());
    let mut d = diagnostic(DiagnosticLevel::Error, "x");
    d.line = Some(0);
    assert_eq!(err(EngineResult { diagnostics: vec![d.clone()], ..ok() }), "diagnostic.line");
    d.line = None;
    d.file = Some("a\nb".into());
    assert_eq!(err(EngineResult { diagnostics: vec![d], ..ok() }), "diagnostic.file");
    // a field that is not in the shape is refused, in the result and in a diagnostic
    assert!(serde_json::from_value::<EngineResult>(json!({"outcome": "done", "files": ["out.pdf"], "pdf": "AAAA"})).is_err());
    assert!(serde_json::from_value::<EngineResult>(json!({"outcome": "failed", "diagnostics": [{"level": "error", "text": "x", "hint": "y"}]})).is_err());
    // an unknown outcome parses (as `Other`) and is then refused by the check, so the host can say it in words
    let odd: EngineResult = serde_json::from_value(json!({"outcome": "maybe"})).unwrap();
    assert!(odd.validate().is_err());
}

// spec: EXT-222
#[test]
fn ext_222_map_texts_reaches_every_text_the_helper_wrote() {
    let r = EngineResult::done(1, vec![diagnostic(DiagnosticLevel::Warning, "a"), Diagnostic { level: DiagnosticLevel::Error, file: None, line: None, text: "b".into() }]);
    let shown = r.map_texts(|t| t.to_uppercase());
    assert_eq!(shown.diagnostics[0].text, "A");
    assert_eq!(shown.diagnostics[0].file.as_deref(), Some("MAIN.TYP"));
    assert_eq!((shown.diagnostics[1].text.as_str(), shown.diagnostics[1].file.clone()), ("B", None));
}
