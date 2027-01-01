//! Scenarios that read and write files and run other programs (BUILD-028): importing Word files
//! (pandoc), exporting PDFs (Shale's own writer, and the TeX path), rendering a PDF, and syncing
//! a vault with git and git-LFS. Whatever needs a program that is not installed is skipped with
//! the reason, never failed.

use super::content_gen as gen;
use super::scenarios::{Body, Fixtures, Prep, Scenario};
use super::vault_gen::Size;
use crate::git::{Git, Options, TreeLock};
use crate::gitsync;
use crate::vault::Vault;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

// ---- import ----------------------------------------------------------------------------------

fn pandoc() -> Result<PathBuf, String> {
    crate::import::docx::locate("").ok_or_else(|| "pandoc is not installed (Settings → Import says how)".to_string())
}

/// The Word files of this run, written once.
pub fn docx_files(fx: &mut Fixtures) -> Result<Vec<PathBuf>, String> {
    let (n, kb) = (fx.scale.docx_files, fx.scale.docx_kb);
    let dir = fx.cached("docx", |dir| {
        for i in 0..n {
            std::fs::write(dir.join(format!("Report {}.docx", i + 1)), gen::docx(100 + i as u64, kb * 1024)).map_err(|e| e.to_string())?;
        }
        Ok(())
    })?;
    Ok((0..n).map(|i| dir.join(format!("Report {}.docx", i + 1))).collect())
}

/// Import Word files into the vault at `root` the way the import dialog does; the notes' paths.
pub fn import_docx(root: &Path, files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let pandoc = pandoc()?;
    let mut vault = Vault::open_existing(root).map_err(|e| e.to_string())?;
    let cancel = AtomicBool::new(false);
    let mut reserved = std::collections::HashSet::new();
    let mut notes = vec![];
    for f in files {
        let c = crate::import::docx::Convert { pandoc: &pandoc, docx: f, root, date: (2026, 11, 18), keep_original: true, timeout: crate::import::docx::TIMEOUT, cancel: &cancel };
        let prepared = crate::import::docx::prepare(&c, &mut reserved)?;
        let tree = TreeLock::for_vault(root).hold();
        let placed = prepared.commit(&tree, root)?;
        let text = crate::import::docx::note_text(&prepared, &placed, false, &[]);
        let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        notes.push(vault.create_file(&tree, Path::new(&format!("{stem}.md")), &text).map_err(|e| e.to_string())?);
    }
    Ok(notes)
}

fn import_docx_big(fx: &mut Fixtures) -> Prep {
    pandoc()?;
    let files = docx_files(fx)?;
    let base = fx.scratch("docx-import");
    let mut run = 0;
    Ok(Box::new(move || {
        run += 1;
        let root = base.join(format!("run{run}"));
        std::fs::create_dir_all(&root).expect("a vault folder");
        black_box(import_docx(&root, &files).expect("the Word files are imported"));
    }))
}

/// A vault with the imported Word files as notes, shared by the scenarios that need it.
pub fn imported_vault(fx: &mut Fixtures) -> Result<PathBuf, String> {
    pandoc()?;
    let files = docx_files(fx)?;
    fx.cached("docx-vault", |dir| import_docx(dir, &files).map(|_| ()))
}

// ---- PDF -------------------------------------------------------------------------------------

/// No library: the benchmarks export no drawing with shapes.
fn nobody() -> std::sync::Arc<crate::shapes::makers::Lookup> {
    std::sync::Arc::new(crate::shapes::makers::Lookup::seeded(Default::default(), Vec::new(), Default::default()))
}

fn pdf_export_note(fx: &mut Fixtures) -> Body {
    let g = fx.vault(Size::Large);
    let vault = super::scenarios::open(&g);
    let text = fx.long_text(Size::Large);
    Box::new(move || {
        black_box(crate::pdf::export::export_note_until(&vault, &g.long_note, &text, &crate::pdf::export::ExportOptions::note(nobody()), None).expect("the note exports"));
    })
}

fn book_of(vault: &Vault, dir: &str) -> Vec<u8> {
    crate::pdf::book_export::export_book_made(vault, Path::new(dir), &crate::pdf::export::ExportOptions::note(nobody()), None).expect("the book exports").bytes
}

