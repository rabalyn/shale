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
    assert!(refused(set("accepts", "markdown".into())).contains("engines.accepts"));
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

// spec: EXT-268
#[test]
fn ext_268_the_params_of_engine_check_name_the_tex_folder_for_a_latex_engine_only() {
    let bin = abs("texlive-bin");
    let latex = EngineCheck::latex("latex", &bin);
    latex.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(serde_json::to_value(&latex).unwrap(), json!({"engine": "latex", "tex_bin": bin}));
    // a typst engine is asked with the engine alone, and the wire form has no `tex_bin` then
    let typst = EngineCheck::new("typst");
    typst.validate_for(&EngineAccepts::Typst).unwrap();
    assert_eq!(serde_json::to_value(&typst).unwrap(), json!({"engine": "typst"}));
    assert_eq!(typst.validate_for(&EngineAccepts::Latex).unwrap_err().field, "check.tex_bin");
    assert_eq!(latex.validate_for(&EngineAccepts::Typst).unwrap_err().field, "check.tex_bin");
    for path in [String::new(), "texlive/bin".to_string(), format!("{}{}..{}x", abs("a"), std::path::MAIN_SEPARATOR, std::path::MAIN_SEPARATOR), format!("{}\nx", abs("a"))] {
        assert_eq!(EngineCheck::latex("latex", &path).validate().unwrap_err().field, "check.tex_bin", "{path:?}");
    }
    assert!(EngineCheck::new("a/b").validate().is_err(), "the engine is one plain part");
    assert!(serde_json::from_value::<EngineCheck>(json!({"engine": "latex", "tex_bin": bin, "extra": 1})).is_err(), "a field that is not listed is refused");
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
    Diagnostic { level, file: Some("main.typ".into()), line: Some(3), text: text.into(), missing: None }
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
        let r = EngineResult { outcome, pages: None, diagnostics: vec![diagnostic(DiagnosticLevel::Error, "x")], files: vec![], runs: None, font_cache_built: None };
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
    let r = EngineResult::done(1, vec![diagnostic(DiagnosticLevel::Warning, "a"), Diagnostic { level: DiagnosticLevel::Error, file: None, line: None, text: "b".into(), missing: None }]);
    let shown = r.map_texts(|t| t.to_uppercase());
    assert_eq!(shown.diagnostics[0].text, "A");
    assert_eq!(shown.diagnostics[0].file.as_deref(), Some("MAIN.TYP"));
    assert_eq!((shown.diagnostics[1].text.as_str(), shown.diagnostics[1].file.clone()), ("B", None));
}

const LATEX_TOML: &str = r#"
id = "latex"
version = "0.9.0"

[protocol]
min = "1.0"
max = "1.1"

[capabilities]
programs = true

[[engines]]
id = "latex"
name = "LaTeX"
output = "pdf"
accepts = "latex"
limits = { wall_seconds = 600, max_pages = 2000, max_bytes = 536870912 }
"#;

fn latex_manifest(f: impl Fn(&mut toml::Table)) -> Manifest {
    let mut table: toml::Table = toml::from_str(LATEX_TOML).unwrap();
    f(&mut table);
    table.try_into::<Manifest>().unwrap()
}

/// An absolute path of this system, built the way the code builds it.
fn abs(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name).display().to_string()
}

fn latex_options() -> LatexOptions {
    LatexOptions { max_runs: Some(3), run_seconds: Some(120), font_overrides: vec!["\\setmainfont{Libertinus Serif}".into()], tex_bin: abs("texlive-bin"), tex_trees: vec![abs("texmf"), abs("texmf-dist")] }
}

fn latex_compile() -> EngineCompile {
    let mut c = EngineCompile::new("run-1", "latex", MAIN_LATEX, "in", "out", &EngineLimits { wall_seconds: 600, max_pages: 100, max_bytes: 1 << 20 });
    c.latex = Some(latex_options());
    c
}

// spec: EXT-267
#[test]
fn ext_267_a_latex_engine_with_programs_is_a_valid_manifest_and_main_tex_is_its_entry() {
    let m = latex_manifest(|_| {});
    m.validate().unwrap();
    assert_eq!(m.engines[0].accepts, EngineAccepts::Latex);
    assert_eq!(EngineAccepts::Latex.as_str(), "latex");
    assert!(m.capabilities.programs);
    assert_eq!((MAIN_LATEX, LOG_FILE), ("main.tex", "main.log"));
    let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(again.engines, m.engines);
    // an unknown input is still refused
    let odd = latex_manifest(|t| drop(t.get_mut("engines").and_then(|e| e.as_array_mut()).and_then(|a| a[0].as_table_mut()).unwrap().insert("accepts".into(), "markdown".into())));
    assert_eq!(odd.validate().unwrap_err().field, "engines.accepts");
}

