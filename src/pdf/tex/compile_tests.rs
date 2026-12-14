//! The compile of the TeX export (TEX-004, EXT-267): what the export hands to the LaTeX add-on and what comes back. The run loop (the passes, biber, the log read into problems, the
//! private font cache) is the add-on's and is tested in its crate (`crates/shale-addon-latex/src/compile_tests.rs`, `log_tests.rs`); this file has the failure a person is shown, the
//! log kept for a failure that does not come again, the add-on that is not ready, the fake TeX the window tests stand on ([`fake`]), and the compile of the container's LuaLaTeX through
//! the add-on in process (`tests/tex-env/`, ignored unless asked for: `cargo test -- --ignored tex_env`).

use super::addon::{Compiler, Job, Slot};
use super::compile::*;
use super::engine::{Engine, Kind};
use std::path::{Path, PathBuf};

/// What the font loading says in the install that failed once (#362): the problem is read from the log by the add-on, and the host knows it as a font that was not loadable.
fn font_not_loadable() -> Problem {
    Problem {
        message: "Font \\TU/lmr/m/n/10.95=[lmroman10-regular]:+tlig; not loadable: Metric (TFM) file or installed font not found.".into(),
        file: Some("koma-script/scrsize11pt.clo".into()),
        line: Some(100),
        missing: None,
    }
}

// spec: TEX-004
#[test]
fn a_font_that_cannot_be_loaded_is_a_font_problem_with_a_plain_words_line_and_a_missing_font_is_not() {
    let p = font_not_loadable();
    assert!(p.is_font_loading(), "{p:?}");
    let e = CompileError { headline: "LuaLaTeX stopped with an error".into(), problems: vec![p], log_tail: String::new() };
    assert!(e.font_problem());
    let shown = e.to_string();
    assert!(shown.contains("lmroman10-regular") && shown.ends_with(FONT_HINT), "{shown}");
    assert!(FONT_HINT.contains("font names database") && FONT_HINT.contains("luaotfload-tool --update --force"));
    let metric = Problem { message: "Package luaotfload Error: Metric data not found".into(), file: None, line: None, missing: None };
    assert!(metric.is_font_loading(), "the other wording of a font that is there but cannot be used");
    let absent = Problem { message: "Package fontspec Error: The font \"Foo\" cannot be found.".into(), file: Some("./main.tex".into()), line: Some(9), missing: None };
    let missing = CompileError { headline: "x".into(), problems: vec![absent], log_tail: String::new() };
    assert!(!missing.font_problem() && !missing.to_string().contains("font names database"), "a font that does not exist is another problem: {missing}");
}

// spec: TEX-004
#[test]
fn a_problem_says_its_file_and_line_and_a_missing_file_as_a_package_a_class_or_a_file() {
    let at = |file: &str| Problem { message: "m".into(), file: Some(file.into()), line: Some(12), missing: None };
    assert_eq!(at("./main.tex").text(), "main.tex:12: m", "the folder TeX names is left out");
    assert_eq!(Problem { message: "File `foo.sty' not found.".into(), file: None, line: None, missing: Some("foo.sty".into()) }.text(), "package foo is missing");
    assert_eq!(Problem { missing: Some("foo.cls".into()), ..at("main.tex") }.text(), "main.tex:12: class foo is missing");
    assert_eq!(Problem { missing: Some("logo.pdf".into()), ..at("main.tex") }.text(), "main.tex:12: file logo.pdf is missing");
    assert_eq!(super::engine::package_of_file("geometry.sty"), Some("geometry"), "a missing file leads to the package of the list that brings it (TEX-052)");
}

// spec: TEX-004
#[test]
fn the_main_file_name_cannot_be_a_command() {
    for bad in ["-main.tex", "\\main.tex", ".tex", "a b.tex", "a/b.tex", "main.pdf", "x;y.tex", "..tex"] {
        assert!(!valid_main_name(bad), "{bad}");
    }
    assert!(valid_main_name("main.tex") && valid_main_name("test-page_1.tex"));
}

// spec: TEX-004
#[test]
fn the_separator_of_the_search_path_is_the_one_of_the_system() {
    assert_eq!(SEARCH_PATH_SEP, if cfg!(windows) { ';' } else { ':' });
}