fn pdf_export_book(fx: &mut Fixtures) -> Body {
    let vault = super::scenarios::open(&fx.vault(Size::Large));
    Box::new(move || {
        black_box(book_of(&vault, "Area 00"));
    })
}

fn pdf_export_book_docx(fx: &mut Fixtures) -> Prep {
    let vault = Vault::open_existing(&imported_vault(fx)?).map_err(|e| e.to_string())?;
    Ok(Box::new(move || {
        black_box(book_of(&vault, ""));
    }))
}

// ---- the Typst engine (EXT-228, ADR-0073) -------------------------------------------------------
// The export through Typst is Shale's writer and the folder it prepares, and the compile in the Typst add-on. The scenarios take the three parts apart: the writer and the
// folder preparation alone (always), the start of the add-on's helper with its `engine/check` (the process start), and the whole export through the add-on (the numbers to
// compare with the in-process compile of the releases before the move). The last two need the add-on installed and are skipped with the reason without it.

/// The engine that only fills its folder: what the export does besides the compile, with the counts of the folder asserted.
struct FillOnly(crate::extension::engine::folder::InputFolder);

impl crate::pdf::typst::compile::Engine for FillOnly {
    fn compile(mut self: Box<Self>, input: &crate::pdf::typst::compile::Input<'_>, _: &crate::busy::Cancel) -> Result<crate::pdf::typst::compile::Compiled, Vec<String>> {
        crate::typst_engine::fill(&mut self.0, input).map_err(|e| vec![e])?;
        let prepared = self.0.prepared();
        // a file that the host has already is linked, never copied (EXT-223): the benchmark folders are on one volume
        assert!(prepared.written > 0 && prepared.copied == 0, "{prepared:?}");
        black_box(prepared);
        Ok(crate::pdf::typst::compile::Compiled { pdf: Vec::new(), pages: 0, warnings: Vec::new() })
    }
}

fn typst_options(engine: crate::pdf::typst::compile::Slot) -> crate::pdf::export::ExportOptions {
    crate::pdf::export::ExportOptions { typst: Some("thesis"), engine: Some(engine), ..crate::pdf::export::ExportOptions::note(nobody()) }
}

/// The writer and the preparation of the folder for the long note, without the compile.
fn typst_folder_note(fx: &mut Fixtures) -> Body {
    let g = fx.vault(Size::Large);
    let vault = super::scenarios::open(&g);
    let text = fx.long_text(Size::Large);
    let data = fx.scratch("typst-folder");
    Box::new(move || {
        let folder = crate::extension::engine::folder::InputFolder::create(&data).expect("the folder of the compile");
        let opts = typst_options(crate::pdf::typst::compile::Slot::new(FillOnly(folder)));
        black_box(crate::pdf::export::export_note_until(&vault, &g.long_note, &text, &opts, None).expect("the note is written and its folder prepared"));
    })
}

/// The Typst add-on as the window would find it, switched on: its engine's ticket, or why there is none here.
fn typst_addons() -> Result<crate::extension::app::AddonsApp, String> {
    let data = crate::userdirs::data_dir().ok_or("this computer has no data folder")?;
    let addons = crate::extension::app::AddonsApp::real(data);
    crate::typst_engine::slot(&addons, &enabled_typst()).map(drop).map_err(|e| format!("{e} (the Typst add-on has to be installed next to the program or in Settings → Add-ons)"))?;
    Ok(addons)
}

fn enabled_typst() -> Vec<String> {
    vec![crate::pdf::typst::ADDON_ID.to_string()]
}

/// The start of the add-on's helper and its `engine/check`: the process start of a compile, on its own.
fn typst_engine_check(_: &mut Fixtures) -> Prep {
    let addons = typst_addons()?;
    Ok(Box::new(move || {
        let job = crate::extension::engine::call::check_job(&addons, &enabled_typst(), "typst/typst", None).expect("the engine of the Typst add-on");
        black_box(job.run(&crate::busy::Cancel::default()).expect("the engine answers"));
    }))
}

fn pdf_export_note_typst(fx: &mut Fixtures) -> Prep {
    let addons = typst_addons()?;
    let g = fx.vault(Size::Large);
    let vault = super::scenarios::open(&g);
    let text = fx.long_text(Size::Large);
    Ok(Box::new(move || {
        let engine = crate::typst_engine::slot(&addons, &enabled_typst()).expect("the engine of the Typst add-on");
        black_box(crate::pdf::export::export_note_until(&vault, &g.long_note, &text, &typst_options(engine), None).expect("the note exports through Typst"));
    }))
}

