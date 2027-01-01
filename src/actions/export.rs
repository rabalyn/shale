//! `export site`, `publish site` and `export pdf` (CLI-021): thin readers of the invocation around the
//! cores of `site_export/cli.rs` and `pdf/`.

use super::export_tex;
use super::{Ctx, Failure, LineSink, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::extension::engine::catalog::Missing;
use crate::extension::engine::run::EngineError;
use crate::pdf::export::ExportOptions;
use crate::pdf::export_dialog::TYPST_TEMPLATES;
use crate::pdf::note_export::{self, What, Work};
use crate::shapes::makers::Lookup;
use crate::site_export::cli::{self as site, Args, PublishArgs};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

/// Who made the shapes of the drawings (SHAPE-113): every installed add-on, on or off, and the vault at `root`.
pub(super) fn shape_makers(ctx: &Ctx, root: &Path) -> Arc<Lookup> {
    let addons = crate::extension::app::AddonsApp::real(ctx.env.data_dir.clone());
    crate::app::makers_lookup(addons.installer(), root)
}

/// `export site <out> [--dry-run] [--web-images] [--no-notices]` (SITE-009, SITE-011, EDIT-186, CLI-036, SHAPE-113).
pub fn site(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let args = Args { data_dir: ctx.own_data_dir(), vault, out: ctx.path(inv.arg(0).unwrap_or_default()), dry_run: ctx.global.dry_run, no_notices: inv.flag("no-notices") };
    let mut text = Vec::new();
    let mut sink = LineSink::new(ctx.say);
    let makers = shape_makers(ctx, &args.vault);
    let counts = site::export(&args, &ctx.env.config.media_libraries, &makers, inv.flag("web-images"), &ctx.cancel, &mut text, &mut sink)?;
    let data = json!({ "notes": counts.notes, "media": counts.media, "links": counts.links, "plainLinks": counts.plain, "out": args.out });
    Ok(Outcome { warnings: sink.warnings, ..Outcome::new(String::from_utf8_lossy(&text).trim_end(), data) })
}

/// `publish site [--take-over] [--without-notes] [--confirm-target] [--personal-data-checked] [--no-notices] [--dry-run]` (SITE-066, SEC-030, SITE-094, SITE-101, SITE-109, SHAPE-113).
pub fn publish(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let args = PublishArgs {
        data_dir: ctx.own_data_dir(),
        vault,
        take_over: inv.flag("take-over"),
        without_notes: inv.flag("without-notes"),
        confirm_target: inv.flag("confirm-target"),
        personal_data_checked: inv.flag("personal-data-checked"),
        no_notices: inv.flag("no-notices"),
        dry_run: ctx.global.dry_run,
    };
    let mut text = Vec::new();
    let mut sink = LineSink::new(ctx.say);
    let makers = shape_makers(ctx, &args.vault);
    site::publish(&args, &ctx.env.git, (&ctx.env.config.media_libraries, &makers), &ctx.env.base, &ctx.cancel, &mut text, &mut sink).map_err(|e| match e {
        site::PublishError::Refused(m) => Failure::new(Exit::Refused, m),
        site::PublishError::Failed(m) => Failure::failed(m),
    })?;
    let text = String::from_utf8_lossy(&text).trim_end().to_string();
    let data = json!({ "summary": text.lines().last().unwrap_or_default() });
    Ok(Outcome { warnings: sink.warnings, ..Outcome::new(text, data) })
}

/// The engine of `export pdf` (CLI-037): the engines of the PDF dialog.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine {
    Builtin,
    Latex,
    Typst,
}

fn engine_of(inv: &Invocation) -> Result<Engine, Failure> {
    match inv.value("engine").unwrap_or("builtin") {
        "builtin" => Ok(Engine::Builtin),
        "latex" => Ok(Engine::Latex),
        "typst" => Ok(Engine::Typst),
        other => Err(Failure::usage(format!("--engine takes builtin, latex or typst, not {other}"))),
    }
}

/// The Typst template `--template` names: an id (`thesis`, `pub`, `beamer`) or the dialog's label (Thesis, Article, Slides); the dialog's
/// first one without `--template`.
fn typst_template(name: Option<&str>) -> Result<&'static str, Failure> {
    let Some(name) = name.map(str::trim) else { return Ok(TYPST_TEMPLATES[0].0) };
    TYPST_TEMPLATES
        .iter()
        .find(|(id, label)| id.eq_ignore_ascii_case(name) || label.eq_ignore_ascii_case(name))
        .map(|(id, _)| *id)
        .ok_or_else(|| Failure::usage(format!("There is no Typst template {name}: {}", TYPST_TEMPLATES.iter().map(|(id, label)| format!("{id} ({label})")).collect::<Vec<_>>().join(", "))))
}

/// The engine that compiles a Typst export: the add-on of the installed ones that is switched on. Without it the command ends with exit 1 and a hint on stderr that says what is
/// missing and where to get it (EXT-227, EXT-187); no command installs an add-on yet, so the hint names Settings.
fn typst_engine(ctx: &Ctx) -> Result<crate::pdf::typst::compile::Slot, Failure> {
    let made = match &ctx.env.typst_engine {
        Some(make) => make(),
        None => crate::typst_engine::slot(&crate::extension::app::AddonsApp::real(ctx.env.data_dir.clone()), &ctx.env.config.enabled_addons),
    };
    made.map_err(|e| match e {
        EngineError::Missing(Missing::NotInstalled) => Failure::failed("--engine typst needs the Typst add-on, which is not installed: install it in Shale (Settings → Add-ons → Typst), or use --engine builtin or latex"),
        EngineError::Missing(Missing::Off { addon_name, .. }) => {
            Failure::failed(format!("--engine typst needs the {addon_name} add-on, which is switched off: turn it on in Shale (Settings → Add-ons → {addon_name}), or use --engine builtin or latex"))
        }
        other => Failure::failed(format!("the Typst add-on could not be started: {other}")),
    })
}

/// An export does not replace a file that is there unless `--replace` says so (DATA-016, #1387): `exports/Plan.pdf` of one note is not another's to overwrite.
/// Checked before the export is made, so nothing is laid out for a file that is not to be written.
fn refuse_existing(inv: &Invocation, file: &Path) -> Result<(), Failure> {
    if !inv.flag("replace") && std::fs::symlink_metadata(file).is_ok() {
        return Err(Failure::failed(format!("{} is there already; use --replace to replace it, or choose another file", file.display())));
    }
    Ok(())
}

