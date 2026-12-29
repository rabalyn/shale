//! The LaTeX export's engine, from the add-ons' side (EXT-267 to EXT-280, ADR-0078, #1239): the export (`pdf::tex`) hands a prepared [`Job`] to a `Compiler` and a [`BuildRun`] to a
//! `Builder` and does not know the add-ons; this is what they are made of, one ticket of the installed LaTeX add-on each (`extension::engine`), as `typst_engine` is for Typst. A compile
//! puts the files into the read-only input folder of the ticket (EXT-276: `main.tex`, the pictures and fonts the writer made, the `.bib` files as links, the template set as
//! `set/tex` and `set/logo`, the placeholder logo), has the add-on compile it, and turns what comes back into what the export has always had: a PDF with its warnings, or the problems
//! of the log. A template set is built from the archive or the folder the host fetched (EXT-273). The window and the command line make the [`LatexAddon`] where the add-ons are.

use crate::busy::Cancel;
use crate::extension::app::AddonsApp;
use crate::extension::engine::call::{latex_source, LatexSource, Run, Ticket};
use crate::extension::engine::catalog::Missing;
use crate::extension::engine::folder::InputFolder;
use crate::extension::engine::run::EngineError;
use crate::extension::engine::templates::TemplatesRun;
use crate::pdf::export_dialog::EngineNote;
use crate::pdf::tex::addon::{not_installed, Addon, BuildError, BuildInput, BuildRun, Builder, Compiler, Job, LatexAddon, Proposed, Ready, Slot, ARCHIVE_NAME};
use crate::pdf::tex::compile::{keep_failed_log, CompileError, CompileOutput, Problem, FAILED_LOGS_VAR};
use crate::pdf::tex::confine::{ensure_font_names, latex_options_with};
use crate::pdf::tex::engine::{managed_root, Engine as Tex};
use crate::work_dir::WorkDir;
use shale_source_protocol::{DiagnosticLevel, LatexOptions, TaskProgress, TemplateInput, INPUT_FOLDER, MAIN_LATEX, MAX_LATEX_RUNS, MAX_RUN_SECONDS};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How many lines of the log a failure carries.
const TAIL_LINES: usize = 40;

/// The installed LaTeX add-on: what the window keeps and the jobs use.
struct Installed(LatexSource);

/// The LaTeX add-on that is installed and switched on, or the note that says why not (EXT-275). Made where the add-ons are; runs no program and reads no file.
pub fn addon(addons: &AddonsApp, enabled: &[String]) -> Ready {
    match latex_source(addons, enabled) {
        Ok(source) => Ok(Arc::new(Installed(source)) as Addon),
        Err(missing) => Err(note_of(&missing)),
    }
}

/// What the note says of a missing engine add-on, with the button that opens its page (EXT-187, EXT-275).
pub fn note_of(missing: &Missing) -> EngineNote {
    match missing {
        Missing::NotInstalled => not_installed(),
        Missing::Off { addon, addon_name } => EngineNote { addon: addon.clone(), name: addon_name.clone(), off: true },
    }
}

/// The folder a build is told the TeX programs are in when no TeX was found: where the managed TeX Live would be. A set that needs no docstrip does not start a program, and one
/// that does says it could not.
fn no_tex_bin(data_root: &Path) -> String {
    managed_root(data_root).join("bin").to_string_lossy().into_owned()
}

impl LatexAddon for Installed {
    fn compiler(&self, tex: &Tex) -> Result<Slot, String> {
        let latex = latex_options_with(tex, &tex.tex_trees, std::env::var_os("PATH").as_deref())?;
        let ticket = self.0.ticket(latex).map_err(|e| e.to_string())?;
        Ok(compiler_of(ticket, tex.clone()))
    }

