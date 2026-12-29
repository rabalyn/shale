use super::*;
use serde_json::{json, Value};

/// An absolute folder of this system.
const TEX_BIN: &str = if cfg!(windows) { r"C:\texlive\bin" } else { "/usr/bin" };

fn params() -> Value {
    json!({
        "run": "c1-1",
        "engine": "latex",
        "in_dir": "/data/engines/c1-1/in",
        "out_dir": "/data/engines/c1-1/out",
        "scratch_dir": "/data/engines/c1-1/scratch",
        "input": {"kind": "archive", "file": "archive.zip"},
        "entry": "tuda",
        "recipe": recipe("tuda", Some("tudapub.cls")),
        "source": {"kind": "archive", "url": "https://example.org/t.zip", "sha256": "ab"},
        "imported_at": "2026-12-13",
        "single_root": true,
        "wall_seconds": 300,
        "latex": {"tex_bin": TEX_BIN}
    })
}

/// The wire form of a recipe of the catalogue.
fn recipe(id: &str, signature: Option<&str>) -> Value {
    json!({
        "id": id,
        "name": "TU Darmstadt",
        "version": "e933be9",
        "signature": signature,
        "version_class": "tudapub",
        "adapter": false,
        "copy": [["a/b.pdf", "tex/b.pdf"]],
        "ins": ["tex/x.ins"],
        "wrappers": [["w.sty", "\\ProvidesPackage{w}"]],
        "kinds": [["pub", "name = \"Pub\"\n"]],
        "starters": [["thesis.md", "# Mine\n"]],
        "settings": "accent = \"9c\"\n",
        "readme": "# TU\n",
        "packages": ["setspace"],
        "logo_file": "tuda_logo",
        "accent": {"label": "Colour", "options": [["9c", "Green"], ["2", "Blue"]]}
    })
}

fn build(f: impl Fn(&mut Value)) -> Result<TemplatesBuild, String> {
    let mut v = params();
    f(&mut v);
    serde_json::from_value::<TemplatesBuild>(v).map_err(|e| e.to_string())
}

fn refused(f: impl Fn(&mut Value)) -> String {
    match build(f) {
        Ok(b) => b.validate().expect_err("the params are invalid").to_string(),
        Err(why) => why,
    }
}

fn summary() -> SetSummary {
    SetSummary { id: "tuda".into(), name: "TU Darmstadt".into(), version: Some("4.06".into()), kinds: vec!["pub".into(), "report".into()], files: 12, bytes: 4096, logo_needed: true, packages: vec!["setspace".into()] }
}

// spec: EXT-273
#[test]
fn ext_273_the_methods_name_and_the_task_key_are_the_agreed_ones() {
    assert_eq!(TEMPLATES_METHODS, ["templates/build"]);
    assert_eq!(templates_task_key("latex", "latex"), "latex/latex-templates");
    assert_eq!((SET_FOLDER, INPUT_FOLDER), ("set", "folder"));
}

// spec: EXT-273
#[test]
fn ext_273_the_params_of_a_build_are_read_and_checked() {
    let b = build(|_| {}).unwrap();
    b.validate().unwrap();
    assert_eq!(b.input, TemplateInput::Archive { file: "archive.zip".into() });
    assert_eq!(b.entry.as_deref(), Some("tuda"));
    let back: TemplatesBuild = serde_json::from_value(serde_json::to_value(&b).unwrap()).unwrap();
    assert_eq!(back, b);
    for input in [json!({"kind": "folder"}), json!({"kind": "empty"})] {
        let b = build(|v| v["input"] = input.clone()).unwrap();
        b.validate().unwrap();
    }
    // no entry: the helper discovers
    let b = build(|v| {
        v.as_object_mut().unwrap().remove("entry");
        v.as_object_mut().unwrap().remove("recipe");
        v["source"] = json!({"kind": "github", "repo": "o/r", "reference": "HEAD"});
        v["name"] = json!("r");
    })
    .unwrap();
    b.validate().unwrap();
}