// spec: EXT-267
#[test]
fn ext_267_a_compile_with_no_compiler_says_the_add_on_is_not_ready_and_a_compiler_is_taken_once() {
    struct Once;
    impl Compiler for Once {
        fn compile(self: Box<Self>, job: &Job<'_>) -> Result<CompileOutput, CompileError> {
            Ok(CompileOutput { pdf: job.source.as_bytes().to_vec(), runs: 1, font_cache_built: false, warnings: vec![] })
        }
    }
    let opts = Options::default();
    let job = Job { source: "\\documentclass{article}", files: &[], set: None, placeholder_logo: None, opts: &opts };
    let e = compile(&job).unwrap_err();
    assert_eq!(e.headline, NO_COMPILER, "no compiler, nothing is started");
    let opts = Options { compiler: Slot::new(Once), ..Options::default() };
    // (the options of an export are cloned: the first to take the compiler gets it)
    let again = opts.clone();
    let job = Job { source: "\\documentclass{article}", files: &[], set: None, placeholder_logo: None, opts: &opts };
    assert_eq!(compile(&job).unwrap().pdf, b"\\documentclass{article}");
    let job = Job { opts: &again, ..job };
    assert_eq!(compile(&job).unwrap_err().headline, NO_COMPILER, "a compiler is used once");
}

// spec: TEX-004
#[test]
fn the_log_of_a_failed_compile_is_kept_under_a_unique_name_and_a_folder_that_cannot_be_made_keeps_nothing() {
    let root = test_dir::TestDir::new("failed-logs");
    let folder = root.join("kept").join("logs");
    keep_failed_log(&folder, "the whole log\n");
    keep_failed_log(&folder, "the whole log\n");
    let mut names: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names.len(), 2, "two failures, two files: {names:?}");
    assert!(names.iter().all(|n| n.starts_with(&format!("{}-", std::process::id())) && n.ends_with("-main.log")), "{names:?}");
    assert_eq!(std::fs::read_to_string(folder.join(&names[0])).unwrap(), "the whole log\n");
    // a folder that cannot be made: nothing, and no panic
    keep_failed_log(&root.join("kept").join("logs").join(&names[0]).join("sub"), "x");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
}

#[cfg(unix)]
pub(crate) mod fake {
    use super::*;
    use std::time::{Duration, Instant};

    /// A folder with a fake `lualatex` and `biber`, and the state they keep in `state/`.
    pub struct Fake {
        pub dir: test_dir::TestDir,
    }

    /// An executable script `name` in `dir` that can be started at once (`test_exec::write_script`).
    pub fn script(dir: &Path, name: &str, body: &str) {
        crate::test_exec::write_script(&dir.join(name), &format!("#!/bin/sh\n{body}\n"));
    }

