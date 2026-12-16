//! Tests against the real LuaLaTeX and biber of the container environment (`tests/tex-env/`, TEX-020, EXT-277): the helper's compile with its own
//! `StdPrograms`, started through wrapper scripts that run each program in the image. They are ignored unless asked for, because they need the image:
//!
//! ```text
//! tests/tex-env/tex-env.sh build
//! cargo test -- --ignored tex_env
//! ```
//!
//! The names start with `tex_env`, so the filter of `.forgejo/scripts/env-tests.sh` (`cargo test -- --ignored tex_env`) runs them with the host's. Each
//! test folder holds `in`, `out`, `scratch` and `bin`; `tex-env.sh exec` mounts the whole folder at the same path, takes the machine-wide lock of the
//! stacks itself, and passes `TEXINPUTS`, `BIBINPUTS`, `openout_any` and `max_print_line` on.

#![cfg(unix)]

use crate::compile::compile;
use crate::confine;
use crate::runner::StdPrograms;
use shale_source_protocol::{EngineAccepts, EngineCompile, EngineLimits, EngineOutcome, EngineResult, LatexOptions, Programs, LOG_FILE, OUT_FILE};
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use test_dir::TestDir;

fn tex_env_sh() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tests").join("tex-env").join("tex-env.sh")
}