// spec: EXT-273
#[test]
fn ext_273_params_with_a_bad_name_folder_day_limit_or_option_are_refused() {
    assert!(refused(|v| v["bogus"] = json!(1)).contains("bogus"));
    assert!(refused(|v| v["input"] = json!({"kind": "archive", "file": "../x.zip"})).contains("input.file"));
    assert!(refused(|v| v["input"] = json!({"kind": "archive", "file": "a/b.zip"})).contains("input.file"));
    assert!(refused(|v| v["entry"] = json!("../tuda")).contains("entry"));
    assert!(refused(|v| v["entry"] = json!("")).contains("entry"));
    assert!(refused(|v| v["in_dir"] = json!("")).contains("in_dir"));
    assert!(refused(|v| v["out_dir"] = json!("a\nb")).contains("out_dir"));
    assert!(refused(|v| v["scratch_dir"] = json!("")).contains("scratch_dir"));
    assert!(refused(|v| v["imported_at"] = json!("13.12.2026")).contains("imported_at"));
    assert!(refused(|v| v["wall_seconds"] = json!(0)).contains("wall_seconds"));
    assert!(refused(|v| v["wall_seconds"] = json!(601)).contains("wall_seconds"));
    assert!(refused(|v| v["name"] = json!("x".repeat(129))).contains("name"));
    assert!(refused(|v| v["source"] = json!({"kind": "local", "path": "a\u{7}b"})).contains("source"));
    assert!(refused(|v| v["source"] = json!({"kind": "ftp", "path": "a"})).contains("ftp"));
    assert!(refused(|v| v["latex"] = json!({"tex_bin": "bin"})).contains("tex_bin"));
    assert!(refused(|v| v["latex"] = json!({"tex_bin": TEX_BIN, "max_runs": 9})).contains("max_runs"));
    assert!(refused(|v| v["run"] = json!("")).contains("run"));
}

// spec: EXT-273
#[test]
fn ext_273_the_recipe_travels_with_the_entry_and_the_candidates_with_a_set_that_is_none() {
    let b = build(|_| {}).unwrap();
    let r = b.recipe.as_ref().unwrap();
    assert_eq!((r.id.as_str(), r.signature.as_deref(), r.kinds.len(), r.copy.len()), ("tuda", Some("tudapub.cls"), 1, 1));
    let back: TemplatesBuild = serde_json::from_value(serde_json::to_value(&b).unwrap()).unwrap();
    assert_eq!(back, b);
    // the recipe is there exactly when the entry is, and it is the entry's
    assert!(refused(|v| {
        v.as_object_mut().unwrap().remove("recipe");
    })
    .contains("recipe"));
    assert!(refused(|v| v["recipe"] = recipe("other", None)).contains("recipe"));
    assert!(refused(|v| {
        v.as_object_mut().unwrap().remove("entry");
    })
    .contains("recipe"));
    // a set that is no entry may carry the recipes it is recognised from, each with a signature
    let discover = |known: Vec<Value>| {
        refused(move |v| {
            v.as_object_mut().unwrap().remove("entry");
            v.as_object_mut().unwrap().remove("recipe");
            v["known"] = json!(known.clone());
        })
    };
    let ok = build(|v| {
        v.as_object_mut().unwrap().remove("entry");
        v.as_object_mut().unwrap().remove("recipe");
        v["known"] = json!([recipe("tuda", Some("tudapub.cls"))]);
    })
    .unwrap();
    ok.validate().unwrap();
    assert!(discover(vec![recipe("tuda", None)]).contains("no signature"));
    assert!(discover((0..=MAX_RECIPES).map(|i| recipe(&format!("r{i}"), Some("a.cls"))).collect()).contains("known"));
    assert!(refused(|v| v["known"] = json!([recipe("tuda", Some("tudapub.cls"))])).contains("only for a set that is no entry"));
}

