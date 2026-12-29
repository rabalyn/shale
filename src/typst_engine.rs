//! The Typst export's engine, from the add-ons' side (EXT-221 to EXT-227, ADR-0073, #1026): the export (`pdf::typst`) hands its files to an `Engine` and does not know the
//! add-ons; this is the engine that is made of one ticket of the installed Typst add-on (`extension::engine`). It puts the files into the read-only input folder of the
//! ticket (EXT-223: the pictures and the person's fonts are hard links, `main.typ`, the bibliography and the few fonts Shale brings are written), has the add-on compile it, and
//! turns what comes back into what the export has always had: a PDF with its warnings, or the compiler's messages. The window and the command line make the ticket where the
//! add-ons are and put it into the options of the export.

use crate::busy::Cancel;
use crate::extension::app::AddonsApp;
use crate::extension::engine::call::{ticket_source, today_option, Run, Ticket};
use crate::extension::engine::catalog::Missing;
use crate::extension::engine::folder::InputFolder;
use crate::extension::engine::run::EngineError;
use crate::pdf::export_dialog::EngineNote;
use crate::pdf::typst::compile::{Compiled, Engine, Input, Item, Slot};
use shale_source_protocol::{DiagnosticLevel, EngineAccepts, MAIN_TYPST};

/// One compile by the engine of an installed add-on.
pub struct AddonEngine(Ticket);

/// The ticket of one Typst export, as the engine the export's options carry: the add-on that is switched on and has the Typst engine, its folder and its launcher. `Missing` is
/// the error when there is none (EXT-227). An export that reads the vault again (DATA-040) gets a ticket of its own for each try ([`Slot::ready`]).
pub fn slot(addons: &AddonsApp, enabled: &[String]) -> Result<Slot, EngineError> {
    let source = ticket_source(addons, enabled, &EngineAccepts::Typst)?;
    let first = engine_of(source.ticket()?);
    Ok(Slot::renewed(first, move || source.ticket().map(engine_of).map_err(|e| e.to_string())))
}

/// The engine of one ticket.
pub fn engine_of(ticket: Ticket) -> AddonEngine {
    AddonEngine(ticket)
}

/// What the export dialog's note says of a missing engine add-on (EXT-227).
pub fn note_of(missing: &Missing) -> EngineNote {
    match missing {
        Missing::NotInstalled => EngineNote { addon: crate::pdf::typst::ADDON_ID.to_string(), name: crate::addon_settings::name_of(crate::pdf::typst::ADDON_ID), off: false },
        Missing::Off { addon, addon_name } => EngineNote { addon: addon.clone(), name: addon_name.clone(), off: true },
    }
}

/// The input folder of the job, filled (EXT-223): `main.typ`, the files, the fonts and the packages. (The benchmark of the folder preparation fills one without compiling.)
pub fn fill(folder: &mut InputFolder, input: &Input<'_>) -> Result<(), String> {
    folder.put_text(MAIN_TYPST, input.source.as_bytes())?;
    for (name, item) in input.files {
        put(folder, name, item)?;
    }
    for font in input.fonts {
        match &font.item {
            Item::Host(path) => folder.put_font(&font.name, path)?,
            Item::Text(bytes) => folder.put_text(&format!("fonts/{}", font.name), bytes)?,
        }
    }
    for p in &input.packages {
        folder.put_package(&p.name, &p.version, &p.dir)?;
    }
    Ok(())
}

fn put(folder: &mut InputFolder, name: &str, item: &Item) -> Result<(), String> {
    match item {
        Item::Text(bytes) => folder.put_text(name, bytes),
        Item::Host(path) => folder.put_file(name, path),
    }
}

/// The messages the compile ends with, as errors of the export.
fn errors_of(e: EngineError) -> Vec<String> {
    match e {
        EngineError::Failed { message, diagnostics, .. } => {
            let all: Vec<String> = diagnostics.into_iter().filter(|d| d.level == DiagnosticLevel::Error).map(|d| d.text).collect();
            if all.is_empty() {
                vec![message]
            } else {
                all
            }
        }
        EngineError::Cancelled => vec![crate::pdf::export::CANCELLED.to_string()],
        other => vec![other.to_string()],
    }
}