    /// A held engine (`hold`) must not outlive its test, also when the test fails (that keeps the folder).
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::write(self.state().join("stop"), "");
        }
    }

    impl Fake {
        pub fn new(tag: &str) -> Fake {
            let dir = test_dir::TestDir::new(&format!("fake-tex-{tag}"));
            std::fs::create_dir_all(dir.join("state")).unwrap();
            Fake { dir }
        }

        pub fn state(&self) -> PathBuf {
            self.dir.join("state")
        }

        /// A LuaLaTeX that counts its runs, records its command line, environment and folder, copies
        /// `log.<n>` (or `log.last`) of the state folder to the log, keeps the `main.tex` it was run on as `main.<n>`, stops with the code of `exit.<n>` (or `exit`) when there is one, and makes a PDF.
        pub fn lualatex(&self) {
            let st = self.state();
            script(
                &self.dir.join("bin"),
                "lualatex",
                &format!(
                    r#"S='{}'
n=$(cat "$S/count" 2>/dev/null || echo 0); n=$((n+1)); echo $n > "$S/count"
echo "$@" > "$S/args"; pwd > "$S/pwd"; env > "$S/env"
for a; do last=$a; done
stem=${{last%.tex}}
if [ -f "$S/log.$n" ]; then cp "$S/log.$n" "$stem.log"; else cp "$S/log.last" "$stem.log"; fi
cp "$last" "$S/main.$n"
if [ -f "$S/exit.$n" ]; then exit $(cat "$S/exit.$n"); fi
if [ -f "$S/exit" ]; then exit $(cat "$S/exit"); fi
echo '%PDF-1.5 fake' > "$stem.pdf"
if [ -f "$S/bcf" ]; then cp "$S/bcf" "$stem.bcf"; fi
if [ -f "$S/toc.$n" ]; then cp "$S/toc.$n" "$stem.toc"; fi"#,
                    st.display()
                ),
            );
        }

        /// Make LuaLaTeX wait until the returned file exists and then do what it did before, so a
        /// compile runs (and is listed as a task) as long as the test wants.
        pub fn hold(&self) -> PathBuf {
            let gate = self.state().join("gate");
            let bin = self.dir.join("bin");
            std::fs::rename(bin.join("lualatex"), bin.join("lualatex.real")).unwrap();
            // it waits for the gate, and gives up when the test is over: `stop` (written when the `Fake` is
            // dropped, also on a panic, which keeps the folder), the state folder gone, or half a minute (DEV-056)
            let st = self.state();
            script(
                &bin,
                "lualatex",
                &format!(
                    "n=0\nwhile [ ! -e '{gate}' ]; do\n  if [ -e '{st}/stop' ] || [ ! -d '{st}' ] || [ $n -ge 1500 ]; then exit 1; fi\n  sleep 0.02; n=$((n+1))\ndone\nexec \"$(dirname \"$0\")/lualatex.real\" \"$@\"",
                    gate = gate.display(),
                    st = st.display()
                ),
            );
            gate
        }

        pub fn biber(&self, exit: i32, output: &str) {
            let st = self.state();
            script(&self.dir.join("bin"), "biber", &format!("echo \"$@\" >> '{0}/biber.calls'\ncat <<'EOF' | tee \"$1.blg\"\n{1}\nEOF\nexit {2}", st.display(), output, exit));
        }

        pub fn put(&self, name: &str, text: &str) {
            std::fs::write(self.state().join(name), text).unwrap();
        }

        pub fn get(&self, name: &str) -> String {
            std::fs::read_to_string(self.state().join(name)).unwrap_or_default()
        }

        pub fn engine(&self) -> Engine {
            Engine::new(Kind::System, self.dir.join("bin"))
        }
    }

    // spec: DEV-056
    #[test]
    fn dev_056_a_held_fake_engine_ends_with_its_test_also_when_the_test_fails() {
        let child = std::sync::Mutex::new(None);
        let folder = std::sync::Mutex::new(PathBuf::new());
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let f = Fake::new("hold-ends");
            *folder.lock().unwrap() = f.dir.path().to_path_buf();
            f.lualatex();
            let _gate = f.hold();
            *child.lock().unwrap() = Some(std::process::Command::new(f.dir.join("bin/lualatex")).arg("main.tex").spawn().unwrap());
            // the test fails before it opens the gate; a failed test keeps its folder, which is where the old script waited for ever
            panic!("the test fails");
        }));
        assert!(failed.is_err());
        let mut child = child.lock().unwrap().take().expect("the engine was started");
        let until = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let status = child.try_wait().unwrap();
        if status.is_none() {
            let _ = child.kill();
        }
        // the failed test kept its folder (DEV-052), this one is meant to fail
        let _ = std::fs::remove_dir_all(&*folder.lock().unwrap());
        assert!(status.is_some(), "the fake engine is still running after its test");
    }
}

// ---------------------------------------------------------------- the real LuaLaTeX (container)

/// The real LuaLaTeX of the image `shale-tex-env`: every program runs through
/// `tests/tex-env/tex-env.sh exec <work folder> --`.
pub(super) fn container_engine(work: &Path) -> Engine {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tex-env/tex-env.sh");
    let mut e = Engine::new(Kind::System, PathBuf::new());
    e.wrapper = vec!["sh".into(), script.to_string_lossy().into_owned(), "exec".into(), work.to_string_lossy().into_owned(), "--".into()];
    e
}

/// Compile a document in the container through the LaTeX add-on in process: its folders are made below the mounted root, where the wrapper can see them.
fn container_compile(files: &[(&str, &[u8])], main: &str, opts: &Options) -> Result<CompileOutput, CompileError> {
    let root = super::sets_env_tests::mounted_root();
    let compiler = super::test_addon::compiler(&root, &container_engine(&root));
    compile(&Job { source: main, files, set: None, placeholder_logo: None, opts: &Options { compiler, ..opts.clone() } })
}

// spec: TEX-004, TEX-020
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_small_article_compiles_to_a_pdf_through_the_add_on() {
    crate::env_lock::hold();
    let out = container_compile(&[], "\\documentclass{article}\n\\begin{document}\nHello \\LaTeX.\n\\end{document}\n", &Options::default()).unwrap_or_else(|e| panic!("{e}\n{}", e.log_tail));
    assert!(out.pdf.starts_with(b"%PDF"), "a PDF");
    assert_eq!(out.runs, 1);
    assert!(!out.font_cache_built, "the image has the font names database (#327)");
}