// spec: EXT-273
#[test]
fn ext_273_a_recipe_has_the_limits_of_the_catalogue_reader() {
    let change = |f: &dyn Fn(&mut Value)| {
        let mut r = recipe("tuda", Some("tudapub.cls"));
        f(&mut r);
        refused(|v| v["recipe"] = r.clone())
    };
    assert!(change(&|r| r["signature"] = json!("a/b.cls")).contains("signature"));
    assert!(change(&|r| r["logo_file"] = json!(".hidden")).contains("logo_file"));
    assert!(change(&|r| r["kinds"] = json!([["a/b", "x"]])).contains("kinds"));
    assert!(change(&|r| r["wrappers"] = json!([["w.sty", "a"], ["w.sty", "b"]])).contains("twice"));
    assert!(change(&|r| r["starters"] = json!((0..=MAX_RECIPE_PARTS).map(|i| [format!("s{i}.md"), "x".to_string()]).collect::<Vec<_>>())).contains("starters"));
    assert!(change(&|r| r["settings"] = json!("x".repeat(MAX_CATALOGUE_FILE_BYTES + 1))).contains("settings"));
    assert!(change(&|r| r["readme"] = json!("a\u{0}b")).contains("readme"));
    assert!(change(&|r| r["copy"] = json!([["../x", "tex/x"]])).contains("copy"));
    assert!(change(&|r| r["copy"] = json!([["a", "/tex/x"]])).contains("copy"));
    assert!(change(&|r| r["ins"] = json!(["tex\\x.ins"])).contains("ins"));
    assert!(change(&|r| r["packages"] = json!(vec!["p"; MAX_SET_PACKAGES + 1])).contains("packages"));
    assert!(change(&|r| r["accent"] = json!({"label": "", "options": []})).contains("accent"));
    assert!(change(&|r| r["accent"] = json!({"label": "C", "options": [["", "x"]]})).contains("accent"));
    assert!(change(&|r| r["bogus"] = json!(1)).contains("bogus"));
    // the texts of all recipes together stay below the line of the protocol
    let big = |id: &str| {
        let mut r = recipe(id, Some("a.cls"));
        r["readme"] = json!("x".repeat(MAX_CATALOGUE_FILE_BYTES));
        r
    };
    let many = refused(|v| {
        v.as_object_mut().unwrap().remove("entry");
        v.as_object_mut().unwrap().remove("recipe");
        v["known"] = json!([big("a"), big("b"), big("c")]);
    });
    assert!(many.contains("bytes of text"), "{many}");
}

// spec: EXT-273
#[test]
fn ext_273_a_broken_archive_is_a_failed_build_with_its_own_mark() {
    let r = TemplatesResult::broken("the zip file is damaged");
    r.validate().unwrap();
    assert!(r.broken_archive && r.outcome == EngineOutcome::Failed && r.set.is_none());
    let back: TemplatesResult = serde_json::from_value(serde_json::to_value(&r).unwrap()).unwrap();
    assert!(back.broken_archive);
    // the mark is not written for another failure, and an old answer without it reads
    assert!(serde_json::to_value(TemplatesResult::failed("no")).unwrap().get("broken_archive").is_none());
    assert!(!serde_json::from_value::<TemplatesResult>(json!({"outcome": "failed"})).unwrap().broken_archive);
    let mut done = TemplatesResult::done(summary());
    done.broken_archive = true;
    assert!(done.validate().unwrap_err().to_string().contains("broken_archive"));
}

// spec: EXT-273, EXT-274
#[test]
fn ext_273_the_rule_of_the_files_of_a_proposed_set() {
    for ok in ["set.toml", "settings.toml", "README.md", "tex/a.cls", "tex/sub/dir/b.sty", "kinds/pub.toml", "starters/thesis.md", "tex/.hidden"] {
        assert_eq!(check_set_file(ok), Ok(()), "{ok}");
    }
    let deep = format!("tex/{}x.sty", "d/".repeat(MAX_SET_DEPTH));
    for bad in [
        "",
        "/etc/passwd",
        "tex/../../x",
        "tex/./x",
        "tex//x",
        "tex/a\\b",
        "tex/c:/x",
        "tex/x\u{0}y",
        "tex/x\ny",
        "logo/x.pdf",
        "other/x",
        "tex",
        "set.toml/x",
        "evil.sh",
        "tex/trailing.",
        "tex/trailing ",
        "tex/evil.exe",
        "tex/dir/RUN.SH",
        deep.as_str(),
    ] {
        assert!(check_set_file(bad).is_err(), "{bad:?} must be refused");
    }
    assert!(check_set_file(&format!("tex/{}", "a".repeat(MAX_SET_PATH))).is_err());
}

