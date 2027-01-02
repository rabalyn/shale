//! `import files` (CLI-025): the import of the Import dialog (IMP-001, IMP-033), for files named on
//! the command line, under the exclusive vault lock (CLI-013). The settings of the dialog's boxes are
//! the ones of the settings (header list, signatures, quoted mails, Word files, outside files).

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::import::{self, Item};
use crate::vault::{rel_to_string, Vault};
use serde_json::json;
use std::path::PathBuf;

/// What an item will be, in a few words.
fn describe(it: &Item) -> String {
    format!("{} “{}”", it.kind(), it.title)
}

/// What the dialog does to its items before they are shown: Word files, what was imported before, the continued
/// threads, the people, and the presets of the settings.
fn prepare(vault: &Vault, items: &mut Vec<Item>, cfg: &crate::config::Config, books: &[String], formats: &crate::extension::diagram::Formats) {
    let word = if cfg.docx_import { import::Word::On(import::docx::locate(&cfg.pandoc_path)) } else { import::Word::Off };
    import::word_items(items, &word);
    import::diagram_items(items, &|p| formats.format_for(p).map(|m| m.suffix.to_string()));
    import::mark_duplicates(vault, items);
    import::find_continues(vault, items);
    import::find_people(vault, books, items);
    import::preset_how(items, cfg.outside_files.preset());
    import::apply_skip_signatures(items, cfg.import_skip_signatures);
}

