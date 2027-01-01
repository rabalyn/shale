//! The "Export to Word" dialog in the window (DOCX-001, DOCX-002): opening it for a note, the export
//! as a job, saving the file it makes, and what the person sees afterwards.

use super::{Modal, ShaleApp};
use crate::docx_export::dialog::{self, DialogResult, DocxDialog};
use crate::vault::FileKind;
use eframe::egui;
use std::path::{Path, PathBuf};

impl ShaleApp {
    /// Show the dialog of the Word export of a note, saved to `<vault>/exports/<name>.docx`. It starts with the
    /// table of contents the PDF export would have (PDF-008, PDF-013), and with the original as the template
    /// when the note has one.
    pub fn open_docx_export_dialog(&mut self, rel: &Path) {
        let Some(v) = self.vault.as_ref() else { return };
        let Some(f) = v.file(rel).filter(|f| f.kind == FileKind::Note) else { return };
        let name = f.display_name();
        let text = self.note_text(rel);
        let opts = crate::pdf::export::ExportOptions { numbered_headings: self.cfg.numbered_headings, ..crate::pdf::export::ExportOptions::note(self.shape_makers()) }.with_note_properties(&text);
        let original = crate::docx_export::original_of(v, rel, &text);
        let path = v.root.join("exports").join(format!("{name}.docx"));
        let pandoc = crate::import::docx::locate(&self.cfg.pandoc_path);
        self.open_modal(Modal::ExportDocx(Box::new(DocxDialog::new(rel.to_path_buf(), name, path, pandoc, original, opts.toc, opts.toc_break).with_busy(&self.busy))));
    }

    /// Run the export of the dialog as a job (DOCX-002). The text is the note as the window has it.
    pub(super) fn start_docx_export(&mut self, d: &mut DocxDialog, ctx: &egui::Context) -> Result<(), String> {
        self.flush_all().map_err(|u| u.message())?;
        if d.path.trim().is_empty() {
            return Err("Choose where to save the Word file".into());
        }
        let pandoc = d.pandoc.clone().ok_or(crate::import::docx::MISSING)?;
        self.refuse_unreadable(&d.rel)?;
        let v = self.vault.as_ref().ok_or("No vault is open")?;
        // the job proves that the pictures it reads belong to the text read here (DATA-040)
        let mark = crate::one_state::Mark::now(&v.root)?;
        let original = d.original.as_deref().filter(|_| d.use_original);
        let mut job = crate::docx_export::Job::new(pandoc, v, &d.rel, &self.note_text(&d.rel), original, d.toc, d.toc_break);
        job.web_images = d.web_images;
        let ctx = ctx.clone();
        if !d.start(job, mark, move || ctx.request_repaint()) {
            return Err("Another Word export is still running".into());
        }
        Ok(())
    }

    /// Where the window is with the export: when the job has ended, the file is saved (or why not).
    fn docx_export_tick(&mut self, d: &mut DocxDialog) -> Option<Result<PathBuf, String>> {
        let made = d.poll()?;
        Some(made.and_then(|bytes| self.save_file(&d.path, &bytes, "Word file")))
    }

    /// The dialog of the Word export, once a frame. Returns whether it stays open.
    pub(crate) fn docx_export_modal(&mut self, ctx: &egui::Context, d: &mut DocxDialog) -> bool {
        let mut keep = true;
        let finished = self.docx_export_tick(d);
        if d.working() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let mut st = (&mut *d, DialogResult::Open);
        let resp = crate::dialog::Dialog::new("export-docx", format!("Export “{}” to Word", st.0.name)).width(460.0).show_with_footer(ctx, &mut st, |ui, (d, _)| dialog::show(ui, d), |ui, (d, out)| *out = dialog::footer(ui, d));
        let (close_asked, result) = (resp.should_close(), st.1);
        match finished {
            Some(Ok(out)) => {
                let all: Vec<String> = d.warnings.iter().cloned().chain(d.web_warnings.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned()).collect();
                let said = if all.is_empty() { String::new() } else { format!(" ({} warning(s): {})", all.len(), all.join(", ")) };
                let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.say(crate::messages::Message::new(format!("Exported to {name}{said}")).open(crate::messages::Target::Exported(out.clone())));
                if d.open_after {
                    if let Err(e) = crate::opener::open_exported_docx(&out) {
                        self.toast(e);
                    }
                }
                keep = false;
            }
            Some(Err(e)) => {
                // a failed export does not leave the answer "replace" behind (DATA-016)
                self.export_replace = None;
                d.error = Some(e);
            }
            None => {}
        }
        match result {
            // a file that is there is not replaced without asking: the first press says so, the second replaces it (DATA-016)
            DialogResult::Export => d.error = self.confirm_replace(&d.rel, &d.path).and_then(|()| self.start_docx_export(d, ctx)).err(),
            // Cancel stops the export that is running, and a second one closes the dialog
            DialogResult::Cancel if d.working() => {
                self.export_replace = None;
                d.cancel();
            }
            DialogResult::Cancel => keep = false,
            DialogResult::Open => {}
        }
        if !keep || close_asked {
            self.export_replace = None;
        }
        keep && !close_asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DOCX-002, DATA-008, #1488
    #[test]
    fn docx_002_the_word_export_of_a_note_that_cannot_be_read_is_an_error_that_names_it_and_starts_nothing() {
        let d = test_dir::TestDir::new("docx-unreadable");
        crate::userguide::write_demo_vault(&d).unwrap();
        std::fs::write(d.join("Bad.md"), crate::markdown::export_unreadable_tests::DAMAGED).unwrap();
        let mut app = ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        let why = app.vault.as_ref().unwrap().notes[Path::new("Bad.md")].unreadable.clone().unwrap();
        let out = d.join("exports").join("Bad.docx");
        let mut dialog = DocxDialog::new(PathBuf::from("Bad.md"), "Bad".into(), out.clone(), Some(PathBuf::from("pandoc")), None, false, false).with_busy(&app.busy);
        // (removing `refuse_unreadable` in `start_docx_export` makes an empty Word file)
        let e = app.start_docx_export(&mut dialog, &egui::Context::default()).unwrap_err();
        assert!(e.contains("“Bad.md”") && e.contains(&why), "{e}");
        assert!(!dialog.working() && !out.exists());
    }
}