// spec: EXT-273
#[test]
fn ext_273_a_result_is_valid_only_with_a_set_when_done() {
    TemplatesResult::done(summary()).validate().unwrap();
    for outcome in [EngineOutcome::Failed, EngineOutcome::Cancelled, EngineOutcome::Limit] {
        TemplatesResult::ended(outcome, "no").validate().unwrap();
    }
    let mut done_without = TemplatesResult::done(summary());
    done_without.set = None;
    assert!(done_without.validate().unwrap_err().to_string().contains("missing"));
    let mut failed_with = TemplatesResult::failed("no");
    failed_with.set = Some(summary());
    assert!(failed_with.validate().unwrap_err().to_string().contains("only for a done"));
    let other = TemplatesResult { outcome: EngineOutcome::Other("maybe".into()), diagnostics: vec![], set: None, broken_archive: false };
    assert!(other.validate().is_err());
    let mut missing = TemplatesResult::failed("no");
    missing.diagnostics[0].missing = Some("x.sty".into());
    assert!(missing.validate().is_err());
    let many = TemplatesResult { outcome: EngineOutcome::Failed, diagnostics: vec![TemplatesResult::failed("x").diagnostics[0].clone(); MAX_DIAGNOSTICS + 1], set: None, broken_archive: false };
    assert!(many.validate().is_err());
    // a field that is not listed is refused
    assert!(serde_json::from_value::<TemplatesResult>(json!({"outcome": "failed", "files": []})).is_err());
}

// spec: EXT-273
#[test]
fn ext_273_the_summary_of_a_set_has_bounds() {
    let change = |f: &dyn Fn(&mut SetSummary)| {
        let mut s = summary();
        f(&mut s);
        s.validate().unwrap_err().to_string()
    };
    assert!(change(&|s| s.id = "../x".into()).contains("set.id"));
    assert!(change(&|s| s.id = "UPPER".into()).contains("set.id"));
    assert!(change(&|s| s.name = String::new()).contains("set.name"));
    assert!(change(&|s| s.name = "a\nb".into()).contains("set.name"));
    assert!(change(&|s| s.kinds = vec!["k".into(); MAX_SET_KINDS + 1]).contains("kinds"));
    assert!(change(&|s| s.kinds = vec!["a/b".into()]).contains("kinds"));
    assert!(change(&|s| s.packages = vec!["p".into(); MAX_SET_PACKAGES + 1]).contains("packages"));
    assert!(change(&|s| s.files = MAX_SET_FILES as u32 + 1).contains("files"));
    assert!(change(&|s| s.bytes = MAX_SET_BYTES + 1).contains("files"));
}

// spec: EXT-273
#[test]
fn ext_273_the_texts_of_a_result_go_through_the_host_filter() {
    let mut r = TemplatesResult::done(summary());
    r.diagnostics.push(TemplatesResult::failed("see https://x.example").diagnostics.remove(0));
    let mapped = r.map_texts(|t| t.to_uppercase());
    assert_eq!(mapped.diagnostics[0].text, "SEE HTTPS://X.EXAMPLE");
    let set = mapped.set.unwrap();
    assert_eq!((set.name.as_str(), set.version.as_deref(), set.packages[0].as_str()), ("TU DARMSTADT", Some("4.06"), "SETSPACE"));
    assert_eq!(set.id, "tuda", "ids are checked, not filtered");
}