/// `import files <files…> --folder <folder> [--tag <tag>]…`: each mail, event, note (`.md`), picture, PDF,
/// sound, video and Word file becomes what the dialog makes of it; other files are saved as attachments of
/// one note. What was imported before (a message, an event) is skipped. `--dry-run` lists what would be
/// made. Ends 3 when something was made and something failed, 1 when nothing was.
pub fn files(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let vault_root = ctx.vault(None)?;
    let folder = import::clean_folder(inv.value("folder").unwrap_or_default()).map_err(|e| Failure::usage(format!("--folder: {e}")))?;
    let tags = import::parse_tags(&inv.opts.iter().filter(|(k, _)| *k == "tag").filter_map(|(_, v)| v.as_deref()).collect::<Vec<_>>().join(","));
    let paths: Vec<PathBuf> = inv.args.iter().map(|a| ctx.path(a)).collect();
    let cfg = &ctx.env.config;
    let lock = if ctx.global.dry_run { None } else { Some(ctx.exclusive_lock(&vault_root)?) };
    // the writes hold the lock on the vault's files too (SYNC-150): in the window the command waits in steps for a running job
    let tree = lock.as_ref().map(|l| l.tree(&ctx.cancel)).transpose()?;
    let mut vault = Vault::open_existing(&vault_root).map_err(|e| Failure::failed(format!("could not open {}: {e}", vault_root.display())))?;
    let (mut items, mut problems) = import::items_from_paths(&paths);
    let settings = crate::vault_state::load::<crate::vault_state::VaultSettings>(&crate::vault_state::VaultData::settings_path(&vault_root)).value;
    let books = settings.book_folders();
    // what the installed add-ons claim, of those that are switched on (EXT-519)
    let formats = crate::extension::app::AddonsApp::real(ctx.env.data_dir.clone()).file_formats(&cfg.enabled_addons, &Default::default());
    prepare(&vault, &mut items, cfg, &books, &formats);
    let mut warnings: Vec<String> = items.iter().filter_map(Item::warning).collect();
    let (skipped, todo): (Vec<&Item>, Vec<&Item>) = items.iter().partition(|i| !i.include);
    let mut text = String::new();
    for it in &skipped {
        let was = it.already.as_ref().map(|p| format!(" as {}", rel_to_string(p))).unwrap_or_default();
        text.push_str(&format!("skipped {}: imported before{was}\n", describe(it)));
    }
    // a mail, an event or a post goes below its source folder, in its year and month; `--folder` is then a subfolder of it (IMP-006)
    let todo_items: Vec<Item> = todo.iter().map(|i| (*i).clone()).collect();
    let mode = import::addon::of_items(&todo_items);
    let target_folder = match mode {
        Some(m) => crate::addons::source_path(&vault_root, &settings, m, "").map(|p| p.as_path().join(&folder)).map_err(|e| Failure::failed(e.to_string()))?,
        None => folder.clone(),
    };
    let place = if target_folder.as_os_str().is_empty() { "the vault".to_string() } else { format!("“{}”", rel_to_string(&target_folder)) };
    if ctx.global.dry_run {
        for it in &todo {
            text.push_str(&format!("would import {} into {place}\n", describe(it)));
        }
        text.push_str(&format!("{} item(s) would be imported.", todo.len()));
        warnings.append(&mut problems);
        let data = json!({ "vault": vault_root, "wouldImport": todo.iter().map(|i| describe(i)).collect::<Vec<_>>(), "skipped": skipped.len() });
        return Ok(Outcome { warnings, ..Outcome::new(text, data) });
    }
    if todo.is_empty() {
        // nothing to make: told as it is; an unreadable file is a failure
        text.push_str("Nothing was imported.");
        if !problems.is_empty() {
            return Err(Failure::failed(format!("{}\nNothing was imported.", problems.join("\n"))));
        }
        let data = json!({ "vault": vault_root, "notes": [], "files": [], "linked": [], "skipped": skipped.len() });
        return Ok(Outcome { warnings, ..Outcome::new(text, data) });
    }
    (ctx.say)(&format!("importing {} item(s) into {place}", todo.len()));
    let opts = import::Options {
        folder: if mode.is_some() { Default::default() } else { folder.clone() },
        addons_folder: settings.addons_folder.clone(),
        mail_free: if mode == Some(crate::source_folders::Source::MailImport) { rel_to_string(&folder) } else { String::new() },
        social_free: if mode == Some(crate::source_folders::Source::SocialImport) { rel_to_string(&folder) } else { String::new() },
        tags,
        keep_original: true,
        keep_docx: true,
        people_dir: settings.new_contact_folder(),
        other_books: books,
        header_list: cfg.import_header_list,
        cut: import::mail_segments::TextCut { skip_signatures: cfg.import_skip_signatures, leave_out_quoted: cfg.import_leave_out_quoted },
        // the command line has no window to keep waiting: it reads the files it may link, under the exclusive vault lock it holds anyway (IMP-101)
        reuse: crate::media::dedup::Reuse::Read,
    };
    let Some(tree) = tree else { return Err(Failure::failed("The vault's files are not locked, so nothing was imported.")) };
    let done = import::import(&tree, &mut vault, &todo_items, &opts);
    drop(tree);
    drop(lock);
    for n in &done.notes {
        text.push_str(&format!("note {}\n", rel_to_string(n)));
    }
    for f in &done.files {
        text.push_str(&format!("file {}\n", rel_to_string(f)));
    }
    for l in &done.linked {
        text.push_str(&format!("linked {} ({})\n", l.link, l.path.display()));
    }
    let (n, f, l) = (done.notes.len(), done.files.len(), done.linked.len());
    if n + f + l == 0 {
        return Err(Failure::failed(if done.errors.is_empty() { "Nothing was imported.".to_string() } else { done.errors.join("\n") }));
    }
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let mut parts = vec![];
    if n > 0 {
        parts.push(format!("Imported {} into {place}", plural(n, "note", "notes")));
    }
    if f > 0 {
        parts.push(format!("saved {} to the media folder", plural(f, "file", "files")));
    }
    if l > 0 {
        parts.push(format!("linked {} where {}", plural(l, "file", "files"), if l == 1 { "it is" } else { "they are" }));
    }
    text.push_str(&format!("{}.", parts.join(", ")));
    // what could not be read, and what failed while importing
    let failed: Vec<String> = problems.into_iter().chain(done.errors).collect();
    let data = json!({
        "vault": vault_root,
        "notes": done.notes,
        "files": done.files,
        "linked": done.linked.iter().map(|l| json!({ "link": l.link, "path": l.path })).collect::<Vec<_>>(),
        "skipped": skipped.len(),
    });
    let exit = if failed.is_empty() { Exit::Done } else { Exit::Partly };
    Ok(Outcome { warnings, failed, exit: Some(exit), ..Outcome::new(text, data) })
}