fn pdf_export_book_typst(fx: &mut Fixtures) -> Prep {
    let addons = typst_addons()?;
    let vault = super::scenarios::open(&fx.vault(Size::Large));
    Ok(Box::new(move || {
        let engine = crate::typst_engine::slot(&addons, &enabled_typst()).expect("the engine of the Typst add-on");
        black_box(crate::pdf::book_export::export_book_made(&vault, Path::new("Area 00"), &typst_options(engine), None).expect("the book exports through Typst").bytes);
    }))
}

fn pdf_render(fx: &mut Fixtures) -> Body {
    let vault = super::scenarios::open(&fx.vault(Size::Large));
    let pdf = book_of(&vault, "Area 01");
    Box::new(move || {
        black_box(crate::pdf::view::render_pages(pdf.clone(), 6, 1.0).expect("the pages render"));
    })
}

fn tex_blocks(fx: &mut Fixtures) -> Body {
    let text = fx.long_text(Size::Large);
    Box::new(move || {
        black_box(crate::pdf::blocks::parse(&text));
        black_box(crate::pdf::blocks::footnote_texts(&text));
    })
}

// ---- the LaTeX engine (EXT-278, ADR-0078) ----------------------------------------------------
// The LaTeX export is Shale's writer and the folder it prepares, and the compile in the LaTeX add-on's helper. `pdf.tex.engine` is the compile of the small test document through the
// add-on (the helper's start and LuaLaTeX and biber, the numbers to compare with the in-host compile of the releases before the move); `pdf.export.note.latex` is the whole export of
// the long note through Shale's own thesis set. Both need the add-on installed and a TeX, and are skipped with the reason without them.

/// The LaTeX add-on as the window would find it, switched on, and the TeX of this computer, or why there is none here.
fn latex_parts() -> Result<(crate::pdf::tex::addon::Addon, crate::pdf::tex::engine::Engine), String> {
    let data = crate::userdirs::data_dir().ok_or("this computer has no data folder")?;
    let addons = crate::extension::app::AddonsApp::real(data);
    let addon = crate::latex_engine::addon(&addons, &[crate::pdf::tex::addon::ADDON_ID.to_string()]).map_err(|note| format!("the {} add-on is not usable (it has to be installed next to the program or in Settings → Add-ons)", note.name))?;
    let found = crate::pdf::tex::engine::detect(None, std::env::var_os("PATH").as_deref());
    let tex = found.selected(crate::pdf::tex::engine::TexChoice::System).map_err(|e| format!("no TeX for the engine run: {e}"))?.clone();
    Ok((addon, tex))
}

/// The engine run of the TeX export: the helper's start and the programs' time, not Shale's. It needs the add-on and a TeX.
fn tex_engine(_fx: &mut Fixtures) -> Prep {
    let (addon, tex) = latex_parts()?;
    Ok(Box::new(move || {
        let compiler = addon.compiler(&tex).expect("the LaTeX add-on makes a compiler");
        black_box(crate::pdf::tex::compile::compile_test_document(compiler).expect("the test document compiles"));
    }))
}