// spec: EXT-267
#[test]
fn ext_267_programs_is_refused_for_a_typst_engine_and_for_a_mix_and_still_allowed_without_engines() {
    let mut typst = manifest();
    typst.validate().unwrap();
    typst.capabilities.programs = true;
    assert_eq!(typst.validate().unwrap_err().field, "capabilities.programs");
    // one engine that is not latex is enough
    let mut mixed = latex_manifest(|_| {});
    mixed.engines.push(EngineDecl { id: "typst".into(), accepts: EngineAccepts::Typst, ..mixed.engines[0].clone() });
    assert_eq!(mixed.validate().unwrap_err().field, "capabilities.programs");
    // a latex engine without the capability, and a manifest without engines, are not this rule's business
    let mut quiet = latex_manifest(|_| {});
    quiet.capabilities.programs = false;
    quiet.validate().unwrap();
    let mut none = manifest();
    none.engines.clear();
    none.capabilities.programs = true;
    none.validate().unwrap();
}

// spec: EXT-267
#[test]
fn ext_267_old_typst_messages_still_parse_and_pass_unchanged() {
    manifest().validate().unwrap();
    let text = r#"{"run":"r","engine":"typst","entry":"main.typ","in_dir":"in","out_dir":"out","wall_seconds":60,"max_pages":10,"max_bytes":1000,"options":{"pdf_standard":"a-2b"}}"#;
    let c: EngineCompile = serde_json::from_str(text).unwrap();
    assert!(c.latex.is_none());
    c.validate().unwrap();
    c.validate_for(&EngineAccepts::Typst).unwrap();
    assert!(!serde_json::to_string(&c).unwrap().contains("latex"), "a typst compile keeps its old shape");
    let r: EngineResult = serde_json::from_str(r#"{"outcome":"done","pages":2,"diagnostics":[{"level":"warning","file":"main.typ","line":3,"text":"x"}],"files":["out.pdf"]}"#).unwrap();
    r.validate().unwrap();
    r.validate_for(&EngineAccepts::Typst).unwrap();
    assert_eq!((r.runs, r.font_cache_built, r.diagnostics[0].missing.clone()), (None, None, None));
    let text = serde_json::to_string(&r).unwrap();
    assert!(!text.contains("runs") && !text.contains("font_cache_built") && !text.contains("missing"), "{text}");
}

// spec: EXT-268
#[test]
fn ext_268_a_valid_latex_compile_passes_round_trips_and_has_the_defaults() {
    let c = latex_compile();
    c.validate().unwrap();
    c.validate_for(&EngineAccepts::Latex).unwrap();
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<EngineCompile>(&text).unwrap(), c);
    for key in ["latex", "max_runs", "run_seconds", "font_overrides", "tex_bin", "tex_trees"] {
        assert!(text.contains(&format!("\"{key}\"")), "{key}: {text}");
    }
    let bare = LatexOptions::new(&abs("texlive-bin"));
    bare.check().unwrap();
    assert_eq!((bare.runs(), bare.run_limit_seconds()), (MAX_LATEX_RUNS, DEFAULT_RUN_SECONDS));
    assert_eq!((latex_options().runs(), latex_options().run_limit_seconds()), (3, 120));
    let only_bin = serde_json::to_string(&bare).unwrap();
    assert!(!only_bin.contains("max_runs") && !only_bin.contains("tex_trees"), "{only_bin}");
    // at the bounds
    let mut edge = latex_options();
    edge.max_runs = Some(MAX_LATEX_RUNS);
    edge.run_seconds = Some(MAX_RUN_SECONDS);
    edge.font_overrides = vec!["x".repeat(MAX_FONT_OVERRIDE_LINE); MAX_FONT_OVERRIDES];
    edge.tex_trees = vec![abs("t"); MAX_TEX_TREES];
    edge.check().unwrap();
    edge.max_runs = Some(1);
    edge.run_seconds = Some(1);
    edge.check().unwrap();
    assert_eq!(MAX_WALL_SECONDS, 600, "the wall time of a LaTeX compile");
}