/// The window or the command line cancelling an import, and the line of progress it says.
struct Cli<'a, 'b> {
    ctx: &'a Ctx<'b>,
}

impl crate::importers::run::Control for Cli<'_, '_> {
    fn cancelled(&self) -> bool {
        self.ctx.cancel.is_cancelled()
    }

    fn progress(&mut self, step: &str) {
        (self.ctx.say)(step);
    }
}

/// `import <importer> <source> --folder <folder>` (EXT-144, CLI-039): the importer of an add-on (named by its key `<add-on>/<id>` or its
/// `cli_alias`) reads a folder or an archive and proposes notes and files, which become a new folder of notes and files of the media folder
/// (IMP-088 to IMP-098, EXT-143 to EXT-148), under the exclusive vault lock (CLI-013). `--dry-run` reads and converts everything and says
/// what would be made.
pub fn addon(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    use crate::importers::{catalog, run::Stop, start};
    let vault_root = ctx.vault(None)?;
    let folder = import::clean_folder(inv.value("folder").unwrap_or_default()).map_err(|e| Failure::usage(format!("--folder: {e}")))?;
    let importer = catalog::find(&ctx.env.importers.importers(&ctx.env.config.enabled_addons), inv.arg(0).unwrap_or_default()).map_err(Failure::usage)?;
    // an importer of an add-on that is switched off does not run: the reason says how to turn it on, and nothing is started
    if let Some(why) = importer.off_reason() {
        return Err(Failure::failed(why));
    }
    let source = ctx.path(inv.arg(1).unwrap_or_default());
    let lock = if ctx.global.dry_run { None } else { Some(ctx.exclusive_lock(&vault_root)?) };
    // the importer writes while this is held (SYNC-150): in the window the command waits in steps for a running job
    let tree = lock.as_ref().map(|l| l.tree(&ctx.cancel)).transpose()?;
    (ctx.say)(&format!("reading {}", source.display()));
    let request = start::Request { importer: &importer, source: &source, vault_root: &vault_root, folder: &folder, dry_run: ctx.global.dry_run };
    let done = start::start(&ctx.env.importers.world(), &request, &mut Cli { ctx }).map_err(|stop| match stop {
        Stop::Cancelled => Failure::new(Exit::Interrupted, stop.to_string()),
        Stop::Failed(why) => Failure::failed(why),
    })?;
    drop(tree);
    drop(lock);
    let (place, s) = (&done.folder, &done.summary);
    let mut text = format!("{} {} into “{place}”.\n", if done.dry_run { "would import" } else { "Imported" }, s.headline);
    for line in &s.lines {
        text.push_str(line);
        text.push('\n');
    }
    let report = s.report.as_deref().map(|r| format!("{place}/{}", r.trim_end_matches(".md"))).unwrap_or_default();
    text.push_str(&if s.findings == 0 { "Nothing needed a report.".to_string() } else { format!("{} to look at, listed in “{report}”.", plural_things(s.findings)) });
    text.push('\n');
    let data = json!({
        "vault": vault_root,
        "importer": importer.key(),
        "folder": place,
        "notes": done.notes,
        "media": done.media,
        "summary": s.headline,
        "lines": s.lines,
        "findings": s.findings,
        "report": report,
        "dryRun": done.dry_run,
    });
    Ok(Outcome { warnings: s.notes.clone(), ..Outcome::new(text, data) })
}