/// A test folder with a document `main.tex` and the wrapper scripts of the programs.
fn folder(tag: &str, main: &str) -> TestDir {
    let d = TestDir::new(&format!("latex-env-{tag}"));
    for name in ["in", "out", "bin"] {
        std::fs::create_dir_all(d.join(name)).unwrap();
    }
    std::fs::write(d.join("in").join("main.tex"), main).unwrap();
    for program in ["lualatex", "biber", "kpsewhich"] {
        // the helper cleans the environment: podman needs to find its runtime folder again
        // the helper's runner cleans the environment, which also drops the token of the machine-wide lock of the stacks (tests/env-lock.sh) that a
        // holder above this test (env-tests.sh) exports: without it `tex-env.sh exec` waits for that very holder for ever. So the script names it.
        let token = std::env::var("SHALE_ENV_LOCK_TOKEN").map(|t| format!("SHALE_ENV_LOCK_TOKEN='{t}'\nexport SHALE_ENV_LOCK_TOKEN\n")).unwrap_or_default();
        let lock_file = std::env::var("SHALE_ENV_LOCK_FILE").map(|f| format!("SHALE_ENV_LOCK_FILE='{f}'\nexport SHALE_ENV_LOCK_FILE\n")).unwrap_or_default();
        let script = format!("#!/bin/sh\nXDG_RUNTIME_DIR=${{XDG_RUNTIME_DIR:-/run/user/$(id -u)}}\nexport XDG_RUNTIME_DIR\n{token}{lock_file}exec sh '{}' exec '{}' -- {program} \"$@\"\n", tex_env_sh().display(), d.display());
        let path = d.join("bin").join(program);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    d
}

fn request(d: &TestDir) -> EngineCompile {
    let path = |name: &str| d.join(name).to_str().unwrap().to_string();
    let mut req = EngineCompile::new("run-env", "latex", "main.tex", &path("in"), &path("out"), &EngineLimits { wall_seconds: 600, max_pages: 2000, max_bytes: 1 << 29 });
    req.scratch_dir = Some(path("scratch"));
    req.latex = Some(LatexOptions::new(&path("bin")));
    req
}

fn run(d: &TestDir) -> EngineResult {
    let req = request(d);
    let cancel = Arc::new(AtomicBool::new(false));
    let programs = StdPrograms::new(&req.latex.as_ref().unwrap().tex_bin);
    let result = compile(&req, cancel, &programs);
    result.validate_for(&EngineAccepts::Latex).unwrap();
    result
}

// spec: EXT-277, TEX-020
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_small_article_compiles_to_a_pdf_with_its_log() {
    let d = folder("article", "\\documentclass{article}\n\\begin{document}\nHello \\LaTeX.\n\\end{document}\n");
    let r = run(&d);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert_eq!((r.runs, r.pages, r.font_cache_built), (Some(1), Some(1), Some(false)));
    assert!(std::fs::read(d.join("out").join(OUT_FILE)).unwrap().starts_with(b"%PDF"));
    assert!(std::fs::read_to_string(d.join("out").join(LOG_FILE)).unwrap().contains("Output written on main.pdf"));
}

// spec: EXT-277
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_missing_package_is_a_diagnostic_with_missing_set() {
    let d = folder("missing", "\\documentclass{article}\n\\usepackage{nosuchpackage}\n\\begin{document}x\\end{document}\n");
    let r = run(&d);
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(r.diagnostics.iter().any(|x| x.missing.as_deref() == Some("nosuchpackage.sty") && x.text == "package nosuchpackage is missing"), "{:?}", r.diagnostics);
    assert!(!d.join("out").join(OUT_FILE).exists() && d.join("out").join(LOG_FILE).is_file());
}

// spec: EXT-277
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_tex_error_has_file_and_line() {
    let d = folder("error", "\\documentclass{article}\n\\begin{document}\nfine\n\\nosuchmacro\n\\end{document}\n");
    let r = run(&d);
    assert_eq!(r.outcome, EngineOutcome::Failed);
    let e = r.diagnostics.iter().find(|x| x.line.is_some()).expect("an error with a line");
    assert_eq!((e.file.as_deref(), e.line, e.text.as_str()), (Some("main.tex"), Some(4), "Undefined control sequence."));
}

// spec: EXT-277
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_document_with_biblatex_runs_biber_and_resolves_the_citation() {
    let tex = "\\documentclass{article}\n\\usepackage[backend=biber]{biblatex}\n\\addbibresource{lit.bib}\n\\begin{document}\n\\section{Intro}\\label{sec:intro}\nAs Lovelace showed \\autocite{shale}, see Section~\\ref{sec:intro}.\n\\printbibliography\n\\end{document}\n";
    let d = folder("biber", tex);
    std::fs::write(d.join("in").join("lit.bib"), "@book{shale,\n  author = {Lovelace, Ada},\n  title = {Notes},\n  year = {1843},\n}\n").unwrap();
    let r = run(&d);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert!(matches!(r.runs, Some(3) | Some(4)), "LuaLaTeX, biber, LuaLaTeX, LuaLaTeX: {:?} runs", r.runs);
    assert!(r.diagnostics.is_empty(), "{:?}", r.diagnostics);
}

// spec: EXT-276
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_template_set_folder_of_the_input_folder_is_on_the_search_path() {
    let d = folder("set", "\\documentclass{article}\n\\usepackage{spacey}\n\\begin{document}\\spacey\n\\end{document}\n");
    std::fs::create_dir_all(d.join("in").join("set").join("tex")).unwrap();
    std::fs::write(d.join("in").join("set").join("tex").join("spacey.sty"), "\\ProvidesPackage{spacey}\\newcommand\\spacey{ok}").unwrap();
    let r = run(&d);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
}

// spec: EXT-277
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_write18_stays_disabled_and_output_stays_in_the_scratch_folder() {
    // \write18 only prints the command instead of running it
    let d = folder("write18", "\\documentclass{article}\n\\begin{document}\n\\immediate\\write18{touch hacked.txt}\nok\n\\end{document}\n");
    assert_eq!(run(&d).outcome, EngineOutcome::Done);
    assert!(!d.join("scratch").join("hacked.txt").exists(), "\\write18 did not run a command");
    // a document that writes into the parent folder is refused by the engine, and the refusal is in the diagnostics
    let escape = "\\documentclass{article}\n\\begin{document}\n\\immediate\\openout3=../escaped.txt\n\\immediate\\write3{x}\n\\end{document}\n";
    let d = folder("escape", escape);
    let r = run(&d);
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(r.diagnostics.iter().any(|x| x.text.contains("can't write on file")), "{:?}", r.diagnostics);
    assert!(!d.join("escaped.txt").exists());
}

// spec: TEX-112
// spec: EXT-277
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_tex_112_docstrip_runs_in_a_read_only_container_with_a_private_font_cache() {
    // the folder the container mounts writable: the sources and the scratch folder of docstrip are in it, nothing else is writable
    let d = TestDir::new("latex-env-docstrip-ro");
    let (src, scratch, bin) = (d.join("src"), d.join("scratch"), d.join("bin"));
    for dir in [&src, &scratch, &bin] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for program in ["lualatex", "kpsewhich"] {
        let script = format!("#!/bin/sh\nXDG_RUNTIME_DIR=${{XDG_RUNTIME_DIR:-/run/user/$(id -u)}}\nexport XDG_RUNTIME_DIR\nexec sh '{}' exec-ro '{}' -- {program} \"$@\"\n", tex_env_sh().display(), d.display());
        let path = bin.join(program);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(src.join("t.ins"), "\\input docstrip.tex\n\\keepsilent\n\\generate{\\file{t.sty}{\\from{t.dtx}{package}}}\n\\endbatchfile\n").unwrap();
    std::fs::write(src.join("t.dtx"), "% \\iffalse\n%<*package>\n\\ProvidesPackage{t}[2026/01/01 test]\n%</package>\n% \\fi\n").unwrap();
    let bin_text = bin.to_str().unwrap();
    let programs = StdPrograms::new(bin_text);
    let cancel = AtomicBool::new(false);
    let opts = LatexOptions::new(bin_text);
    let mut env = confine::prepare(&programs, &scratch.join("docstrip"), &opts, OsString::new(), OsString::new(), &cancel).unwrap();
    env.retain(|(k, _)| k != "TEXINPUTS" && k != "BIBINPUTS");
    let args: Vec<OsString> = ["-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", "t.ins"].map(OsString::from).to_vec();
    let ran = programs.run("lualatex", &args, &src, &env, std::time::Duration::from_secs(600), &cancel).unwrap();
    assert!(ran.success(), "docstrip failed in the read-only container: {ran:?}");
    let sty = std::fs::read_to_string(src.join("t.sty")).expect("docstrip made t.sty");
    assert!(sty.contains("\\ProvidesPackage{t}"), "{sty}");
    assert!(scratch.join("docstrip").join("texmf-var").is_dir() && scratch.join("docstrip").join("tmp").is_dir(), "the private folders were made");
}
