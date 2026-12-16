//! The export of a note through Typst (TYP-003, TYP-004, ADR-0053, #705): the note as the other exports read it (embedded notes,
//! web images, comments gone), written as Typst for a [`Template`], and compiled by the engine add-on (ADR-0073). The PDF dialog's engine
//! choice "Typst" and the command line reach it through [`crate::pdf::export::ExportOptions::typst`].

use super::compile::{self, Compiled, Files, Item, Job};
use super::fonts;
use super::packages::{self, Store};
use super::reads::{self, Reads};
use super::template::{self, Template};
use super::writer::{self, Options};
use crate::busy::Cancel;
use crate::markdown;
use crate::pdf::export::ExportOptions;
use crate::pdf::export_fonts::Made;
use crate::vault::Vault;
use std::collections::HashSet;
use std::path::Path;

/// A note as a PDF: written as Typst for `template`, with its pictures read from `dir` and the `.bib` text `bib`, compiled. Set in the
/// fonts `fonts` chose (TYP-008, `Selection::default()` for none): their files go into the compile and their rules behind the template's.
/// `store` is where the packages of a template of the catalogue are (TYP-010). Pictures are read only as `reads` allows (SEC-087), and the
/// compile stops at the wall-clock limit of the add-on or when `reads.cancel` is set (SEC-089).
pub fn export(text: &str, template: &Template, bib: Option<&str>, dir: &Path, reads: &Reads, fonts: &fonts::Selection, store: Option<&Store>) -> Result<Compiled, Vec<String>> {
    let keys: Option<HashSet<String>> = bib.map(|b| crate::bibliography::reader::parse(b).entries.into_iter().map(|e| e.key).collect());
    let out = writer::write_with(text, &Options { template, bib_file: "refs.bib", bib_keys: keys.as_ref() }, reads.people);
    let mut files = Files::new();
    if !template.source.is_empty() {
        files.insert(template.file.to_string(), Item::Text(template.source.as_bytes().to_vec()));
    }
    // a bibliography marker needs the file even when no key is cited
    files.insert("refs.bib".to_string(), Item::Text(bib.unwrap_or_default().as_bytes().to_vec()));
    let mut warnings = out.warnings;
    for (name, svg) in out.diagrams {
        files.insert(name, Item::Text(svg.into_bytes()));
    }
    for name in &out.files {
        // only a file inside the vault is opened, and only after that is it looked at (SEC-087)
        let abs = match reads.vault {
            Some((vault, rel)) => reads::picture_abs(vault, Some(rel), name).unwrap_or_else(|| dir.join(name)),
            None => dir.join(name),
        };
        let path = match reads::vault_file(reads.root, &abs) {
            Ok(p) => p,
            Err(e) => {
                warnings.push(format!("The picture {name} could not be read ({e})"));
                continue;
            }
        };
        // an LFS pointer is no picture: Typst would fail on its text, so the export says what to do instead (SYNC-099)
        if let Some(words) = crate::git::lfs::not_downloaded_words(&path) {
            return Err(vec![words]);
        }
        match reads::picture(&path) {
            Ok(()) => {
                files.insert(name.clone(), Item::Host(path));
            }
            Err(e) => warnings.push(format!("The picture {name} could not be read ({e})")),
        }
    }
    // the pictures from the web that were fetched into the cache (EDIT-186): only those, and not as PDF or SVG (SEC-087)
    for (name, uri) in &out.web {
        match reads::web_picture(uri, reads.web) {
            Ok(path) => {
                files.insert(name.clone(), Item::Host(path));
            }
            Err(e) => warnings.push(format!("The picture {uri} could not be read ({e})")),
        }
    }
    let source = fonts::insert_rules(&out.source, &fonts.rules(!template.source.is_empty()));
    let packages = store.and_then(|s| packages::find(template.id).map(|e| (s, e)));
    let mut done = compile::pdf(Job { source, files, fonts: &fonts.files, packages, cancel: reads.cancel, engine: reads.engine })?;
    warnings.append(&mut done.warnings);
    done.warnings = warnings;
    Ok(done)
}