// spec: EXT-268
#[test]
fn ext_268_every_bound_of_the_latex_options_is_refused_and_names_its_field() {
    let bad = |f: &dyn Fn(&mut LatexOptions)| {
        let mut c = latex_compile();
        f(c.latex.as_mut().unwrap());
        c.validate().unwrap_err().field
    };
    assert_eq!(bad(&|o| o.max_runs = Some(0)), "compile.latex.max_runs");
    assert_eq!(bad(&|o| o.max_runs = Some(MAX_LATEX_RUNS + 1)), "compile.latex.max_runs");
    assert_eq!(bad(&|o| o.run_seconds = Some(0)), "compile.latex.run_seconds");
    assert_eq!(bad(&|o| o.run_seconds = Some(MAX_RUN_SECONDS + 1)), "compile.latex.run_seconds");
    assert_eq!(bad(&|o| o.font_overrides = vec!["x".into(); MAX_FONT_OVERRIDES + 1]), "compile.latex.font_overrides");
    assert_eq!(bad(&|o| o.font_overrides = vec!["x".repeat(MAX_FONT_OVERRIDE_LINE + 1)]), "compile.latex.font_overrides");
    assert_eq!(bad(&|o| o.font_overrides = vec![String::new()]), "compile.latex.font_overrides");
    assert_eq!(bad(&|o| o.font_overrides = vec!["a\nb".into()]), "compile.latex.font_overrides");
    assert_eq!(bad(&|o| o.tex_trees = vec![abs("t"); MAX_TEX_TREES + 1]), "compile.latex.tex_trees");
    for path in [String::new(), "texlive/bin".to_string(), "bin".to_string(), format!("{}{}..{}x", abs("a"), std::path::MAIN_SEPARATOR, std::path::MAIN_SEPARATOR), format!("{}\nx", abs("a"))] {
        assert_eq!(bad(&|o| o.tex_bin = path.clone()), "compile.latex.tex_bin", "{path:?}");
        assert_eq!(bad(&|o| o.tex_trees = vec![abs("ok"), path.clone()]), "compile.latex.tex_trees", "{path:?}");
    }
    // the options of the generic compile are still checked
    let mut c = latex_compile();
    c.wall_seconds = MAX_WALL_SECONDS + 1;
    assert_eq!(c.validate().unwrap_err().field, "compile.wall_seconds");
    // a field that is not in the shape is refused, and a missing tex_bin
    let mut with_extra = serde_json::to_value(latex_options()).unwrap();
    with_extra["shell_escape"] = json!(true);
    assert!(serde_json::from_value::<LatexOptions>(with_extra).is_err());
    assert!(serde_json::from_value::<LatexOptions>(json!({"max_runs": 2})).is_err());
}

// spec: EXT-268
#[test]
fn ext_268_latex_options_belong_to_a_latex_compile_only() {
    // a typst compile with the options is refused, and a latex compile without them
    let mut typst = compile();
    typst.latex = Some(latex_options());
    assert_eq!(typst.validate_for(&EngineAccepts::Typst).unwrap_err().field, "compile.latex");
    assert_eq!(typst.validate_for(&EngineAccepts::Other("x".into())).unwrap_err().field, "compile.latex");
    typst.latex = None;
    typst.validate_for(&EngineAccepts::Typst).unwrap();
    let mut bare = latex_compile();
    bare.latex = None;
    assert_eq!(bare.validate_for(&EngineAccepts::Latex).unwrap_err().field, "compile.latex");
    latex_compile().validate_for(&EngineAccepts::Latex).unwrap();
}

fn latex_result(outcome: EngineOutcome, files: &[&str]) -> EngineResult {
    EngineResult {
        outcome,
        pages: None,
        diagnostics: vec![Diagnostic { level: DiagnosticLevel::Error, file: Some("main.tex".into()), line: Some(7), text: "File `x.sty' not found.".into(), missing: Some("x.sty".into()) }],
        files: files.iter().map(ToString::to_string).collect(),
        runs: Some(2),
        font_cache_built: Some(true),
    }
}