impl Engine for AddonEngine {
    fn compile(self: Box<Self>, input: &Input<'_>, cancel: &Cancel) -> Result<Compiled, Vec<String>> {
        let mut ticket = self.0;
        fill(ticket.folder(), input).map_err(|e| vec![format!("The files of the compile could not be put together ({e})")])?;
        let prepared = ticket.folder().prepared();
        tracing::info!(linked = prepared.linked, copied = prepared.copied, bytes_copied = prepared.bytes_copied, written = prepared.written, "typst input folder");
        let options = today_option(&input.today).map_err(|e| vec![e])?;
        let done = ticket.compile(Run { cancel, progress: &|_| {}, options }).map_err(errors_of)?;
        let warnings = done.diagnostics.into_iter().filter(|d| d.level == DiagnosticLevel::Warning).map(|d| d.text).collect();
        Ok(Compiled { pdf: done.pdf, pages: done.pages.map_or(0, |n| n as usize), warnings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DATA-040, EXT-221
    #[test]
    fn data_040_the_engine_of_an_installed_add_on_is_made_again_for_another_try() {
        let manifest = "\n[[engines]]\nid = \"typst\"\nname = \"Typst\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = { wall_seconds = 60, max_pages = 2000, max_bytes = 536870912 }\n";
        let f = crate::extension::app::testkit::with_manifest("typst-engine-again", "paper", "name = \"Paper\"", manifest);
        let slot = slot(&f.app, &["paper".to_string()]).unwrap_or_else(|e| panic!("{e}"));
        assert!(slot.take().is_some() && slot.take().is_none(), "one engine for one try");
        slot.ready().unwrap();
        assert!(slot.take().is_some(), "the next try has its own");
    }
    use crate::pdf::typst::compile::{Files, Package};
    use crate::pdf::typst::fonts::FontFile;
    use shale_source_protocol::Diagnostic;
    use std::path::Path;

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

    // spec: EXT-223
    #[test]
    fn ext_223_the_folder_of_an_export_holds_the_main_file_the_files_the_fonts_and_the_packages_and_a_picture_is_linked_not_copied() {
        let dir = test_dir::TestDir::new("typst-engine-fill");
        let picture = dir.join("plot.png");
        std::fs::write(&picture, vec![7u8; 3 << 20]).unwrap();
        let font = dir.join("Own.ttf");
        std::fs::write(&font, b"font").unwrap();
        let package = dir.join("pkg");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("typst.toml"), b"[package]").unwrap();
        std::fs::write(package.join("lib.typ"), b"#let x = 1").unwrap();
        let mut files = Files::new();
        files.insert("plot.png".into(), Item::Host(picture));
        files.insert("refs.bib".into(), Item::Text(b"@book{a}".to_vec()));
        files.insert("d-1.svg".into(), Item::Text(b"<svg/>".to_vec()));
        let fonts = [FontFile { name: "f0.ttf".into(), item: Item::Host(font) }, FontFile { name: "f1.ttf".into(), item: Item::Text(b"bundled".to_vec()) }];
        let packages = vec![Package { name: "cetz".into(), version: "0.3.0".into(), dir: package }];
        let input = Input { source: "= A\n", files: &files, fonts: &fonts, packages, today: "2026-12-12".into() };
        let mut folder = InputFolder::create(&dir.join("data")).unwrap();
        fill(&mut folder, &input).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(listing(&folder.dirs().input()), ["d-1.svg", "fonts/f0.ttf", "fonts/f1.ttf", "main.typ", "packages/preview/cetz/0.3.0/lib.typ", "packages/preview/cetz/0.3.0/typst.toml", "plot.png", "refs.bib"]);
        let made = folder.prepared();
        assert_eq!((made.linked, made.written), (4, 4), "the picture, the font of the person and the two files of the package are links; main.typ, the bibliography, the diagram and the font Shale brings are written: {made:?}");
        assert_eq!((made.copied, made.bytes_copied), (0, 0), "not one byte of the 3 MB picture was copied");
        // a name that leaves the folder is refused
        let mut again = Files::new();
        again.insert("../out.png".into(), Item::Text(Vec::new()));
        let bad = Input { files: &again, ..input };
        assert!(fill(&mut InputFolder::create(&dir.join("data")).unwrap(), &bad).is_err());
    }

    // spec: EXT-226
    #[test]
    fn ext_226_the_errors_of_the_export_are_the_messages_of_the_compiler_a_cancel_and_the_reason_otherwise() {
        let diagnostic = |level, text: &str| Diagnostic { level, file: None, line: None, text: text.to_string(), missing: None };
        let failed = EngineError::Failed { message: "first".into(), diagnostics: vec![diagnostic(DiagnosticLevel::Error, "a"), diagnostic(DiagnosticLevel::Warning, "w"), diagnostic(DiagnosticLevel::Error, "b")], log: None };
        assert_eq!(errors_of(failed), ["a", "b"], "the errors, not the warnings");
        assert_eq!(errors_of(EngineError::Failed { message: "only the message".into(), diagnostics: Vec::new(), log: None }), ["only the message"]);
        assert_eq!(errors_of(EngineError::Cancelled), [crate::pdf::export::CANCELLED]);
        assert_eq!(errors_of(EngineError::Limit("too long".into())), ["too long"]);
        assert_eq!(errors_of(EngineError::Missing(Missing::NotInstalled)), [Missing::NotInstalled.to_string()]);
    }

    // spec: EXT-227
    #[test]
    fn ext_227_the_note_names_the_add_on_that_is_missing_or_off() {
        let missing = note_of(&Missing::NotInstalled);
        assert_eq!((missing.addon.as_str(), missing.name.as_str(), missing.off), ("typst", "Typst", false));
        let off = note_of(&Missing::Off { addon: "typst".into(), addon_name: "Typst".into() });
        assert_eq!((off.addon.as_str(), off.name.as_str(), off.off), ("typst", "Typst", true));
        assert_eq!(crate::pdf::typst::ADDON_ID, shale_addon_typst::ID, "the id the note opens is the add-on's");
    }
}