/// "1 thing" or "3 things".
fn plural_things(n: u64) -> String {
    format!("{n} thing{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use crate::actions::test_support::{cli, env};
    use crate::vault_lock::VaultLock;

    const MAIL: &str = "From: Ada <ada@example.org>\r\nTo: me@example.org\r\nSubject: Plan\r\nDate: Thu, 20 Nov 2025 10:00:00 +0000\r\nMessage-ID: <plan-1@example.org>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello there.\r\n";

    fn world(tag: &str) -> (test_dir::TestDir, std::path::PathBuf) {
        let d = test_dir::TestDir::new(tag);
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        std::fs::create_dir_all(d.join("in")).unwrap();
        std::fs::write(d.join("in/plan.eml"), MAIL).unwrap();
        std::fs::write(d.join("in/Notes.md"), "# Notes\n\ntext\n").unwrap();
        let v = d.join("v");
        (d, v)
    }

    // spec: CLI-025, IMP-003, IMP-033
    #[test]
    fn cli_025_import_files_makes_notes_in_the_folder_with_the_tags_and_skips_what_was_imported_before() {
        let (d, v) = world("cli-import");
        let at = v.to_str().unwrap();
        let (mail, md) = (d.join("in/plan.eml"), d.join("in/Notes.md"));
        // a dry run lists and writes nothing
        let (code, out, err) = cli(&["import", "files", mail.to_str().unwrap(), md.to_str().unwrap(), "--folder", "Inbox", "--dry-run", "--vault", at], env(&d));
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("would import E-mail") && out.contains("would import Markdown note") && out.ends_with("2 item(s) would be imported.\n"), "{out}");
        assert!(!v.join("Inbox").exists() && !v.join("addons").exists());
        // the real import
        let (code, out, err) = cli(&["import", "files", mail.to_str().unwrap(), md.to_str().unwrap(), "--folder", "Inbox", "--tag", "plans", "--tag", "work, 2025x", "--vault", at], env(&d));
        assert_eq!(code, 0, "{err}");
        assert!(out.ends_with("Imported 2 notes into “Inbox”.\n"), "{out}");
        let note = std::fs::read_to_string(v.join("addons/Mail/2025/11/2025-11-20 Plan.md")).unwrap();
        assert!(note.contains("message-id: \"<plan-1@example.org>\"") && note.contains("tags: [plans, work, 2025x]"), "{note}");
        assert!(err.contains("importing 2 item(s)"), "{err}");
        // the same mail again is skipped, the other note gets a free name
        let (code, out, err) = cli(&["import", "files", mail.to_str().unwrap(), "--folder", "Inbox", "--json", "--vault", at], env(&d));
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!((&doc["result"]["outcome"]["notes"], &doc["result"]["outcome"]["skipped"]), (&serde_json::json!([]), &1.into()));
        // a folder outside the vault is a usage error
        let (code, _, err) = cli(&["import", "files", mail.to_str().unwrap(), "--folder", "../x", "--vault", at], env(&d));
        assert_eq!(code, 2, "{err}");
        // --folder is needed
        assert_eq!(cli(&["import", "files", mail.to_str().unwrap(), "--vault", at], env(&d)).0, 2);
    }

    // spec: CLI-025, IMP-031
    #[test]
    fn cli_025_pictures_are_saved_in_the_media_folder_and_a_file_that_is_not_there_fails() {
        let (d, v) = world("cli-import-media");
        let at = v.to_str().unwrap();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255])).save(d.join("in/pic.png")).unwrap();
        let mut e = env(&d);
        e.config.outside_files = crate::media::intake::OutsideFiles::Copy;
        let (code, out, err) = cli(&["import", "files", d.join("in/pic.png").to_str().unwrap(), "--folder", "/", "--vault", at], e);
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("file z_media/") && out.ends_with("saved 1 file to the media folder.\n"), "{out}");
        // nothing readable at all: exit 1 and the reason
        let (code, out, err) = cli(&["import", "files", d.join("in/none.eml").to_str().unwrap(), "--folder", "/", "--vault", at], env(&d));
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains("none.eml"), "{err}");
    }

    // spec: CLI-025, CLI-013
    #[test]
    fn cli_025_a_vault_a_window_has_open_is_busy_for_import() {
        let (d, v) = world("cli-import-busy");
        let at = v.to_str().unwrap();
        let window = VaultLock::acquire(&d.join("data"), &v, true, None).unwrap().unwrap();
        let (code, out, err) = cli(&["import", "files", d.join("in/plan.eml").to_str().unwrap(), "--folder", "/", "--vault", at], env(&d));
        assert_eq!((code, out.as_str()), (6, ""));
        assert!(err.contains("is in use"), "{err}");
        drop(window);
    }
}