/// `export pdf <note|folder> -o <file> [--engine builtin|latex|typst] [--template <name>] [--no-notices]` (BOOK-011, PDF-001, CLI-037, SHAPE-113): a note, or a
/// folder as one book.
pub fn pdf(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let file = inv.value("out").unwrap_or_default();
    if !file.to_lowercase().ends_with(".pdf") {
        return Err(Failure::usage(format!("export pdf needs a file name ending in .pdf, not {file}")));
    }
    let engine = engine_of(inv)?;
    let template = inv.value("template");
    if engine == Engine::Builtin && template.is_some() {
        return Err(Failure::usage("--template needs --engine latex or --engine typst"));
    }
    let source = inv.arg(0).unwrap_or_default();
    let (file, from) = (ctx.path(file), ctx.path(source));
    if !from.exists() {
        return Err(Failure::failed(format!("{} is not a folder or a note", from.display())));
    }
    refuse_existing(inv, &file)?;
    let replace = inv.flag("replace");
    let typst = if engine == Engine::Typst { Some(typst_template(template)?) } else { None };
    // slides take a single note (TYP-005)
    if typst == Some("beamer") && from.is_dir() {
        return Err(Failure::usage(format!("--template beamer (Slides) takes a note, not a folder: {}", crate::pdf::export_dialog::TYPST_SLIDES_ONE_NOTE)));
    }
    // the Typst add-on compiles it; without it there is a hint and exit 1, and nothing is written (EXT-227)
    let slot = if typst.is_some() { Some(typst_engine(ctx)?) } else { None };
    let root = ctx.vault(Some(source))?;
    let from = crate::cli::vault::rebased(&root, &from);
    let rel = from.strip_prefix(&root).unwrap_or(Path::new("")).to_path_buf();
    let web_images = inv.flag("web-images");
    let notices = !inv.flag("no-notices");
    // no window gives the colours of the people here (PPL-019); the LaTeX export sets them where it opens the vault
    if engine != Engine::Latex {
        crate::people::colour::export::use_root(&root).map_err(Failure::failed)?;
    }
    // the notes and their files are read as one state of the vault (DATA-040); the PDF is written after that is proven
    let note = from.is_file() && from.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
    if !from.is_dir() && !note {
        return Err(Failure::failed(format!("{} is not a folder or a note (.md)", from.display())));
    }
    let kind = if note { "note" } else { "folder" };
    // (a folder through the LaTeX engine is no step of the folder export's flow)
    let flow = (!note && engine != Engine::Latex).then(crate::pdf::book_export::folder_flow);
    let (bytes, warnings) = ctx.one_state(&root, || {
        // each try compiles with a ticket of its own (DATA-040, #1593)
        if let Some(slot) = &slot {
            slot.ready().map_err(|e| Failure::failed(format!("the Typst add-on could not be started: {e}")))?;
        }
        if engine == Engine::Latex {
            let text = if note { Some(read_note(&from)?) } else { None };
            let made = export_tex::export(ctx, &root, &rel, text.as_deref(), web_images, notices, template)?;
            Ok((made.pdf, made.warnings))
        } else if note {
            let name = from.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let text = read_note(&from)?;
            // what the dialog starts with (CLI-021, PDF-013): the setting of numbered headings and the note's `print-*` properties
            let fonts = Some(crate::pdf::export_fonts::ask_for_command(&root, &crate::fonts::resolve::Values::of_note(&text)));
            let opts = ExportOptions { web_images, notices, typst, engine: slot.clone(), fonts, numbered_headings: ctx.env.config.numbered_headings, ..ExportOptions::note(shape_makers(ctx, &root)) }.with_note_properties(&text);
            let work = Work { root: root.clone(), rel: rel.clone(), name, opts, what: What::Note(text) };
            let made = note_export::make(&work, &ctx.cancel)?;
            Ok((made.bytes, made.warnings))
        } else {
            let opts = ExportOptions { web_images, notices, typst, engine: slot.clone(), numbered_headings: ctx.env.config.numbered_headings, ..ExportOptions::note(shape_makers(ctx, &root)) };
            let made = crate::pdf::book_export::export_folder_made(&root, &rel, opts)?;
            Ok((made.bytes, made.warnings))
        }
    })?;
    if flow.is_some() {
        crate::pdf::book_export::write_folder_file(&root, &file, &bytes, replace)?;
    } else {
        crate::pdf::book_export::write_file_as(&root, &file, &bytes, replace)?;
    }
    if ctx.cancel.is_cancelled() {
        return Err(Failure::new(Exit::Interrupted, "interrupted"));
    }
    let engine = match engine {
        Engine::Builtin => "builtin",
        Engine::Latex => "latex",
        Engine::Typst => "typst",
    };
    Ok(Outcome { warnings, ..Outcome::new(format!("Wrote {}.", file.display()), json!({ "file": file, "source": kind, "engine": engine })) })
}

/// The text of the note at `from`.
fn read_note(from: &Path) -> Result<String, Failure> {
    crate::vault::read_note_file(from).map(|(text, _)| text).map_err(|e| Failure::failed(format!("could not read {}: {e}", from.display())))
}

