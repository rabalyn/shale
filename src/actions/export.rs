//! `export site`, `publish site` and `export pdf` (CLI-021): thin readers of the invocation around the
//! cores of `site_export/cli.rs` and `pdf/`.

use super::{Ctx, Failure, LineSink, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::pdf::export::ExportOptions;
use crate::pdf::note_export::{self, What, Work};
use crate::site_export::cli::{self as site, Args, PublishArgs};
use serde_json::json;
use std::path::Path;

/// `export site <out> [--dry-run]` (SITE-009, SITE-011).
pub fn site(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let args = Args { vault, out: ctx.path(inv.arg(0).unwrap_or_default()), dry_run: ctx.global.dry_run };
    let mut text = Vec::new();
    let mut sink = LineSink::new(ctx.say);
    let counts = site::export(&args, &ctx.env.config.media_libraries, &mut text, &mut sink)?;
    let data = json!({ "notes": counts.notes, "media": counts.media, "links": counts.links, "plainLinks": counts.plain, "out": args.out });
    Ok(Outcome { warnings: sink.warnings, ..Outcome::new(String::from_utf8_lossy(&text).trim_end(), data) })
}

/// `publish site [--take-over]` (SITE-066).
pub fn publish(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault = ctx.vault(None)?;
    let args = PublishArgs { vault, take_over: inv.flag("take-over") };
    let mut text = Vec::new();
    let mut sink = LineSink::new(ctx.say);
    site::publish(&args, &ctx.env.git, &ctx.env.config.media_libraries, &ctx.env.base, &mut text, &mut sink)?;
    let text = String::from_utf8_lossy(&text).trim_end().to_string();
    let data = json!({ "summary": text.lines().last().unwrap_or_default() });
    Ok(Outcome { warnings: sink.warnings, ..Outcome::new(text, data) })
}

/// `export pdf <note|folder> -o <file>` (BOOK-011, PDF-001): a note, or a folder as one book.
pub fn pdf(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let file = inv.value("out").unwrap_or_default();
    if !file.to_lowercase().ends_with(".pdf") {
        return Err(Failure::usage(format!("export pdf needs a file name ending in .pdf, not {file}")));
    }
    let source = inv.arg(0).unwrap_or_default();
    let (file, from) = (ctx.path(file), ctx.path(source));
    if !from.exists() {
        return Err(Failure::failed(format!("{} is not a folder or a note", from.display())));
    }
    let root = ctx.vault(Some(source))?;
    let rel = from.strip_prefix(&root).unwrap_or(Path::new("")).to_path_buf();
    let (kind, warnings) = if from.is_dir() {
        ("folder", crate::pdf::book_export::export_folder(&root, &rel, &file)?)
    } else if from.is_file() && from.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
        let text = crate::fsutil::read_to_string(&from).map_err(|e| Failure::failed(format!("could not read {}: {e}", from.display())))?;
        let name = from.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let work = Work { root, rel, name, opts: ExportOptions::for_note(), what: What::Note(text) };
        let made = note_export::make(&work, &ctx.cancel)?;
        crate::pdf::book_export::write_file(&file, &made.bytes)?;
        ("note", made.warnings)
    } else {
        return Err(Failure::failed(format!("{} is not a folder or a note (.md)", from.display())));
    };
    if ctx.cancel.is_cancelled() {
        return Err(Failure::new(Exit::Interrupted, "interrupted"));
    }
    Ok(Outcome { warnings, ..Outcome::new(format!("Wrote {}.", file.display()), json!({ "file": file, "source": kind })) })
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
}