    fn builder(&self, tex: Option<&Tex>) -> Result<Box<dyn Builder>, String> {
        let named = tex.map(|t| latex_options_with(t, &t.tex_trees, std::env::var_os("PATH").as_deref()));
        let latex = match named {
            Some(Ok(latex)) => latex,
            _ => LatexOptions::new(&no_tex_bin(self.0.data_root())),
        };
        let ticket = self.0.ticket(latex).map_err(|e| e.to_string())?;
        Ok(builder_of(ticket))
    }
}

/// The compiler of one ticket of a `latex` engine, with the TeX it compiles for (its font names database is looked after before the run, EXT-280).
pub fn compiler_of(ticket: Ticket, tex: Tex) -> Slot {
    Slot::new(AddonCompiler { ticket, tex })
}

/// The builder of one ticket of a `latex` engine.
pub fn builder_of(ticket: Ticket) -> Box<dyn Builder> {
    Box::new(AddonBuilder(ticket))
}

struct AddonCompiler {
    ticket: Ticket,
    tex: Tex,
}

/// The input folder of the job, filled (EXT-276): `main.tex`, the files, the `.bib` files as links, the template set as `set/tex` and `set/logo`, and the placeholder logo.
pub fn fill(folder: &mut InputFolder, job: &Job<'_>) -> Result<(), String> {
    folder.put_text(MAIN_LATEX, job.source.as_bytes())?;
    for (name, bytes) in job.files {
        folder.put_text(name, bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    for bib in &job.opts.bib_files {
        let name = bib.file_name().and_then(|n| n.to_str()).filter(|n| n.ends_with(".bib") && !n.starts_with(['-', '.']));
        let name = name.ok_or_else(|| format!("the bibliography {} has no usable file name", bib.display()))?;
        folder.put_file(name, bib).map_err(|e| format!("the bibliography {}: {e}", bib.display()))?;
    }
    if let Some(set) = &job.set {
        folder.put_tree("set/tex", &set.tex)?;
        if let Some(logo) = &set.logo {
            folder.put_tree("set/logo", logo)?;
        }
    }
    if let Some((name, bytes)) = &job.placeholder_logo {
        folder.put_text(name, bytes).map_err(|e| format!("the placeholder logo: {e}"))?;
    }
    Ok(())
}

/// [`fill`] as one state of the vault the set is in (DATA-040), on the worker thread: the folder is filled again when a sync or another holder of the files may have
/// changed them meanwhile. A compile against no set reads nothing of a vault.
fn fill_one_state(folder: &mut InputFolder, job: &Job<'_>, cancel: &Cancel) -> Result<(), String> {
    let Some(set) = &job.set else { return fill(folder, job) };
    crate::one_state::read(&set.vault, crate::one_state::Side::Window, &|| cancel.is_cancelled(), &|| {}, || {
        folder.clear()?;
        fill(folder, job)
    })
}

/// The last lines of a log.
fn tail_of(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n")
}

/// The folder the debug setting `SHALE_TEX_FAILED_LOGS` names, when it names one.
fn failed_logs_folder() -> Option<PathBuf> {
    std::env::var_os(FAILED_LOGS_VAR).filter(|f| !f.is_empty()).map(PathBuf::from)
}

/// The failure a person is told of: the headline and the problems the helper read from the log (a file TeX could not find leads to the offer of its package, TEX-052), and the end
/// of the log. After a failure the whole log is kept when `SHALE_TEX_FAILED_LOGS` names a folder (#327).
fn failure(e: EngineError) -> CompileError {
    match e {
        EngineError::Failed { message, diagnostics, log } => {
            if let (Some(folder), Some(log)) = (failed_logs_folder(), log.as_deref()) {
                keep_failed_log(&folder, log);
            }
            // (the first error of the helper is the headline)
            let mut errors: Vec<_> = diagnostics.into_iter().filter(|d| d.level == DiagnosticLevel::Error).collect();
            if errors.first().is_some_and(|d| d.text == message) {
                errors.remove(0);
            }
            let problems = errors.into_iter().map(|d| Problem { message: d.text, file: d.file, line: d.line, missing: d.missing }).collect();
            CompileError { headline: message, problems, log_tail: log.as_deref().map(tail_of).unwrap_or_default() }
        }
        EngineError::Cancelled => CompileError::said("the compile was cancelled"),
        other => CompileError::said(other.to_string()),
    }
}

impl Compiler for AddonCompiler {
    fn compile(self: Box<Self>, job: &Job<'_>) -> Result<CompileOutput, CompileError> {
        let AddonCompiler { mut ticket, tex } = *self;
        let opts = job.opts;
        // the database of the font names is built here, where the TeX tree may be written (the helper's sandbox keeps it read-only, EXT-269, EXT-280)
        if let Ok(work) = WorkDir::new() {
            ensure_font_names(&tex, work.path(), opts.cancel.as_deref());
        }
        let cancel = Cancel::from(opts.cancel.clone().unwrap_or_default());
        tracing::info_span!("flow.tex_export.stage", peer = "disk").in_scope(|| fill_one_state(ticket.folder(), job, &cancel)).map_err(|e| CompileError::said(format!("The files of the compile could not be put together ({e})")))?;
        let prepared = ticket.folder().prepared();
        tracing::info!(linked = prepared.linked, copied = prepared.copied, bytes_copied = prepared.bytes_copied, written = prepared.written, "latex input folder");
        if let Some(latex) = ticket.latex_mut() {
            latex.max_runs = Some(u8::try_from(opts.max_runs.clamp(1, u32::from(MAX_LATEX_RUNS))).unwrap_or(MAX_LATEX_RUNS));
            latex.run_seconds = Some(opts.timeout.as_secs().clamp(1, MAX_RUN_SECONDS));
            latex.font_overrides = opts.fonts.iter().map(|f| f.line.clone()).collect();
        }
        let progress = |p: &TaskProgress| {
            if let (Some(labeller), Some(step)) = (&opts.progress, &p.step) {
                labeller.step(step);
            }
        };
        let done = ticket.compile(Run { cancel: &cancel, progress: &progress, options: Default::default() }).map_err(failure)?;
        let warnings = done.diagnostics.into_iter().filter(|d| d.level == DiagnosticLevel::Warning).map(|d| d.text).collect();
        Ok(CompileOutput { pdf: done.pdf, runs: u32::from(done.runs.unwrap_or(1)), font_cache_built: done.font_cache_built.unwrap_or(false), warnings })
    }
}

struct AddonBuilder(Ticket);

impl Builder for AddonBuilder {
    fn build(self: Box<Self>, run: BuildRun, cancel: &Cancel, progress: &dyn Fn(&TaskProgress)) -> Result<Proposed, BuildError> {
        let mut ticket = self.0;
        let input = match &run.input {
            BuildInput::Archive(path) => {
                ticket.folder().put_file(ARCHIVE_NAME, path).map_err(BuildError::Failed)?;
                TemplateInput::Archive { file: ARCHIVE_NAME.into() }
            }
            BuildInput::Folder(path) => {
                ticket.folder().put_tree(INPUT_FOLDER, path).map_err(BuildError::Failed)?;
                TemplateInput::Folder
            }
            BuildInput::Empty => TemplateInput::Empty,
        };
        let templates = TemplatesRun { input, recipe: run.recipe, known: run.known, source: run.source, name: run.name, imported_at: run.imported_at, single_root: run.single_root };
        match ticket.build_templates(templates, Run { cancel, progress, options: Default::default() }) {
            Ok(proposed) => Ok(Proposed::new(proposed.summary.clone(), proposed.dir().to_path_buf(), proposed)),
            Err(EngineError::Cancelled) => Err(BuildError::Cancelled),
            Err(EngineError::BrokenArchive(why)) => Err(BuildError::Broken(why)),
            Err(other) => Err(BuildError::Failed(other.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::tex::addon::SetFolders;
    use crate::pdf::tex::compile::Options;
    use shale_source_protocol::Diagnostic;

    /// The names of the files below `dir`, sorted, with `/`.
    fn listing(dir: &Path) -> Vec<String> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), out);
                } else {
                    out.push(name);
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, "", &mut out);
        out.sort();
        out
    }

    // spec: EXT-276, TEX-043
    #[test]
    fn ext_276_the_folder_of_a_compile_holds_main_tex_the_files_the_bibliography_the_set_and_the_placeholder_logo() {
        let dir = test_dir::TestDir::new("latex-engine-fill");
        let set = dir.join("set");
        std::fs::create_dir_all(set.join("tex").join("inner")).unwrap();
        std::fs::create_dir_all(set.join("logo")).unwrap();
        std::fs::write(set.join("tex").join("my.cls"), b"\\ProvidesClass{my}").unwrap();
        std::fs::write(set.join("tex").join("inner").join("more.sty"), b"x").unwrap();
        std::fs::write(set.join("logo").join("tuda_logo.pdf"), b"%PDF-").unwrap();
        let bib = dir.join("lit.bib");
        std::fs::write(&bib, vec![b'b'; 3 << 20]).unwrap();
        let opts = Options { bib_files: vec![bib], ..Options::default() };
        let files: [(&str, &[u8]); 2] = [("pic.png", b"png"), ("Font-Regular.otf", b"font")];
        let job = Job {
            source: "\\documentclass{my}",
            files: &files,
            set: Some(SetFolders { tex: set.join("tex"), logo: Some(set.join("logo")), vault: dir.join("") }),
            placeholder_logo: Some(("tuda_logo.pdf".into(), b"%PDF-1.4".to_vec())),
            opts: &opts,
        };
        let mut folder = InputFolder::create(&dir.join("data")).unwrap();
        fill(&mut folder, &job).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(listing(&folder.dirs().input()), ["Font-Regular.otf", "lit.bib", "main.tex", "pic.png", "set/logo/tuda_logo.pdf", "set/tex/inner/more.sty", "set/tex/my.cls", "tuda_logo.pdf"]);
        let made = folder.prepared();
        assert_eq!((made.copied, made.bytes_copied), (0, 0), "not one byte of the 3 MB bibliography was copied: {made:?}");
        // a file twice, or a name that leaves the folder, is refused
        let twice: [(&str, &[u8]); 1] = [("main.tex", b"again")];
        let bad = Job { files: &twice, set: None, placeholder_logo: None, ..job };
        assert!(fill(&mut InputFolder::create(&dir.join("data")).unwrap(), &bad).is_err());
        let up: [(&str, &[u8]); 1] = [("../out.png", b"x")];
        let bad = Job { files: &up, set: None, placeholder_logo: None, ..bad };
        assert!(fill(&mut InputFolder::create(&dir.join("data")).unwrap(), &bad).is_err());
    }

    /// A helper that is never started: the test looks at what was filled before.
    struct NoHelper;

    impl crate::extension::launch::Launcher for NoHelper {
        fn launch(&mut self) -> std::io::Result<crate::extension::launch::Link> {
            Err(std::io::Error::other("no helper in this test"))
        }
    }

    // spec: DATA-040
    #[test]
    fn data_040_the_set_of_a_compile_is_linked_again_from_an_empty_folder_when_a_sync_came_in_between() {
        let dir = test_dir::TestDir::new("latex-engine-one-state");
        let set = dir.join("templates").join("tex").join("s");
        std::fs::create_dir_all(set.join("tex")).unwrap();
        std::fs::write(set.join("tex").join("my.cls"), b"class").unwrap();
        std::fs::write(set.join("tex").join("other.sty"), b"style").unwrap();
        let reads = crate::one_state::holder_in_the_middle(&dir.join(""), "templates/tex/s/tex/my.cls");
        let opts = Options::default();
        let job = Job { source: "x", files: &[], set: Some(SetFolders { tex: set.join("tex"), logo: None, vault: dir.join("") }), placeholder_logo: None, opts: &opts };
        let tex = Tex::new(crate::pdf::tex::engine::Kind::System, dir.join("no-tex"));
        let engine = crate::extension::engine::testkit::latex_engine(60, 10, 1 << 20);
        let folder = InputFolder::create(&dir.join("data")).unwrap();
        let ticket = Ticket::new(engine, folder, Box::new(NoHelper)).with_latex(LatexOptions::new(&dir.join("no-tex").display().to_string()));
        let e = compiler_of(ticket, tex).take().expect("a compiler").compile(&job).unwrap_err();
        assert!(e.headline.contains("did not start"), "the folder was filled, the run started: {}", e.headline);
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2, "filled again after the sync");

        // the second try starts from an empty folder, with every file of the set
        let reads = crate::one_state::holder_in_the_middle(&dir.join(""), "templates/tex/s/tex/my.cls");
        let mut folder = InputFolder::create(&dir.join("data")).unwrap();
        fill_one_state(&mut folder, &job, &Cancel::default()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(listing(&folder.dirs().input()), ["main.tex", "set/tex/my.cls", "set/tex/other.sty"]);
        assert_eq!(folder.prepared().linked + folder.prepared().copied, 2, "the counts are of the last try");
    }

    // spec: EXT-268, TEX-004
    #[test]
    fn ext_268_a_failed_compile_is_the_headline_the_problems_with_the_missing_file_and_the_end_of_the_log() {
        let error = |text: &str, file: Option<&str>, line: Option<u32>, missing: Option<&str>| Diagnostic { level: DiagnosticLevel::Error, file: file.map(String::from), line, text: text.into(), missing: missing.map(String::from) };
        let log: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let failed = EngineError::Failed {
            message: "LuaLaTeX stopped with an error".into(),
            diagnostics: vec![
                error("LuaLaTeX stopped with an error", None, None, None),
                error("package nosuch is missing", Some("main.tex"), Some(3), Some("nosuch.sty")),
                Diagnostic { level: DiagnosticLevel::Warning, file: None, line: None, text: "a warning".into(), missing: None },
            ],
            log: Some(log),
        };
        let e = failure(failed);
        assert_eq!(e.headline, "LuaLaTeX stopped with an error");
        assert_eq!(e.problems, [Problem { message: "package nosuch is missing".into(), file: Some("main.tex".into()), line: Some(3), missing: Some("nosuch.sty".into()) }]);
        assert_eq!(e.problems[0].text(), "main.tex:3: package nosuch is missing");
        assert_eq!(e.log_tail.lines().count(), TAIL_LINES);
        assert!(e.log_tail.ends_with("line 100"));
        // a cancel, a limit and a start that failed are a headline
        assert_eq!(failure(EngineError::Cancelled).headline, "the compile was cancelled");
        assert_eq!(failure(EngineError::Limit("too long".into())).headline, "too long");
        assert!(failure(EngineError::Start("no helper".into())).problems.is_empty());
    }

    // spec: EXT-275
    #[test]
    fn ext_275_the_note_names_the_add_on_that_is_missing_or_off() {
        let missing = note_of(&Missing::NotInstalled);
        assert_eq!((missing.addon.as_str(), missing.off), ("latex", false));
        let off = note_of(&Missing::Off { addon: "latex".into(), addon_name: "LaTeX".into() });
        assert_eq!((off.addon.as_str(), off.name.as_str(), off.off), ("latex", "LaTeX", true));
        assert_eq!((missing.name.as_str(), crate::pdf::tex::addon::ADDON_ID), ("LaTeX", shale_addon_latex::ID), "the id the note opens is the add-on's");
    }
}