/// The note `rel` of `vault` with the text `text` as a PDF made by Typst with the template `opts.typst` names (an id of
/// [`template::named`]). The same first steps as the other exports: embedded notes, images from the web (when the box is
/// ticked), comments. What Typst cannot do is named in the warnings (TYP-004).
pub fn export_note(vault: &Vault, rel: &Path, text: &str, opts: &ExportOptions, cancel: Option<&Cancel>) -> Result<Made, String> {
    markdown::export_prep::begin();
    let id = opts.typst.unwrap_or("thesis");
    let template = template::named(id).ok_or_else(|| format!("There is no Typst template “{id}”: thesis, pub or beamer"))?;
    let embedded = markdown::export_embeds::expand(vault, rel, text, crate::markdown::export_scope::Scope::All);
    let web = crate::web_images::for_export(&embedded, opts.web_images, None);
    let flat = markdown::export_prep::prepare_for_export(&web.text);
    // a raw HTML tag with an address is not printed as characters (PDF-051, #1504)
    let flat = markdown::export_prep::raw_html_out(&flat, &crate::vault::rel_to_string(rel), text);
    let mut warnings = web.warnings;
    warnings.extend(markdown::footnote_nest::warnings(&crate::vault::rel_to_string(rel), &markdown::footnote_nest::nested_texts(&flat).left));
    warnings.extend(markdown::export_prep::take_comment_notices());
    warnings.extend(markdown::export_prep::take_footnote_notices());
    warnings.extend(markdown::export_prep::left_out_words(markdown::export_prep::take_left_out(), "exported"));
    markdown::export_prep::refused_as_error()?;
    // the bibliography of the note, else the vault's default: the files are one `.bib` for the compile
    let (bib, messages) = crate::bibliography::load::load_bib(vault, Some((rel, text)), &opts.thesis.default_bibliography, false);
    warnings.extend(messages);
    let bib_text = bib.as_ref().map(|b| b.files().iter().map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned()).collect::<Vec<_>>().join("\n"));
    let dir = vault.abs(rel).parent().map(Path::to_path_buf).unwrap_or_else(|| vault.root.clone());
    // the fonts of the note, the dialog's fields and the vault's settings, as the built-in PDF reads them (PDF-034)
    let note_fonts = opts.font_note.clone().unwrap_or_else(|| crate::fonts::resolve::Values::of_note(text));
    let chosen = fonts::choose(&vault.root, note_fonts, None, opts.fonts.as_deref());
    warnings.extend(chosen.warnings.iter().cloned());
    // a template of the catalogue needs its packages installed (TYP-011)
    let store = packages::default_store();
    if let Some(entry) = packages::find(template.id).filter(|e| !store.installed(e)) {
        return Err(packages::not_installed(entry));
    }
    // a link to a person has the person's colour on paper (PPL-019, PPL-020)
    let people = |target: &str| crate::people::colour::export::paper_of_resolved(vault, target, Some(rel));
    let reads = Reads { root: &vault.root, web: &web.files, cancel, engine: opts.engine.as_ref(), vault: Some((vault, rel)), people: Some(&people) };
    let done = export(&flat, template, bib_text.as_deref(), &dir, &reads, &chosen, Some(&store)).map_err(|errors| {
        if cancel.is_some_and(Cancel::is_cancelled) {
            crate::pdf::export::CANCELLED.to_string()
        } else {
            format!("Typst could not make the PDF: {}", errors.join("; "))
        }
    })?;
    tracing::info!(pages = done.pages, "typst export");
    // a diagram printed as its code names the note (MERM-012)
    warnings.extend(done.warnings.into_iter().map(|w| if w.starts_with(crate::mermaid::export::PRINTED_AS_CODE) { format!("{}: {w}", crate::vault::rel_to_string(rel)) } else { w }));
    Ok(Made { bytes: done.pdf, warnings })
}