/// `export docx <note> -o <file>` (CLI-031, DOCX-001, DOCX-002): the Word file of a note as the export dialog makes it, from the
/// text on disk; the table of contents, the numbered headings and the original Word file as the template are what the dialog starts
/// with. Needs pandoc (exit 1 without). `--web-images` is the dialog's box "Include images from the web" (EDIT-186).
pub fn docx(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let file = inv.value("out").unwrap_or_default();
    if !file.to_lowercase().ends_with(".docx") {
        return Err(Failure::usage(format!("export docx needs a file name ending in .docx, not {file}")));
    }
    let source = inv.arg(0).unwrap_or_default();
    let (file, from) = (ctx.path(file), ctx.path(source));
    if !from.is_file() || !from.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
        return Err(Failure::failed(format!("{} is not a note (.md)", from.display())));
    }
    refuse_existing(inv, &file)?;
    let replace = inv.flag("replace");
    let root = ctx.vault(Some(source))?;
    let from = crate::cli::vault::rebased(&root, &from);
    let rel = from.strip_prefix(&root).map_err(|_| Failure::failed(format!("{} is not in the vault {}", from.display(), root.display())))?.to_path_buf();
    let pandoc = crate::import::docx::locate(&ctx.env.config.pandoc_path).ok_or_else(|| Failure::failed(format!("{}. Word files are made by pandoc.", crate::import::docx::MISSING)))?;
    // the note and its pictures are read as one state of the vault (DATA-040); the file is written after that is proven
    let (bytes, job) = ctx.one_state(&root, || {
        let text = read_note(&from)?;
        let mut vault = crate::vault::Vault::open_existing(&root).map_err(|e| Failure::failed(format!("could not open {}: {e}", root.display())))?;
        vault.set_libraries(&ctx.env.config.media_libraries);
        // no window gives the colours of the people here (PPL-019)
        crate::people::colour::export::use_vault(&vault);
        let original = crate::docx_export::original_of(&vault, &rel, &text);
        let opts = ExportOptions { numbered_headings: ctx.env.config.numbered_headings, ..ExportOptions::note(shape_makers(ctx, &root)) }.with_note_properties(&text);
        let mut job = crate::docx_export::Job::new(pandoc.clone(), &vault, &rel, &text, original.as_deref(), opts.toc, opts.toc_break);
        job.web_images = inv.flag("web-images");
        (ctx.say)(&format!("writing {}", file.display()));
        let bytes = crate::docx_export::export(&job, &ctx.cancel.flag()).map_err(|e| if ctx.cancel.is_cancelled() { Failure::new(Exit::Interrupted, "interrupted") } else { Failure::failed(e) })?;
        Ok((bytes, job))
    })?;
    crate::pdf::book_export::write_file_as(&root, &file, &bytes, replace)?;
    let mut warnings = job.warnings.clone();
    warnings.extend(job.web_warnings.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    Ok(Outcome { warnings, ..Outcome::new(format!("Wrote {}.", file.display()), json!({ "file": file, "source": "note" })) })
}

#[cfg(test)]
mod tests {
    use crate::actions::test_support::{cli, env};