/// The whole LaTeX export of the long note through the add-on, with the thesis set Shale ships: the writer, the folder, the helper and the programs.
fn pdf_export_note_latex(fx: &mut Fixtures) -> Prep {
    use crate::pdf::tex::{compile, import, sets, writer};
    let (addon, tex) = latex_parts()?;
    let text = fx.long_text(Size::Large);
    let dir = fx.scratch("latex-note");
    std::fs::write(dir.join("Long.md"), &text).map_err(|e| e.to_string())?;
    let request = import::Request { vault: dir.clone(), what: import::What::Thesis, helpers: Vec::new(), tree: TreeLock::for_vault(&dir), tree_wait: import::TREE_WAIT };
    import::import(request, &crate::pdf::tex::install::Handle::default(), &|| {}).map_err(|e| format!("the thesis set could not be made: {e}"))?;
    let vault = Vault::open_existing(&dir).map_err(|e| format!("the vault of the benchmark could not be opened: {e}"))?;
    Ok(Box::new(move || {
        let export = crate::pdf::tex::dialog::TexExport::new(&dir, "Long".to_string(), &text, None);
        let (set, kind) = (export.current_set().expect("the thesis set is in the vault"), export.current_kind().expect("the set has a kind"));
        let opts = crate::pdf::export::ExportOptions::note(nobody());
        // (the thesis set asks for an author, which the dialog would have filled in)
        let mut fields = export.values.clone();
        fields.insert("author".to_string(), "Ada Lovelace".to_string());
        let doc = writer::write(&writer::Request { vault: &vault, rel: Path::new("Long.md"), text: &text, opts: &opts, set, kind, fields: &fields, fonts: None }).expect("the note is written");
        let files: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let compiler = addon.compiler(&tex).expect("the LaTeX add-on makes a compiler");
        black_box(sets::compile_with_set(set, &doc.tex, &files, &compile::Options { compiler, ..compile::Options::default() }).expect("the note exports through LaTeX").output.pdf);
    }))
}

// ---- git -------------------------------------------------------------------------------------

/// A git that reads no configuration of the person's, with the branch `main`. Git-LFS is used if
/// the computer has it (a vault without media is not touched by it).
pub(super) fn hermetic() -> Git {
    let env = [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_COUNT", "3"),
        ("GIT_CONFIG_KEY_0", "init.defaultBranch"),
        ("GIT_CONFIG_VALUE_0", "main"),
        ("GIT_CONFIG_KEY_1", "protocol.file.allow"),
        ("GIT_CONFIG_VALUE_1", "always"),
        ("GIT_CONFIG_KEY_2", "core.autocrlf"),
        ("GIT_CONFIG_VALUE_2", "false"),
    ];
    Git { program: "git".into(), env: env.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect() }
}

pub(super) fn git_available() -> Result<(), String> {
    Git::default().version().map(|_| ()).ok_or_else(|| "git is not installed".to_string())
}

fn bare_remote(dir: &Path) -> PathBuf {
    let p = dir.join("remote.git");
    std::fs::create_dir_all(&p).expect("a folder for the remote");
    let ok = crate::program::unconfined("git", crate::program::Why::DevTool).args(["init", "--quiet", "--bare"]).arg(&p).envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")]).status().is_ok_and(|s| s.success());
    assert!(ok, "git init --bare failed");
    p
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for e in std::fs::read_dir(from).expect("a folder to copy").flatten() {
        let t = to.join(e.file_name());
        if e.file_type().is_ok_and(|k| k.is_dir()) {
            copy_tree(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).expect("a file is copied");
        }
    }
}

/// Make the folder a git repository with a bare remote beside it, as the sync settings would.
pub fn connect_repository(vault: &Path) -> Result<(), String> {
    git_available()?;
    let remote = bare_remote(vault.parent().ok_or("no parent folder")?);
    gitsync::connect(&TreeLock::for_vault(vault).hold(), &hermetic(), vault, remote.to_str().ok_or("a path that is no text")?)
}

pub(super) fn sync_options() -> Options {
    Options { commit_prefix: String::new(), commit_suffix: String::new(), host: "bench".into(), stamp: "2026-11-18 1200".into(), holding: None, private_folders: vec![], failed: Default::default() }
}

fn sync(git: &Git, vault: &Path) -> gitsync::Report {
    gitsync::sync(git, vault, &sync_options(), &TreeLock::for_vault(vault)).expect("the sync works")
}

/// A copy of the large vault, connected to a new bare remote (`sync` of it commits everything).
fn git_vault(fx: &mut Fixtures, git: &Git, size: Size) -> (PathBuf, PathBuf) {
    let g = fx.vault(size);
    let dir = fx.scratch("git");
    let (vault, remote) = (dir.join("vault"), bare_remote(&dir));
    copy_tree(&g.root, &vault);
    gitsync::connect(&TreeLock::for_vault(&vault).hold(), git, &vault, remote.to_str().expect("a path")).expect("the vault connects");
    (vault, remote)
}

fn git_initial(fx: &mut Fixtures) -> Prep {
    git_available()?;
    let git = hermetic();
    let (vault, _remote) = git_vault(fx, &git, Size::Large);
    Ok(Box::new(move || {
        black_box(sync(&git, &vault));
    }))
}