// spec: TEX-004
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_missing_package_is_reported_as_missing_with_the_file_that_leads_to_its_package() {
    crate::env_lock::hold();
    let e = container_compile(&[], "\\documentclass{article}\n\\usepackage{nosuchpackage}\n\\begin{document}x\\end{document}\n", &Options::default()).unwrap_err();
    assert_eq!(e.problems.iter().map(Problem::text).collect::<Vec<_>>(), ["package nosuchpackage is missing"], "{e}\n{}", e.log_tail);
    assert_eq!(e.problems[0].missing.as_deref(), Some("nosuchpackage.sty"));
}

// spec: TEX-004
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_tex_error_has_file_and_line() {
    crate::env_lock::hold();
    let e = container_compile(&[], "\\documentclass{article}\n\\begin{document}\nfine\n\\nosuchmacro\n\\end{document}\n", &Options::default()).unwrap_err();
    let p = &e.problems[0];
    assert_eq!((p.file.as_deref().map(|f| f.trim_start_matches("./")), p.line, p.message.as_str()), (Some("main.tex"), Some(4), "Undefined control sequence."), "{e}");
    assert!(!e.log_tail.is_empty(), "the end of the log comes with it");
}

// spec: TEX-004, TEX-043
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_the_test_document_runs_biber_and_resolves_the_citation() {
    crate::env_lock::hold();
    let root = super::sets_env_tests::mounted_root();
    let compiler = super::test_addon::compiler(&root, &container_engine(&root));
    let out = compile_test_document(compiler).unwrap_or_else(|e| panic!("{e}\n{}", e.log_tail));
    assert!(out.runs >= 2, "LuaLaTeX, biber, LuaLaTeX: {} runs", out.runs);
    assert!(!out.font_cache_built, "the image has the font names database, a fresh container does not build it (#327)");
}

// spec: TEX-043
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_bibliography_file_is_linked_and_the_citation_and_the_section_reference_are_resolved() {
    crate::env_lock::hold();
    let tex = "\\documentclass{article}\n\\usepackage[backend=biber]{biblatex}\n\\addbibresource{lit.bib}\n\\begin{document}\n\\section{Intro}\\label{sec:intro}\nAs Lovelace showed \\autocite{shale}, see Section~\\ref{sec:intro}.\n\\printbibliography\n\\end{document}\n";
    let bib = test_dir::TestDir::new("tex-env-bib");
    std::fs::write(bib.join("lit.bib"), TEST_BIB).unwrap();
    let opts = Options { bib_files: vec![bib.join("lit.bib")], ..Options::default() };
    let out = container_compile(&[], tex, &opts).unwrap_or_else(|e| panic!("{e}\n{}", e.log_tail));
    assert!((3..=4).contains(&out.runs), "LuaLaTeX, biber, LuaLaTeX, LuaLaTeX: {} runs", out.runs);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let text = super::pdf_text::squashed(out.pdf);
    assert!(text.contains("[1]") && text.contains("Section1"), "the citation and the section number are resolved: {text}");
    assert!(text.contains("Lovelace") && text.contains("Notes"), "the bibliography entry is printed: {text}");
    assert!(!text.contains("??") && !text.contains("Rerun"), "{text}");
}

// spec: TEX-004
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_document_that_writes_outside_its_folder_is_refused_and_write18_runs_nothing() {
    crate::env_lock::hold();
    let escape = "\\documentclass{article}\n\\begin{document}\n\\immediate\\openout3=../escaped.txt\n\\immediate\\write3{x}\n\\end{document}\n";
    let e = container_compile(&[], escape, &Options::default()).unwrap_err();
    assert!(e.problems.iter().any(|p| p.message.contains("can't write on file")), "{e}");
    assert!(!std::env::temp_dir().join("escaped.txt").exists());
    // \write18 only prints the command instead of running it: the document compiles and the file is not made
    let shell = "\\documentclass{article}\n\\begin{document}\n\\immediate\\write18{touch hacked.txt}\nok\n\\end{document}\n";
    container_compile(&[], shell, &Options::default()).unwrap_or_else(|e| panic!("{e}\n{}", e.log_tail));
}
