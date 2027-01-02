//! `export pdf --engine latex [--template <set/kind>]` (CLI-037): the LaTeX export of the PDF dialog, without the dialog. The
//! set and the kind are chosen as the dialog chooses them (`TexExport`: the note's `latex-template`, else the set's own test kind),
//! the fields start from the note's properties, the TeX is the one the settings say (`tex.engine`), and the compile is the
//! dialog's (`sets::compile_with_set`) through the LaTeX add-on (EXT-267); without it the command says what is missing and exits 1 (EXT-275).

use super::{Ctx, Failure};
use crate::fonts::resolve::Values;
use crate::pdf::export::ExportOptions;
use crate::pdf::export_fonts::ask_now;
use crate::pdf::tex::compile::Options;
use crate::pdf::tex::dialog::{note_choice, TexExport};
use crate::pdf::tex::engine;
use crate::pdf::tex::fonts::FontInput;
use crate::pdf::tex::sets::compile_with_set;
use crate::pdf::tex::thesis::Choices;
use crate::pdf::tex::{book, writer};
use crate::vault::Vault;
use std::path::Path;

/// What the LaTeX export made.
pub struct Made {
    pub pdf: Vec<u8>,
    pub warnings: Vec<String>,
}

/// The set and the kind `--template` names: `set/kind`, or a set (its test kind), or a kind (of the first set that has it).
fn choose(tex: &TexExport, template: &str) -> Result<(usize, Option<String>), Failure> {
    let wanted = template.trim();
    let found = match wanted.split_once('/') {
        Some((set, kind)) => tex.sets.iter().position(|s| s.id == set.trim() && s.kinds.iter().any(|(k, _)| k == kind.trim())).map(|i| (i, Some(kind.trim().to_string()))),
        None => tex.sets.iter().position(|s| s.id == wanted).map(|i| (i, None)).or_else(|| tex.sets.iter().position(|s| s.kinds.iter().any(|(k, _)| k == wanted)).map(|i| (i, Some(wanted.to_string())))),
    };
    let found = found.filter(|(i, kind)| kind.as_ref().is_none_or(|k| tex.sets[*i].kinds.iter().any(|(id, m)| id == k && tex.allows(m))));
    found.ok_or_else(|| {
        let names: Vec<String> = tex.sets.iter().flat_map(|s| s.kinds.iter().filter(|(_, m)| tex.allows(m)).map(|(k, _)| format!("{}/{k}", s.id))).collect();
        Failure::usage(format!("There is no LaTeX template “{wanted}” in this vault: {}", if names.is_empty() { "it has no template set (import one in Settings → Add-ons → LaTeX)".to_string() } else { names.join(", ") }))
    })
}

/// The LaTeX add-on of the installed ones that is switched on. Without it the command ends with exit 1 and a hint on stderr that says what is missing and where to get it (EXT-275,
/// EXT-187); no command installs an add-on yet, so the hint names Settings.
fn latex_addon(ctx: &Ctx) -> Result<crate::pdf::tex::addon::Addon, Failure> {
    let made = match &ctx.env.latex_addon {
        Some(make) => make(),
        None => crate::latex_engine::addon(&crate::extension::app::AddonsApp::real(ctx.env.data_dir.clone()), &ctx.env.config.enabled_addons),
    };
    made.map_err(|note| {
        let name = &note.name;
        if note.off {
            Failure::failed(format!("--engine latex needs the {name} add-on, which is switched off: turn it on in Shale (Settings → Add-ons → {name}), or use --engine builtin or typst"))
        } else {
            Failure::failed(format!("--engine latex needs the {name} add-on, which is not installed: install it in Shale (Settings → Add-ons → {name}), or use --engine builtin or typst"))
        }
    })
}

/// The text of the top folder note at `file` for its properties, without the person's versions and the check line (OWN-020); a byte order mark in front is no part of it
/// (DATA-026). Empty when the note cannot be read.
fn top_note(file: &Path) -> String {
    let text = crate::vault::read_note_file(file).map(|(text, _)| text).unwrap_or_default();
    crate::markdown::export_prep::quietly(|| crate::markdown::export_prep::private_out(&text, "").into_owned())
}

