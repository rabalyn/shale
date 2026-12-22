//! Code with line numbers, drawn: the text of a text file's tab (EDIT-202, EDIT-203) and the block of an embed
//! (EDIT-205). The colours come from `syntax.rs`, the one set of grammars of the code blocks (EDIT-032).

use super::embed::Code;
use crate::syntax::{self, Kind};
use crate::theme;
use eframe::egui::{self, text::LayoutJob, FontFamily, FontId, TextFormat, Ui};
use std::ops::Range;

/// The coloured parts of `code` (the text of a file or the lines of an embed) in the language `word`; only the start of a
/// long text is looked at, what comes after [`syntax::MAX_LINES`] lines stays plain anyway (EDIT-204). `pending`: the
/// worker is still at it, ask again in a later frame.
pub fn spans(word: &str, code: &str) -> syntax::Shown {
    let end = code.split_inclusive('\n').take(syntax::MAX_LINES).map(str::len).sum::<usize>();
    syntax::highlight_shown(word, &code[..end])
}

/// The part `range` of `code` as a layout job, coloured by `spans` (byte ranges of `code`, as [`spans`] gives them).
pub fn job(code: &str, spans: &[(Range<usize>, Kind)], range: Range<usize>, size: f32) -> LayoutJob {
    let format = |color| TextFormat { font_id: FontId::new(size, FontFamily::Monospace), color, ..Default::default() };
    let mut job = LayoutJob::default();
    let (mut at, range) = (range.start, range.start..range.end.min(code.len()));
    for (r, kind) in &spans[spans.partition_point(|(r, _)| r.end <= range.start)..] {
        if r.start >= range.end {
            break;
        }
        let (from, to) = (r.start.max(range.start), r.end.min(range.end));
        // colours of an older text (moved by the edits since, EDIT-315) may lie in the middle of a char or overlap: such a part stays plain
        if from < at || to < from || !code.is_char_boundary(from) || !code.is_char_boundary(to) {
            continue;
        }
        job.append(&code[at..from], 0.0, format(theme::palette().code));
        job.append(&code[from..to], 0.0, format(theme::palette().syntax(*kind)));
        at = to;
    }
    job.append(&code[at..range.end], 0.0, format(theme::palette().code));
    job
}

/// The width of the numbers' column: as many digits as the last number has.
pub fn digits(last: usize) -> usize {
    last.max(1).to_string().len()
}

/// The number of line `n`, right-aligned in `digits` places.
pub fn number(n: usize, digits: usize) -> String {
    format!("{n:>digits$}")
}

/// The numbers `first` to `first + count - 1`, one to a line, as a job in the colour of the numbers.
pub fn numbers_job(first: usize, count: usize, size: f32) -> LayoutJob {
    let width = digits(first + count.saturating_sub(1));
    let text = (first..first + count).map(|n| number(n, width)).collect::<Vec<_>>().join("\n");
    let mut job = LayoutJob::default();
    job.append(&text, 0.0, TextFormat { font_id: FontId::new(size, FontFamily::Monospace), color: theme::palette().faint, ..Default::default() });
    job
}

/// The height of the block of an embed of `code` at the text size `size`: the lines, the room around them, and the note.
pub fn block_height(ctx: &egui::Context, code: &Code, size: f32) -> f32 {
    let row = ctx.fonts_mut(|f| f.row_height(&FontId::new(size, FontFamily::Monospace)));
    let note = if code.note.is_some() { size * 1.4 } else { 0.0 };
    row * code.shown.max(1) as f32 + 2.0 * BLOCK_PAD + note + 4.0
}

/// The room between the lines and the frame of a block.
const BLOCK_PAD: f32 = 6.0;

/// Draw the lines of an embed as a block: numbers from the first line's number, the text coloured by the language of the
/// file, a note below. Wide lines scroll sideways. The text is selectable (to copy), the numbers are not.
pub fn code_block(ui: &mut Ui, code: &Code, size: f32, id: egui::Id) {
    let shown = spans(&code.word, &code.text);
    if shown.pending {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    ui.add_space(BLOCK_PAD);
    egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if code.shown > 0 {
                ui.add(egui::Label::new(numbers_job(code.first, code.shown, size)).selectable(false).extend());
                ui.add(egui::Label::new(job(&code.text, &shown.spans, 0..code.text.len(), size)).extend());
            }
        });
    });
    if let Some(note) = &code.note {
        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(note).small().color(theme::palette().muted)));
    }
}
