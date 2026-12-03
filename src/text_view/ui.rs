//! The tab of a text file (EDIT-202, EDIT-203, EDIT-204): read-only, with line numbers, coloured by the language
//! of the file's extension. A link with `#L10` scrolls to the line (LINK-026).

use super::file::{self, Loaded, TextFile};
use super::paint;
use crate::syntax::Spans;
use crate::theme;
use eframe::egui::{self, FontFamily, FontId, RichText, Ui};
use std::path::PathBuf;
use std::sync::Arc;

/// What a text file's tab remembers.
#[derive(Default)]
pub struct TextTab {
    /// the read that `spans` belong to
    loaded: Option<Arc<Loaded>>,
    spans: Option<Arc<Spans>>,
    /// the line (counted from 0) to bring into view when the tab is drawn next (LINK-026)
    pub scroll_to: Option<usize>,
}

/// The words for a size: `3.4 MiB`.
fn size_words(bytes: u64) -> String {
    let mib = bytes as f64 / f64::from(1 << 20);
    if mib >= 1.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    }
}

/// The note above the text: what the tab is, and how much of the file it shows.
pub fn status(file: &TextFile) -> String {
    let lines = file.line_count();
    let mut words = format!("Read-only · {lines} line{} · {}", if lines == 1 { "" } else { "s" }, size_words(file.bytes));
    if file.truncated {
        words = format!("Only the first {} of this file ({}) are shown, {lines} lines · read-only", size_words(file.text.len() as u64), size_words(file.bytes));
    }
    words
}

/// Draw the lines of `file` as rows with their numbers; `scroll_to` (a line counted from 0) is brought to the top.
fn rows(ui: &mut Ui, file: &TextFile, spans: &Spans, size: f32, scroll_to: Option<usize>) {
    let row = ui.ctx().fonts_mut(|f| f.row_height(&FontId::new(size, FontFamily::Monospace)));
    let width = paint::digits(file.line_count());
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = egui::ScrollArea::both().auto_shrink([false, false]);
    if let Some(line) = scroll_to {
        area = area.vertical_scroll_offset(row * line as f32);
    }
    area.show_rows(ui, row, file.line_count(), |ui, range| {
        for n in range {
            let start = file.start_of(n);
            let code = paint::job(&file.text, spans, start..start + file.line(n).len(), size);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add(egui::Label::new(RichText::new(paint::number(n + 1, width)).monospace().size(size).color(theme::palette().faint)).selectable(false));
                ui.add(egui::Label::new(code).extend());
            });
        }
    });
}

impl crate::app::ShaleApp {
    /// The tab of the text file `rel`: its lines, read-only (EDIT-202). A file that is no text any more, or cannot be read,
    /// says so.
    pub(crate) fn text_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        let Some(vault) = &self.vault else { return };
        let abs = vault.abs(&rel);
        let root = vault.root.clone();
        let size = (self.fonts.editor().rendered.size * 0.9).round();
        let loaded = file::cached(&abs);
        let tab = self.text_tabs.entry(rel.clone()).or_default();
        let mut open_program = false;
        ui.horizontal(|ui| {
            let words = match &*loaded {
                Loaded::Text(file) => status(file),
                Loaded::NotText => "This is not a text file".to_string(),
                Loaded::Unreadable(why) => format!("This file cannot be read: {why}"),
            };
            ui.label(RichText::new(words).small().color(theme::palette().muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open_program = crate::clickable::pointer(ui.small_button("Open in default program")).clicked();
            });
        });
        ui.add_space(4.0);
        if let Loaded::Text(text) = &*loaded {
            if !tab.loaded.as_ref().is_some_and(|l| Arc::ptr_eq(l, &loaded)) {
                tab.loaded = Some(loaded.clone());
                tab.spans = None;
            }
            if tab.spans.is_none() {
                let shown = paint::spans(&super::kind::language_of(&rel.to_string_lossy()), &text.text);
                if shown.pending {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                } else {
                    tab.spans = Some(shown.spans);
                }
            }
            let spans = tab.spans.clone().unwrap_or_default();
            rows(ui, text, &spans, size, tab.scroll_to.take());
        }
        if open_program {
            if let Err(e) = crate::opener::open_vault_file(&abs, &root) {
                self.toast(e);
            }
        }
    }
}