/// Export the note or the folder `rel` of the vault at `root` through LaTeX. `text` is the note's text (a folder: none, its top
/// note is read from the plan).
pub fn export(ctx: &Ctx, root: &Path, rel: &Path, text: Option<&str>, web_images: bool, notices: bool, template: Option<&str>) -> Result<Made, Failure> {
    let addon = latex_addon(ctx)?;
    let detection = engine::detect(ctx.env.tex_data.as_deref(), ctx.env.tex_path.as_deref());
    let engine = detection.selected(ctx.env.config.tex.engine).map_err(|why| Failure::failed(format!("No TeX can be used for --engine latex: {why}")))?.clone();
    let vault = Vault::open_existing(root).map_err(|e| Failure::failed(format!("Could not read the vault: {e}")))?;
    let settings = crate::vault_state::VaultData::load(root).0.settings;
    // no window gives the colours of the people here (PPL-019)
    crate::people::colour::export::use_vault(&vault);
    let name = rel.file_stem().or_else(|| root.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (plan, top) = match text {
        Some(_) => (None, String::new()),
        None => {
            let plan = crate::pdf::book::plan_with(&vault, rel, false)?;
            let top = plan.note.as_deref().map(|n| top_note(&root.join(n))).unwrap_or_default();
            // the books of their own are parts when the top folder note says so, as in the dialog (BOOK-026, BOOK-029)
            let plan = if crate::pdf::export::include_books_property(&top) { crate::pdf::book::plan_with(&vault, rel, true)? } else { plan };
            (Some(plan), top)
        }
    };
    let text = text.unwrap_or(&top);
    let title = plan.as_ref().map(|p| p.title.clone()).unwrap_or(name);
    // a chapter of a book exported on its own takes the book's template and title page, as the dialog does (BOOK-031)
    let enclosing = plan.is_none().then(|| crate::pdf::book::book_of_chapter(&vault, rel)).flatten();
    let noted = note_choice(&crate::markdown::front_matter_values(text)).or_else(|| enclosing.as_ref().and_then(|b| note_choice(&b.props)));
    let mut tex = match (&plan, enclosing) {
        (Some(_), _) => TexExport::for_folder(root, title, text, noted),
        (None, Some(book)) => TexExport::in_book(root, title, text, noted, book),
        (None, None) => TexExport::new(root, title, text, noted),
    };
    if let Some(t) = template {
        let (set, kind) = choose(&tex, t)?;
        tex.select_set(set, kind.as_deref());
    }
    let mut warnings: Vec<String> = tex.template_warning.take().into_iter().collect();
    let (set, kind) = (
        tex.current_set().ok_or_else(|| Failure::failed("This vault has no LaTeX template set: import one in Settings → Add-ons → LaTeX"))?,
        tex.current_kind().ok_or_else(|| Failure::failed("The template set has no kind of document that can be used here"))?,
    );
    let thesis = Choices { default_bibliography: settings.bibliography.clone(), ..Default::default() };
    let base = ExportOptions { web_images, notices, thesis, numbered_headings: ctx.env.config.numbered_headings, ..ExportOptions::note(super::export::shape_makers(ctx, root)) };
    // as the dialog starts (CLI-021): a note's `print-*` properties; a book takes the break after the contents from its top note
    let opts = if plan.is_some() { base.with_toc_break_property(text) } else { base.with_note_properties(text) };
    let opts = opts.with_include_books_property(text);
    // the fonts of the note or the top note and of the vault's settings, as the window gives them to the writer (TEX-059)
    let asked = ask_now(root, &Values::of_note(text), Values::of_settings(&settings));
    let fonts = FontInput { catalogue: asked.catalogue, vault: asked.vault };
    let doc = match &plan {
        Some(plan) => book::write_book(&book::BookRequest { vault: &vault, plan, opts: &opts, set, kind, fields: &tex.values, fonts: Some(&fonts) })?,
        None => writer::write(&writer::Request { vault: &vault, rel, text, opts: &opts, set, kind, fields: &tex.values, fonts: Some(&fonts) })?,
    };
    let files: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let compiler = addon.compiler(&engine).map_err(|why| Failure::failed(format!("the LaTeX add-on could not be started: {why}")))?;
    let options = Options { cancel: Some(ctx.cancel.flag()), fonts: doc.fonts.clone(), compiler, ..Options::default() };
    let out = compile_with_set(set, &doc.tex, &files, &options).map_err(|e| Failure::failed(format!("LaTeX failed: {e}")))?;
    warnings.extend(doc.warnings.iter().cloned().chain(out.output.warnings));
    if out.placeholder_logo {
        warnings.push("The logo of the template set is a placeholder, so the PDF is not CI-conformant".to_string());
    }
    Ok(Made { pdf: out.output.pdf, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: OWN-020, BOOK-029, DATA-026
    #[test]
    fn data_026_the_top_folder_note_with_a_byte_order_mark_gives_its_properties_and_no_private_part() {
        let dir = test_dir::TestDir::new("tex-top-note-mark");
        let file = dir.join("index.md");
        let note = "---\ntitle: The Guide\nprint-include-books: true\n---\nGuide words.\n\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n";
        for mark in ["", "\u{feff}"] {
            std::fs::write(&file, format!("{mark}{note}")).unwrap();
            let top = top_note(&file);
            // the break: in `top_note` read the file with `fsutil::read_to_string`: with the mark the note has no front matter, so its properties are not seen
            assert!(top.starts_with("---\ntitle: The Guide\n") && crate::pdf::export::include_books_property(&top), "{top:?}");
            // the break: leave `private_out` out of `top_note`
            assert!(top.contains("Guide words.") && !top.contains("SECRET"), "{top:?}");
        }
        assert_eq!(top_note(&dir.join("gone.md")), "", "a note that cannot be read gives nothing");
    }
}