fn git_incremental(fx: &mut Fixtures) -> Prep {
    git_available()?;
    let git = hermetic();
    let (vault, _remote) = git_vault(fx, &git, Size::Large);
    sync(&git, &vault);
    let mut areas: Vec<PathBuf> = std::fs::read_dir(&vault).expect("the vault").flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Area "))).collect();
    areas.sort();
    let mut round = 0;
    Ok(Box::new(move || {
        round += 1;
        for i in 0..50 {
            let note = std::fs::read_dir(&areas[i % areas.len()]).expect("an area").flatten().find(|e| e.path().extension().is_some_and(|x| x == "md")).expect("a note").path();
            let mut text = std::fs::read_to_string(&note).expect("a note is read");
            text.push_str(&format!("\nEdit {round}.\n"));
            std::fs::write(&note, text).expect("a note is written");
        }
        black_box(sync(&git, &vault));
    }))
}

fn git_pull(fx: &mut Fixtures) -> Prep {
    git_available()?;
    let git = hermetic();
    let (vault, remote) = git_vault(fx, &git, Size::Large);
    sync(&git, &vault);
    let other = fx.scratch("git-other").join("vault");
    std::fs::create_dir_all(&other).expect("a folder");
    gitsync::connect(&TreeLock::for_vault(&other).hold(), &git, &other, remote.to_str().expect("a path")).expect("the second vault connects");
    Ok(Box::new(move || {
        black_box(sync(&git, &other));
    }))
}

fn git_lfs(fx: &mut Fixtures) -> Prep {
    git_available()?;
    if Git::default().lfs_version().is_none() {
        return Err("git-lfs is not installed".into());
    }
    let git = hermetic();
    let (vault, _remote) = git_vault(fx, &git, Size::Small);
    std::fs::create_dir_all(vault.join("Attachments")).map_err(|e| e.to_string())?;
    for i in 0..fx.scale.lfs_files {
        let mut r = super::vault_gen::Rng::new(77 + i as u64);
        let bytes: Vec<u8> = (0..fx.scale.lfs_kb * 1024).map(|_| r.next() as u8).collect();
        std::fs::write(vault.join(format!("Attachments/photo {i}.png")), bytes).map_err(|e| e.to_string())?;
    }
    Ok(Box::new(move || {
        black_box(sync(&git, &vault));
    }))
}

pub fn list() -> Vec<Scenario> {
    let (p, m) = (Scenario::plain, Scenario::maybe);
    vec![
        m("import.docx.big", 2, false, import_docx_big),
        p("pdf.export.note.long", 5, true, pdf_export_note),
        p("pdf.export.book.large", 3, true, pdf_export_book),
        p("pdf.typst.folder.note", 5, false, typst_folder_note),
        m("pdf.typst.engine.check", 5, false, typst_engine_check),
        m("pdf.export.note.typst", 3, false, pdf_export_note_typst),
        m("pdf.export.book.typst", 2, false, pdf_export_book_typst),
        m("pdf.export.book.docx", 3, false, pdf_export_book_docx),
        p("pdf.render.book", 3, false, pdf_render),
        p("pdf.tex.blocks.long", 20, false, tex_blocks),
        m("pdf.tex.engine", 2, false, tex_engine),
        m("pdf.export.note.latex", 2, false, pdf_export_note_latex),
        m("git.sync.initial.large", 1, false, git_initial).cold(),
        m("git.sync.incremental.large", 5, true, git_incremental),
        m("git.sync.pull.large", 1, false, git_pull).cold(),
        m("git.lfs.sync.media", 1, false, git_lfs).cold(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::scenarios::Scale;

    // spec: SYNC-004
    #[test]
    fn the_git_scenarios_work_in_a_temporary_folder_with_a_space() {
        if git_available().is_err() {
            return;
        }
        let base = test_dir::TestDir::new("bench with space");
        let mut fx = Fixtures::in_folder(Scale::TINY, base.to_path_buf());
        for prepare in [git_initial, git_incremental, git_pull] {
            let mut run = prepare(&mut fx).expect("the scenario is prepared in a folder with a space");
            run();
        }
        assert!(base.to_string_lossy().contains(' '));
        drop(fx);
        assert!(!base.exists(), "the fixtures are removed again");
    }
}