    fn vault(tag: &str) -> test_dir::TestDir {
        let d = test_dir::TestDir::new(tag);
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        std::fs::write(d.join("v/.shale/settings.json"), r#"{"version": 1, "publish": {"enabled": true, "all_notes": true}}"#).unwrap();
        std::fs::create_dir_all(d.join("v/Sub")).unwrap();
        std::fs::write(d.join("v/A.md"), "see [[B]] and ![[@Nowhere/x.png]]\n").unwrap();
        std::fs::write(d.join("v/B.md"), "b\n").unwrap();
        std::fs::write(d.join("v/Sub/C.md"), "# C\n\nText.\n").unwrap();
        d
    }

    // spec: PPL-019, CLI-021
    #[test]
    fn ppl_019_export_site_on_the_command_line_colours_the_links_to_people_from_the_vault_itself() {
        let d = vault("cli-export-person");
        // a person note is private and is published only with its kind ticked (SITE-056); a link to an unpublished one has no colour (PPL-019)
        std::fs::write(d.join("v/.shale/settings.json"), r#"{"version": 1, "publish": {"enabled": true, "all_notes": true, "private_types": ["person"]}}"#).unwrap();
        std::fs::write(d.join("v/A.md"), "see [[Alice]]\n").unwrap();
        std::fs::write(d.join("v/Alice.md"), "---\ntype: person\ncolour: blue\n---\nAlice\n").unwrap();
        let mut world = env(&d);
        world.cwd = d.join("v");
        let (code, _, err) = cli(&["export", "site", "../site", "-q"], world);
        assert_eq!(code, 0, "{err}");
        let page = std::fs::read_to_string(d.join("site/content/a.md")).unwrap();
        let blue = crate::people::colour::Hue::parse("blue").unwrap();
        assert!(page.contains(&format!("[Alice](/alice/ \"shale:person={},{}\")", blue.paper_hex(), blue.site_dark_hex())), "{page}");
    }

    // spec: CLI-021, SITE-009, SITE-015
    #[test]
    fn cli_021_export_site_reads_its_paths_from_the_current_folder_and_has_a_dry_run_and_json() {
        let d = vault("cli-export-site");
        let world = || {
            let mut e = env(&d);
            e.cwd = d.join("v");
            e
        };
        // the vault is the current folder; a relative output folder is next to it
        let (code, out, err) = cli(&["export", "site", "../site", "--dry-run", "--json"], world());
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("shale: warning: A.md: @Nowhere/x.png is not published"), "warnings are on stderr too: {err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let r = &doc["result"];
        assert_eq!((&r["action"], &r["dryRun"], &r["outcome"]["notes"], &r["outcome"]["media"]), (&"export.site".into(), &true.into(), &3.into(), &0.into()));
        assert!(r["warnings"][0].as_str().unwrap().starts_with("A.md: @Nowhere/x.png"), "{r}");
        assert!(!d.join("site").exists(), "a dry run writes nothing");
        // -q keeps the warnings off stderr, the result stays
        let (code, out, err) = cli(&["export", "site", "../site", "-q"], world());
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(out.starts_with("Wrote 3 notes"), "{out}");
        assert!(d.join("site/hugo.toml").is_file());
        // an output folder inside the vault is refused with the reason
        let (code, _, err) = cli(&["export", "site", "out"], world());
        assert_eq!(code, 1);
        assert!(err.contains("in the vault"), "{err}");
    }

    // spec: CLI-042, DATA-016
    #[test]
    fn cli_042_export_pdf_and_docx_refuse_a_file_that_is_there_unless_replace_is_given() {
        let d = vault("cli-export-replace");
        let world = || {
            let mut e = env(&d);
            e.cwd = d.join("v");
            e
        };
        std::fs::write(d.join("c.pdf"), b"annotated").unwrap();
        // the line that undoes the fix: remove the `refuse_existing` calls of `pdf` and `docx`. The test still passes then: the write itself refuses without `--replace`
        // (`write_file_as`, one step), so the early refusal is a second line of defence that this test cannot tell apart from the first (checked by taking both calls out)
        let (code, out, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf"], world());
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("is there already") && err.contains("--replace"), "{err}");
        assert_eq!(std::fs::read(d.join("c.pdf")).unwrap(), b"annotated", "nothing was written");
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--replace"], world());
        assert_eq!(code, 0, "{err}");
        assert!(std::fs::read(d.join("c.pdf")).unwrap().starts_with(b"%PDF"));
        std::fs::write(d.join("w.docx"), b"annotated word").unwrap();
        let (code, _, err) = cli(&["export", "docx", "Sub/C.md", "-o", "../w.docx"], world());
        assert_eq!(code, 1);
        assert!(err.contains("is there already") && err.contains("--replace"), "{err}");
        assert_eq!(std::fs::read(d.join("w.docx")).unwrap(), b"annotated word");
    }

    // spec: CLI-004, CLI-031, CLI-037 (unix: a link to a folder needs no right there; Windows asks for one)
    #[cfg(unix)]
    #[test]
    fn cli_004_export_pdf_and_docx_take_a_note_reached_through_a_link_to_the_vault() {
        let d = vault("cli-export-link");
        std::os::unix::fs::symlink(d.join("v"), d.join("link")).unwrap();
        let mut world = env(&d);
        world.cwd = d.join("link");
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf"], world);
        assert_eq!(code, 0, "{err}");
        let mut world = env(&d);
        world.cwd = d.join("link");
        let (_, _, err) = cli(&["export", "docx", "Sub/C.md", "-o", "../c.docx"], world);
        assert!(!err.contains("is not in the vault"), "{err}");
    }

    // spec: CLI-021, BOOK-011
    #[test]
    fn cli_021_export_pdf_takes_a_note_or_a_folder_and_a_pdf_file_name() {
        let d = vault("cli-export-pdf");
        let world = || {
            let mut e = env(&d);
            e.cwd = d.join("v");
            e
        };
        let (code, out, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--json"], world());
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(doc["result"]["outcome"]["source"], "note");
        assert!(std::fs::read(d.join("c.pdf")).unwrap().starts_with(b"%PDF"));
        let (code, out, _) = cli(&["export", "pdf", "Sub", "-o", "../book.pdf"], world());
        assert_eq!(code, 0);
        assert!(out.starts_with("Wrote ") && out.trim_end().ends_with("book.pdf."), "{out}");
        assert!(std::fs::read(d.join("book.pdf")).unwrap().starts_with(b"%PDF"));
        // a name that is no PDF is a usage error, a missing source a failure; nothing is written
        let (code, _, err) = cli(&["export", "pdf", "Sub", "-o", "../x.txt"], world());
        assert_eq!(code, 2);
        assert!(err.contains("ending in .pdf, not ../x.txt"), "{err}");
        let (code, _, err) = cli(&["export", "pdf", "Missing.md", "-o", "../m.pdf"], world());
        assert_eq!(code, 1);
        assert!(err.contains("is not a folder or a note"), "{err}");
        assert!(!d.join("x.txt").exists() && !d.join("m.pdf").exists());
    }

    /// A vault whose note has a web image that the cache holds and one that cannot be had.
    fn web_vault(tag: &str) -> (test_dir::TestDir, &'static str, &'static str, crate::web_images::testing::JobDirGuard) {
        let (hit, miss) = ("https://example.invalid/hit.png", "https://example.invalid/miss.png");
        let d = vault(tag);
        std::fs::write(d.join("v/Web.md"), format!("# Web\n\n![Sea]({hit})\n\n![Gone]({miss})\n")).unwrap();
        let cache = d.join("web-cache");
        let web_dir = crate::web_images::testing::set_job_dir(&cache);
        crate::web_images::testing::cache_picture(&cache, hit);
        (d, hit, miss, web_dir)
    }

    fn at(d: &test_dir::TestDir) -> crate::actions::Env {
        let mut e = env(d);
        e.cwd = d.join("v");
        e
    }

    // spec: CLI-036, EDIT-186
    #[test]
    fn cli_036_export_pdf_prints_web_images_only_with_the_flag_and_a_failed_one_is_a_warning_and_the_export_finishes() {
        let (d, hit, miss, _web_dir) = web_vault("cli-web-pdf");
        let (code, out, err) = cli(&["export", "pdf", "Web.md", "-o", "../off.pdf", "--json"], at(&d));
        assert_eq!(code, 0, "{err}");
        let off: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(off["result"]["warnings"], serde_json::json!([]), "nothing is fetched without the flag: {off}");
        let (code, out, err) = cli(&["export", "pdf", "Web.md", "-o", "../on.pdf", "--web-images", "--json"], at(&d));
        assert_eq!(code, 0, "{err}");
        let on: serde_json::Value = serde_json::from_str(&out).unwrap();
        let warnings = on["result"]["warnings"].as_array().unwrap();
        assert!(warnings.len() == 1 && warnings[0].as_str().unwrap().contains(miss) && !warnings[0].as_str().unwrap().contains(hit), "{on}");
        assert!(err.contains("shale: warning:") && err.contains(miss), "{err}");
        let (on, off) = (std::fs::read(d.join("on.pdf")).unwrap(), std::fs::read(d.join("off.pdf")).unwrap());
        assert!(on.starts_with(b"%PDF") && on.len() > off.len(), "the picture is in the PDF only with the flag: {} {}", on.len(), off.len());
        std::fs::create_dir_all(d.join("v/Folder")).unwrap();
        std::fs::write(d.join("v/Folder/W.md"), format!("# W\n\n![Sea]({hit})\n\n![Gone]({miss})\n")).unwrap();
        // a folder (a book) has the same flag: the picture is in the book, a failed one is one warning
        let book = |name: &str, flag: bool| {
            let mut args = vec!["export", "pdf", "Folder", "-o", name, "--json"];
            if flag {
                args.push("--web-images");
            }
            let (code, out, err) = cli(&args, at(&d));
            assert_eq!(code, 0, "{err}");
            serde_json::from_str::<serde_json::Value>(&out).unwrap()
        };
        let (book_on, book_off) = (book("../book-on.pdf", true), book("../book-off.pdf", false));
        let warnings = book_on["result"]["warnings"].as_array().unwrap();
        assert!(warnings.len() == 1 && warnings[0].as_str().unwrap().contains(miss) && !warnings[0].as_str().unwrap().contains("keeps the links"), "{book_on}");
        assert_eq!(book_off["result"]["warnings"], serde_json::json!([]), "{book_off}");
        let (on, off) = (std::fs::read(d.join("book-on.pdf")).unwrap(), std::fs::read(d.join("book-off.pdf")).unwrap());
        assert!(on.len() > off.len(), "the picture is in the book only with the flag: {} {}", on.len(), off.len());
    }

    // spec: CLI-036, EDIT-186
    #[test]
    fn cli_036_export_site_includes_web_images_with_the_flag_and_without_it_they_stay_links() {
        let (d, _hit, miss, _web_dir) = web_vault("cli-web-site");
        let (code, out, err) = cli(&["export", "site", "../off", "--json"], at(&d));
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(!doc["result"]["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("could not be included")), "{doc}");
        let off_media = doc["result"]["outcome"]["media"].clone();
        let (code, out, err) = cli(&["export", "site", "../on", "--web-images", "--json"], at(&d));
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(doc["result"]["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(miss)), "{doc}");
        assert_eq!((doc["result"]["outcome"]["media"].clone(), off_media), (1.into(), 0.into()), "the picture is published with the site only with the flag");
        // the flag is the same on a dry run, which writes nothing
        let (code, _, err) = cli(&["export", "site", "../dry", "--web-images", "--dry-run"], at(&d));
        assert_eq!(code, 0, "{err}");
        assert!(!d.join("dry").exists());
    }

    // spec: CLI-031, DOCX-002, CLI-036
    #[test]
    fn cli_031_export_docx_writes_the_word_file_of_a_note_with_web_images_only_on_request() {
        let (d, _hit, miss, _web_dir) = web_vault("cli-docx");
        let (code, out, err) = cli(&["export", "docx", "Web.md", "-o", "../x.txt"], at(&d));
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(err.contains("ending in .docx, not ../x.txt"), "{err}");
        let (code, _, err) = cli(&["export", "docx", "Sub", "-o", "../s.docx"], at(&d));
        assert_eq!(code, 1);
        assert!(err.contains("is not a note"), "{err}");
        // without pandoc: the reason, and nothing is written
        let mut gone = at(&d);
        gone.config.pandoc_path = d.join("no-pandoc").to_string_lossy().into_owned();
        let (code, _, err) = cli(&["export", "docx", "Web.md", "-o", "../w.docx"], gone);
        assert_eq!(code, 1);
        assert!(err.contains("pandoc was not found") && !d.join("w.docx").exists(), "{err}");
        // with the real pandoc
        let Some(pandoc) = crate::import::docx::locate("") else {
            eprintln!("skipping: pandoc is not installed here");
            return;
        };
        let world = || {
            let mut e = at(&d);
            e.config.pandoc_path = pandoc.to_string_lossy().into_owned();
            e
        };
        let (code, out, err) = cli(&["export", "docx", "Web.md", "-o", "../off.docx"], world());
        assert_eq!(code, 0, "{err}");
        assert!(out.starts_with("Wrote ") && out.trim_end().ends_with("off.docx."), "{out}");
        let off = std::fs::read(d.join("off.docx")).unwrap();
        assert!(off.starts_with(b"PK") && !String::from_utf8_lossy(&off).contains("word/media/"), "no picture without the flag");
        let (code, out, err) = cli(&["export", "docx", "Web.md", "-o", "../on.docx", "--web-images", "--json"], world());
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(doc["result"]["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains(miss)), "{doc}");
        assert!(String::from_utf8_lossy(&std::fs::read(d.join("on.docx")).unwrap()).contains("word/media/"), "the picture is in the file with the flag");
    }

    fn json(out: &str) -> serde_json::Value {
        serde_json::from_str(out).unwrap()
    }

    // spec: CLI-037
    #[test]
    fn cli_037_export_pdf_names_its_engine_builtin_is_the_default_and_a_template_needs_another_engine() {
        let d = vault("cli-engine-builtin");
        let (code, out, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--json"], at(&d));
        assert_eq!(code, 0, "{err}");
        assert_eq!(json(&out)["result"]["outcome"]["engine"], "builtin");
        let (code, out, err) = cli(&["export", "pdf", "Sub", "-o", "../book.pdf", "--engine", "builtin", "--json"], at(&d));
        assert_eq!(code, 0, "{err}");
        assert_eq!(json(&out)["result"]["outcome"]["engine"], "builtin");
        // an engine that does not exist, and a template of the built-in one, are usage errors; nothing is written
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../x.pdf", "--engine", "word"], at(&d));
        assert_eq!(code, 2);
        assert!(err.contains("--engine takes builtin, latex or typst, not word"), "{err}");
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../x.pdf", "--template", "thesis"], at(&d));
        assert_eq!(code, 2);
        assert!(err.contains("--template needs --engine latex or --engine typst"), "{err}");
        assert!(!d.join("x.pdf").exists());
    }

    // spec: CLI-037
    #[test]
    fn cli_037_the_engine_typst_takes_a_folder_as_a_thesis_or_an_article_but_not_as_slides() {
        let d = vault("cli-engine-typst-folder");
        let (code, _, err) = cli(&["export", "pdf", "Sub", "-o", "../book.pdf", "--engine", "typst", "--template", "Slides"], at(&d));
        assert_eq!(code, 2, "{err}");
        assert!(err.contains("takes a note, not a folder") && err.contains("slides take a single note"), "{err}");
        assert!(!d.join("book.pdf").exists());
    }

    /// The environment of the vault `d` with the real Typst add-on served in process as its engine (the helper is a dev-dependency).
    fn with_engine(d: &test_dir::TestDir) -> crate::actions::Env {
        let mut e = at(d);
        let data = d.join("engine-data");
        e.typst_engine = Some(std::sync::Arc::new(move || Ok(crate::pdf::typst::test_engine::slot(&data))));
        e
    }

    // spec: DATA-040, CLI-037, EXT-221
    #[test]
    fn data_040_a_typst_export_of_the_command_line_compiles_again_after_a_holder() {
        let d = vault("cli-typst-one-state");
        std::fs::write(d.join("v/Plain.md"), "# Plain\n").unwrap();
        for (source, out) in [("Sub/C.md", "note.pdf"), ("Sub", "folder.pdf")] {
            // (a file the export does not need: the holder ends the first try only when it is proven, so the engine was used)
            let reads = crate::one_state::holder_in_the_middle(&d.join("v"), "Plain.md");
            let file = format!("../{out}");
            let mut env = at(&d);
            let (slot, runs) = crate::pdf::typst::test_engine::recorded(&d.join("engine-data"));
            env.typst_engine = Some(std::sync::Arc::new(move || Ok(slot.clone())));
            let (code, _, err) = cli(&["export", "pdf", source, "-o", &file, "--engine", "typst"], env);
            assert_eq!((code, reads.load(std::sync::atomic::Ordering::SeqCst)), (0, 2), "{source}: {err}");
            // the file is what the second compile made
            let runs = runs.lock().unwrap();
            assert_eq!(runs.len(), 2, "{source}");
            assert_eq!(std::fs::read(d.join(out)).unwrap(), runs[1].1, "{source}");
        }
    }

    // spec: CLI-037, TYP-005, BOOK-028
    #[test]
    fn cli_037_the_engine_typst_makes_the_book_of_a_folder_with_its_chapters_in_order() {
        let d = vault("cli-engine-typst-book");
        std::fs::write(d.join("v/Sub/index.md"), "---\ntitle: The Book\nauthor: Ada\n---\n\nThe folder note.\n").unwrap();
        std::fs::write(d.join("v/Sub/D.md"), "# D\n\n## Section\n\nMore text.\n").unwrap();
        for (name, template) in [("default", None), ("pub", Some("pub"))] {
            let file = format!("../{name}.pdf");
            let mut args = vec!["export", "pdf", "Sub", "-o", file.as_str(), "--engine", "typst", "--json"];
            if let Some(t) = template {
                args.extend(["--template", t]);
            }
            let (code, out, err) = cli(&args, with_engine(&d));
            assert_eq!(code, 0, "{name}: {err}");
            let outcome = &json(&out)["result"]["outcome"];
            assert_eq!((outcome["engine"].as_str(), outcome["source"].as_str()), (Some("typst"), Some("folder")));
            let pdf = std::fs::read(d.join(format!("{name}.pdf"))).unwrap();
            assert!(pdf.starts_with(b"%PDF") && String::from_utf8_lossy(&pdf).contains("Typst"), "{name}: made by Typst");
        }
    }

    // spec: CLI-037, TYP-004
    #[test]
    fn cli_037_the_engine_typst_makes_the_pdf_of_a_note_with_the_template_of_the_dialog() {
        let d = vault("cli-engine-typst");
        std::fs::write(d.join("v/T.md"), "---\ntitle: A Title\nauthor: Ada\n---\n\n# A Title\n\n## First\n\nText.\n").unwrap();
        let mut sizes = Vec::new();
        for (name, template) in [("default", None), ("thesis", Some("thesis")), ("pub", Some("pub")), ("slides", Some("Slides"))] {
            let file = format!("../{name}.pdf");
            let mut args = vec!["export", "pdf", "T.md", "-o", file.as_str(), "--engine", "typst", "--json"];
            if let Some(t) = template {
                args.extend(["--template", t]);
            }
            let (code, out, err) = cli(&args, with_engine(&d));
            assert_eq!(code, 0, "{name}: {err}");
            assert_eq!(json(&out)["result"]["outcome"]["engine"], "typst");
            let pdf = std::fs::read(d.join(format!("{name}.pdf"))).unwrap();
            assert!(pdf.starts_with(b"%PDF"), "{name}");
            sizes.push(pdf.len());
        }
        assert_eq!(sizes[0], sizes[1], "the dialog's first template is the default");
        assert!(sizes[1] != sizes[3], "the template is the one that was named: {sizes:?}");
        // a template that does not exist is a usage error that lists the ones there are
        let (code, _, err) = cli(&["export", "pdf", "T.md", "-o", "../no.pdf", "--engine", "typst", "--template", "fancy"], with_engine(&d));
        assert_eq!(code, 2);
        assert!(err.contains("There is no Typst template fancy: thesis (Thesis), pub (Article), beamer (Slides)"), "{err}");
        assert!(!d.join("no.pdf").exists());
    }

    // spec: EXT-227, CLI-037
    #[test]
    fn ext_227_export_pdf_engine_typst_without_the_add_on_prints_the_hint_exits_1_and_writes_nothing() {
        let d = vault("cli-engine-typst-off");
        use crate::extension::engine::{catalog::Missing, run::EngineError};
        let missing = |m: Missing| {
            let mut e = at(&d);
            e.typst_engine = Some(std::sync::Arc::new(move || Err(EngineError::Missing(m.clone()))));
            e
        };
        for (what, args) in [("a note", ["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--engine", "typst"]), ("a folder", ["export", "pdf", "Sub", "-o", "../c.pdf", "--engine", "typst"])] {
            let (code, out, err) = cli(&args, missing(Missing::NotInstalled));
            assert_eq!((code, out.as_str()), (1, ""), "{what}: {err}");
            assert!(err.contains("--engine typst needs the Typst add-on, which is not installed") && err.contains("Settings → Add-ons") && err.contains("--engine builtin or latex"), "{what}: {err}");
            assert!(!d.join("c.pdf").exists(), "{what}: no file is left");
        }
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--engine", "typst"], missing(Missing::Off { addon: "typst".into(), addon_name: "Typst".into() }));
        assert_eq!(code, 1);
        assert!(err.contains("needs the Typst add-on, which is switched off") && err.contains("turn it on"), "{err}");
        assert!(!d.join("c.pdf").exists());
        // the built-in engine does not look for the add-on
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../b.pdf"], at(&d));
        assert_eq!(code, 0, "{err}");
    }

    /// A TeX that is a folder of fake programs (`lualatex` answers the probe and makes a PDF of the document it was given, which
    /// it keeps as `tex/main.tex`) and a vault with a set `mine` of two kinds: an article of the class `my` and a book of the
    /// class `mybook`. Returns the folder of the programs.
    #[cfg(unix)]
    fn latex_vault(tag: &str) -> (test_dir::TestDir, std::path::PathBuf) {
        let d = vault(tag);
        let bin = d.join("tex/bin");
        let script = |name: &str, body: &str| crate::test_exec::write_script(&bin.join(name), &format!("#!/bin/sh\n{body}\n"));
        script(
            "lualatex",
            &format!(
                "case \"$*\" in *SHALE-KERNEL*) echo 'SHALE-KERNEL 2030-01-01'; exit 0;; esac\nfor a; do last=$a; done\nstem=${{last%.tex}}\ncp \"$last\" '{}'\necho '%PDF-1.5 fake' > \"$stem.pdf\"\n: > \"$stem.log\"",
                d.join("tex/main.tex").display()
            ),
        );
        script("biber", "echo 'biber version: 2.21'");
        let files: String = crate::pdf::tex::engine::CHECKED.iter().map(|(_, f)| format!("echo /texmf/{f}\n")).collect();
        script("kpsewhich", &files);
        let set = d.join("v/templates/tex/mine");
        std::fs::create_dir_all(set.join("tex")).unwrap();
        std::fs::create_dir_all(set.join("kinds")).unwrap();
        std::fs::write(set.join("set.toml"), "name = \"Mine\"\nversion = \"1.0\"\nimported_at = \"2026-11-27\"\n\n[source]\nkind = \"local\"\npath = \"/somewhere/set.zip\"\n").unwrap();
        std::fs::write(set.join("kinds/article.toml"), "name = \"Article\"\nmapping = \"article\"\nclass = \"my\"\n").unwrap();
        std::fs::write(set.join("kinds/book.toml"), "name = \"Book\"\nmapping = \"book\"\nclass = \"mybook\"\n").unwrap();
        (d, bin)
    }

    /// The world of a command that finds its TeX in `bin`.
    #[cfg(unix)]
    fn tex_at(d: &test_dir::TestDir, bin: &std::path::Path) -> crate::actions::Env {
        let mut e = at(d);
        e.tex_path = Some(bin.as_os_str().to_os_string());
        // the LaTeX add-on in process compiles it, on the fake programs (EXT-267)
        let data = d.join("addon-data");
        e.latex_addon = Some(std::sync::Arc::new(move || Ok(crate::pdf::tex::test_addon::addon(&data))));
        e
    }

    // spec: EXT-275, CLI-037
    #[cfg(unix)]
    #[test]
    fn ext_275_export_pdf_engine_latex_without_the_add_on_prints_the_hint_exits_1_and_writes_nothing() {
        let (d, bin) = latex_vault("cli-engine-latex-missing");
        std::fs::write(d.join("v/Plain.md"), "# Plain\n\nText.\n").unwrap();
        let without = |note: crate::pdf::export_dialog::EngineNote| {
            let mut e = tex_at(&d, &bin);
            e.latex_addon = Some(std::sync::Arc::new(move || Err(note.clone())));
            e
        };
        let missing = crate::latex_engine::note_of(&crate::extension::engine::catalog::Missing::NotInstalled);
        let (code, _, err) = cli(&["export", "pdf", "Plain.md", "-o", "../m.pdf", "--engine", "latex"], without(missing));
        assert_eq!(code, 1, "{err}");
        assert!(err.contains("--engine latex needs the LaTeX add-on, which is not installed") && err.contains("Settings → Add-ons") && err.contains("--engine builtin or typst"), "{err}");
        let off = crate::latex_engine::note_of(&crate::extension::engine::catalog::Missing::Off { addon: "latex".into(), addon_name: "LaTeX".into() });
        let (code, _, err) = cli(&["export", "pdf", "Sub", "-o", "../s.pdf", "--engine", "latex"], without(off));
        assert_eq!(code, 1, "{err}");
        assert!(err.contains("which is switched off") && err.contains("turn it on"), "{err}");
        assert!(!d.join("m.pdf").exists() && !d.join("s.pdf").exists(), "nothing was written");
        // the built-in engine does not look for the add-on
        let (code, _, err) = cli(&["export", "pdf", "Plain.md", "-o", "../b.pdf"], without(crate::latex_engine::note_of(&crate::extension::engine::catalog::Missing::NotInstalled)));
        assert_eq!(code, 0, "{err}");
    }

    /// The `\documentclass` line the fake LuaLaTeX was last given.
    #[cfg(unix)]
    fn class_made(d: &test_dir::TestDir) -> String {
        let tex = std::fs::read_to_string(d.join("tex/main.tex")).unwrap();
        tex.lines().find(|l| l.starts_with("\\documentclass")).unwrap_or_default().to_string()
    }

    // spec: CLI-037, TEX-004
    #[cfg(unix)]
    #[test]
    fn cli_037_the_engine_latex_compiles_a_note_with_the_set_and_kind_of_the_template_option_or_of_the_note() {
        let (d, bin) = latex_vault("cli-engine-latex");
        std::fs::write(d.join("v/Plain.md"), "# Plain\n\nText.\n").unwrap();
        std::fs::write(d.join("v/Noted.md"), "---\nlatex-template: mine/book\n---\n\n# Noted\n\nText.\n").unwrap();
        let run = |args: &[&str]| {
            let (code, out, err) = cli(&[args, &["--json"]].concat(), tex_at(&d, &bin));
            assert_eq!(code, 0, "{err}");
            json(&out)
        };
        // without --template: the dialog's own choice, the set's article
        let r = run(&["export", "pdf", "Plain.md", "-o", "../plain.pdf", "--engine", "latex"]);
        assert_eq!((&r["result"]["outcome"]["engine"], &r["result"]["outcome"]["source"]), (&"latex".into(), &"note".into()));
        assert!(std::fs::read(d.join("plain.pdf")).unwrap().starts_with(b"%PDF"));
        assert!(class_made(&d).contains("{my}"), "{}", class_made(&d));
        // --template set/kind, a set alone and a kind alone
        run(&["export", "pdf", "Plain.md", "-o", "../b.pdf", "--engine", "latex", "--template", "mine/book"]);
        assert!(class_made(&d).contains("{mybook}"), "{}", class_made(&d));
        run(&["export", "pdf", "Plain.md", "-o", "../a.pdf", "--engine", "latex", "--template", "mine"]);
        assert!(class_made(&d).contains("{my}"), "{}", class_made(&d));
        run(&["export", "pdf", "Plain.md", "-o", "../k.pdf", "--engine", "latex", "--template", "book"]);
        assert!(class_made(&d).contains("{mybook}"), "{}", class_made(&d));
        // the note's own latex-template, which --template overrides
        run(&["export", "pdf", "Noted.md", "-o", "../n.pdf", "--engine", "latex"]);
        assert!(class_made(&d).contains("{mybook}"), "{}", class_made(&d));
        run(&["export", "pdf", "Noted.md", "-o", "../n2.pdf", "--engine", "latex", "--template", "mine/article"]);
        assert!(class_made(&d).contains("{my}"), "{}", class_made(&d));
        // a folder is a book of the kinds that can hold one
        let r = run(&["export", "pdf", "Sub", "-o", "../sub.pdf", "--engine", "latex", "--template", "mine/book"]);
        assert_eq!(r["result"]["outcome"]["source"], "folder");
        assert!(std::fs::read(d.join("sub.pdf")).unwrap().starts_with(b"%PDF") && class_made(&d).contains("{mybook}"));
        // a template the vault does not have is a usage error that lists the ones it has
        let (code, _, err) = cli(&["export", "pdf", "Plain.md", "-o", "../no.pdf", "--engine", "latex", "--template", "nope/x"], tex_at(&d, &bin));
        assert_eq!(code, 2);
        assert!(err.contains("There is no LaTeX template “nope/x” in this vault: mine/article, mine/book"), "{err}");
        assert!(!d.join("no.pdf").exists());
    }

    // spec: CLI-021, CLI-037
    #[cfg(unix)]
    #[test]
    fn cli_021_export_pdf_engine_latex_follows_the_print_toc_of_the_note_and_the_setting_of_numbered_headings() {
        let (d, bin) = latex_vault("cli-engine-latex-options");
        std::fs::write(d.join("v/Plain.md"), "# Alpha\n\nText.\n").unwrap();
        std::fs::write(d.join("v/NoToc.md"), "---\nprint-toc: false\n---\n\n# Alpha\n\nText.\n").unwrap();
        let made = |source: &str, numbered: bool, template: &str| {
            let mut e = tex_at(&d, &bin);
            e.config.numbered_headings = numbered;
            let (code, _, err) = cli(&["export", "pdf", source, "-o", "../out.pdf", "--replace", "--engine", "latex", "--template", template], e);
            assert_eq!(code, 0, "{err}");
            std::fs::read_to_string(d.join("tex/main.tex")).unwrap()
        };
        let contents = |tex: &str| tex.lines().any(|l| l == "\\tableofcontents");
        // the break: in `export_tex::export` give a note `base.with_toc_break_property(text)` instead of `base.with_note_properties(text)`
        assert!(contents(&made("Plain.md", true, "mine/article")));
        let tex = made("NoToc.md", true, "mine/article");
        assert!(!contents(&tex), "{tex}");
        // the break: leave `numbered_headings: ctx.env.config.numbered_headings` out of `export_tex::export`
        let (on, off) = (made("Plain.md", true, "mine/article"), made("Plain.md", false, "mine/article"));
        assert!(on.contains("\\section{Alpha}") && off.contains("\\section*{Alpha}"), "{off}");
        // the fonts of a note's properties, from the vault's `fonts/`
        const BASE: &[u8] = include_bytes!("../../assets/fonts/LiberationSerif-Regular.ttf");
        crate::fonts::test_fonts::Spec::new("Test Own", 400, false).write_on(BASE, &d.join("v/fonts"), "own.ttf");
        std::fs::write(d.join("v/Fonted.md"), "---\nprint-font: fonts/own.ttf\n---\n\n# Alpha\n\nText.\n").unwrap();
        // the break: give `writer::write` in `export_tex::export` `fonts: None`
        let tex = made("Fonted.md", true, "mine/article");
        assert!(tex.lines().any(|l| l.starts_with("\\setmainfont{") && l.contains("Path=./")), "{tex}");
        // a folder is numbered by the setting too
        let (on, off) = (made("Sub", true, "mine/book"), made("Sub", false, "mine/book"));
        assert!(on.contains("\\chapter{C}") && off.contains("\\chapter*{C}"), "{off}");
    }

    // spec: CLI-037, TEX-001
    #[test]
    fn cli_037_the_engine_latex_without_a_tex_fails_with_the_reason() {
        let d = vault("cli-engine-latex-missing");
        // the add-on is there (in process), the TeX is not
        let mut env = at(&d);
        let data = d.join("addon-data");
        env.latex_addon = Some(std::sync::Arc::new(move || Ok(crate::pdf::tex::test_addon::addon(&data))));
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--engine", "latex"], env);
        assert_eq!(code, 1);
        assert!(err.contains("No TeX can be used for --engine latex") && err.contains("no lualatex in PATH"), "{err}");
        assert!(!d.join("c.pdf").exists());
    }

    // spec: CLI-037
    #[cfg(unix)]
    #[test]
    fn cli_037_the_engine_latex_in_a_vault_without_a_template_set_says_to_import_one() {
        let (d, bin) = latex_vault("cli-engine-latex-no-set");
        std::fs::remove_dir_all(d.join("v/templates")).unwrap();
        let (code, _, err) = cli(&["export", "pdf", "Sub/C.md", "-o", "../c.pdf", "--engine", "latex"], tex_at(&d, &bin));
        assert_eq!(code, 1);
        assert!(err.contains("no LaTeX template set"), "{err}");
    }

    // spec: DATA-040, CLI-021, CLI-031, CLI-037
    #[test]
    fn data_040_the_pdf_and_word_exports_of_the_command_line_read_again_after_a_holder() {
        let d = vault("cli-export-one-state");
        let world = || {
            let mut e = env(&d);
            e.cwd = d.join("v");
            // no pandoc: a file that cannot be run, so the Word export reads and then fails
            std::fs::write(d.join("no-pandoc"), "").unwrap();
            e.config.pandoc_path = d.join("no-pandoc").to_string_lossy().into_owned();
            e
        };
        for (args, code) in [(["export", "pdf", "Sub/C.md", "--out", "../note.pdf"], 0), (["export", "pdf", "Sub", "--out", "../folder.pdf"], 0), (["export", "docx", "Sub/C.md", "--out", "../note.docx"], 1)] {
            let reads = crate::one_state::holder_in_the_middle(&d.join("v"), "Sub/C.md");
            let (got, _, err) = cli(&args, world());
            assert_eq!((got, reads.load(std::sync::atomic::Ordering::SeqCst)), (code, 2), "{args:?} {err}");
        }
    }

    // spec: DATA-040, SYNC-200
    #[test]
    fn data_040_an_export_of_the_command_line_is_refused_while_a_pull_is_not_finished() {
        let d = vault("cli-export-pending-pull");
        let world = || {
            let mut e = env(&d);
            e.cwd = d.join("v");
            e
        };
        std::fs::create_dir_all(d.join("v").join(".git")).unwrap();
        let note = d.join("v").join(".git").join(crate::git::MERGE_NOTE);
        std::fs::write(&note, "{}").unwrap();
        let args = ["export", "pdf", "Sub/C.md", "--out", "../note.pdf"];
        let (code, _, err) = cli(&args, world());
        assert!(code != 0 && err.contains(&crate::i18n::tr("pull-pending")), "{code} {err}");
        assert!(!d.join("note.pdf").exists(), "nothing was written");
        std::fs::remove_file(note).unwrap();
        let (code, _, err) = cli(&args, world());
        assert_eq!(code, 0, "{err}");
        assert!(d.join("note.pdf").exists());
    }
}