// spec: EXT-268
#[test]
fn ext_268_a_latex_result_may_carry_the_log_the_runs_the_font_cache_and_the_missing_file() {
    let latex = EngineAccepts::Latex;
    let done = EngineResult { pages: Some(3), ..latex_result(EngineOutcome::Done, &[OUT_FILE, LOG_FILE]) };
    done.validate_for(&latex).unwrap();
    let text = serde_json::to_string(&done).unwrap();
    assert!(text.contains("\"runs\":2") && text.contains("\"font_cache_built\":true") && text.contains("\"missing\":\"x.sty\""), "{text}");
    assert_eq!(serde_json::from_str::<EngineResult>(&text).unwrap(), done);
    // a failed compile leaves its log for the failure view, and so does a limit or a cancel
    for outcome in [EngineOutcome::Failed, EngineOutcome::Limit, EngineOutcome::Cancelled] {
        latex_result(outcome, &[LOG_FILE]).validate_for(&latex).unwrap();
    }
    latex_result(EngineOutcome::Failed, &[]).validate_for(&latex).unwrap();
    EngineResult::done(1, vec![]).validate_for(&latex).unwrap();
    assert_eq!(MAX_LOG_BYTES, 2 << 20);
    // the bounds
    let err = |r: EngineResult| r.validate_for(&latex).unwrap_err().field;
    assert_eq!(err(EngineResult { runs: Some(0), ..done.clone() }), "result.runs");
    assert_eq!(err(EngineResult { runs: Some(MAX_LATEX_RUNS + 1), ..done.clone() }), "result.runs");
    assert_eq!(err(latex_result(EngineOutcome::Done, &[LOG_FILE])), "result.files", "a done compile has its pdf");
    assert_eq!(err(latex_result(EngineOutcome::Failed, &[OUT_FILE])), "result.files");
    assert_eq!(err(latex_result(EngineOutcome::Failed, &[LOG_FILE, LOG_FILE])), "result.files");
    assert_eq!(err(latex_result(EngineOutcome::Done, &[OUT_FILE, OUT_FILE])), "result.files");
    assert_eq!(err(latex_result(EngineOutcome::Failed, &["other.log"])), "result.files");
    assert_eq!(err(latex_result(EngineOutcome::Failed, &["../main.log"])), "result.files");
    let long = "x".repeat(129);
    for missing in ["", "a/x.sty", "..", "a\\x.sty", "C:x.sty", "x\n.sty", long.as_str()] {
        let mut r = latex_result(EngineOutcome::Failed, &[]);
        r.diagnostics[0].missing = Some(missing.to_string());
        assert_eq!(err(r), "diagnostic.missing", "{missing:?}");
    }
}

// spec: EXT-268
#[test]
fn ext_268_main_log_runs_and_missing_from_a_typst_engine_are_refused() {
    let typst = EngineAccepts::Typst;
    let refused = |r: EngineResult| r.validate_for(&typst).unwrap_err().field;
    assert_eq!(refused(latex_result(EngineOutcome::Failed, &[LOG_FILE])), "diagnostic.missing");
    let plain = EngineResult::done(1, vec![]);
    plain.validate_for(&typst).unwrap();
    assert_eq!(refused(EngineResult { files: vec![OUT_FILE.into(), LOG_FILE.into()], ..plain.clone() }), "result.files");
    assert_eq!(refused(EngineResult { files: vec![LOG_FILE.into()], outcome: EngineOutcome::Failed, ..plain.clone() }), "result.files");
    assert_eq!(refused(EngineResult { runs: Some(1), ..plain.clone() }), "result.runs");
    assert_eq!(refused(EngineResult { font_cache_built: Some(false), ..plain.clone() }), "result.runs");
    let mut with_missing = EngineResult::failed("x");
    with_missing.diagnostics[0].missing = Some("x.sty".into());
    assert_eq!(refused(with_missing.clone()), "diagnostic.missing");
    // the plain check is the typst one
    assert!(with_missing.validate().is_err());
    assert!(EngineResult { files: vec![OUT_FILE.into(), LOG_FILE.into()], ..plain }.validate().is_err());
}

// spec: EXT-269
#[test]
fn ext_269_the_scratch_folder_is_optional_for_a_latex_compile_and_refused_for_any_other() {
    let latex = EngineAccepts::Latex;
    let typst = EngineAccepts::Typst;
    // none is the default and is not written
    let bare = latex_compile();
    assert!(bare.scratch_dir.is_none() && !serde_json::to_string(&bare).unwrap().contains("scratch_dir"));
    bare.validate_for(&latex).unwrap();
    // one is written, read back and checked like the other folders
    let with = EngineCompile { scratch_dir: Some(abs("scratch")), ..latex_compile() };
    with.validate_for(&latex).unwrap();
    let back: EngineCompile = serde_json::from_str(&serde_json::to_string(&with).unwrap()).unwrap();
    assert_eq!(back, with);
    for bad in ["", "a\nb"] {
        let c = EngineCompile { scratch_dir: Some(bad.into()), ..latex_compile() };
        assert_eq!(c.validate_for(&latex).unwrap_err().field, "compile.scratch_dir", "{bad:?}");
    }
    // a Typst compile has none
    let typst_with = EngineCompile { scratch_dir: Some(abs("scratch")), ..compile() };
    assert_eq!(typst_with.validate_for(&typst).unwrap_err().field, "compile.scratch_dir");
    compile().validate_for(&typst).unwrap();
}
