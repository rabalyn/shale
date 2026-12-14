//! The tab of a text file (EDIT-202, EDIT-203, EDIT-204, EDIT-315): line numbers, coloured by the language of the file's
//! extension, edited in place (a file over the limit, in UTF-16 or with characters that are not shown as they are stays
//! read-only and says why). A link with `#L10` scrolls to the line (LINK-026).

use super::edit::{Eol, TextDoc};
use super::file::{self, Loaded, TextFile};
use super::paint;
use crate::encoding::Charset;
use crate::syntax::Spans;
use crate::theme;
use eframe::egui::{self, FontFamily, FontId, RichText, Ui};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a text file's tab remembers.
#[derive(Default)]
pub struct TextTab {
    /// the read that `spans` and `doc` belong to
    loaded: Option<Arc<Loaded>>,
    spans: Option<Arc<Spans>>,
    /// the line (counted from 0) to bring into view when the tab is drawn next (LINK-026)
    pub scroll_to: Option<usize>,
    /// the buffer, when the file can be edited (EDIT-315)
    pub doc: Option<TextDoc>,
    /// why the file is read-only, when it is
    why: Option<String>,
    /// the character set the person chose to reopen the file in (EDIT-315)
    forced: Option<Charset>,
    /// the colours of the buffer, and the hash of the text they were made for
    colours: Option<(u64, Arc<Spans>)>,
}

impl TextTab {
    /// Take in a new read of the file: a buffer without unsaved edits becomes what is on disk now (an outside change is handled
    /// as a note's: reloaded, or a conflict at the save when there are edits, EDIT-315).
    fn sync(&mut self, abs: &Path, loaded: &Arc<Loaded>) {
        if self.loaded.as_ref().is_some_and(|l| Arc::ptr_eq(l, loaded)) {
            return;
        }
        self.loaded = Some(loaded.clone());
        self.spans = None;
        if !self.doc.as_ref().is_some_and(|d| d.dirty) {
            self.take_disk(abs);
        }
    }

    /// The buffer is what is on disk: kept when it holds that already (an edit's own save), else read anew.
    pub(super) fn take_disk(&mut self, abs: &Path) {
        match TextDoc::open(abs, self.forced) {
            Ok(fresh) if self.doc.as_ref().is_some_and(|d| d.base == fresh.base) => {}
            Ok(fresh) => (self.doc, self.why, self.colours) = (Some(fresh), None, None),
            Err(why) => (self.doc, self.why, self.colours) = (None, Some(why), None),
        }
    }

    /// Read the file again in the character set `set` (`None`: the detector's); unsaved edits are dropped (the menu offers it only
    /// without any).
    pub(super) fn reopen(&mut self, abs: &Path, set: Option<Charset>) {
        self.forced = set;
        self.doc = None;
        self.take_disk(abs);
    }
}

/// What the status line or the bar above the text asked for.
enum Act {
    /// read the file in this set, and remember the choice for the file
    Reopen(Option<Charset>),
    SaveUtf8,
    /// convert the line ends of the file at the next save
    Convert(Eol),
    /// keep the file's line ends and do not ask again
    KeepEnds,
    /// write the file as UTF-8 from the next save on
    ConvertUtf8,
    /// keep the file's encoding and do not ask again
    KeepEncoding,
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

/// The note above the read-only text: what the tab is, why it is read-only, and how much of the file it shows.
pub fn status(file: &TextFile, why: Option<&str>) -> String {
    let lines = file.line_count();
    let mut words = format!("Read-only{} · {lines} line{} · {}", why.map_or(String::new(), |w| format!(" ({w})")), if lines == 1 { "" } else { "s" }, size_words(file.bytes));
    if file.truncated {
        words = format!("Only the first {} of this file ({}) are shown, {lines} lines · read-only", size_words(file.text.len() as u64), size_words(file.bytes));
    }
    words
}

/// The note above the text of a file that is edited: “Text · 200 lines · 3.4 KiB · Saved”.
pub fn edit_status(doc: &TextDoc) -> String {
    let lines = doc.line_count();
    let state = if doc.save_error.is_some() {
        "Edited, not saved"
    } else if doc.dirty {
        "Edited"
    } else {
        "Saved"
    };
    format!("Text · {lines} line{} · {} · {state}", if lines == 1 { "" } else { "s" }, size_words(doc.file_len() as u64))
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

/// The menu of the character set and line ends: reopen the file in another set, or write it as UTF-8 (EDIT-315).
fn charset_menu(ui: &mut Ui, tab: &TextTab) -> Option<Act> {
    let (label, dirty) = match &tab.doc {
        Some(d) => (format!("{}{} · {}", d.charset.name(), if d.detected { " (detected)" } else { "" }, d.eol_words()), d.dirty),
        None => ("Encoding".to_string(), false),
    };
    let mut act = None;
    ui.menu_button(RichText::new(label).small(), |ui| {
        let choices = std::iter::once((None, "Detect the encoding".to_string())).chain(crate::encoding::ALL.into_iter().map(|set| (Some(set), format!("Reopen as {}", set.name()))));
        for (set, label) in choices {
            if ui.add_enabled(!dirty, egui::Button::new(label)).on_disabled_hover_text("Save or undo the edits first").clicked() {
                act = Some(Act::Reopen(set));
                ui.close();
            }
        }
        if ui.add_enabled(tab.doc.is_some(), egui::Button::new("Save as UTF-8")).clicked() {
            act = Some(Act::SaveUtf8);
            ui.close();
        }
    });
    act
}

/// The row of the status line, the menu of the character set and the button for the system's program; whether that was pressed
/// and what the menu asked.
fn status_row(ui: &mut Ui, tab: &TextTab, loaded: &Loaded) -> (bool, Option<Act>) {
    let (mut open_program, mut act) = (false, None);
    ui.horizontal(|ui| {
        let words = match (loaded, &tab.doc) {
            (_, Some(doc)) => edit_status(doc),
            (Loaded::Text(file), None) => status(file, tab.why.as_deref()),
            (Loaded::NotText, None) => "This is not a text file".to_string(),
            (Loaded::Unreadable(why), None) => format!("This file cannot be read: {why}"),
        };
        ui.label(RichText::new(words).small().color(theme::palette().muted));
        if tab.doc.is_some() || tab.why.is_some() {
            act = charset_menu(ui, tab);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            open_program = crate::clickable::pointer(ui.small_button("Open in default program")).clicked();
        });
    });
    (open_program, act)
}

/// One bar of a question: the words, and two buttons; which was clicked (0 or 1).
fn question(ui: &mut Ui, words: String, buttons: [String; 2]) -> Option<usize> {
    let mut answer = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(words).small().color(theme::palette().muted));
        for (i, label) in buttons.into_iter().enumerate() {
            if ui.small_button(label).clicked() {
                answer = Some(i);
            }
        }
    });
    answer
}

/// The question about the line ends (EDIT-315): convert, or keep them for good.
fn ends_bar(ui: &mut Ui, doc: &TextDoc) -> Option<Act> {
    let to = doc.convert_offer()?;
    let (uses, keep) = match doc.foreign_kind() {
        Some(kind) => (kind.words(), format!("Keep {}", kind.name())),
        None => ("mixed line endings", "Keep as they are".to_string()),
    };
    match question(ui, format!("This file uses {uses}. Convert to {}?", to.words()), ["Convert".to_string(), keep])? {
        0 => Some(Act::Convert(to)),
        _ => Some(Act::KeepEnds),
    }
}

/// The banner that asks whether to convert a file or note that is not UTF-8 (EDIT-315, ADR-0079): `Some(true)` for Convert to UTF-8, `Some(false)`
/// for Keep. `what` is “file” or “note”.
pub(super) fn ask_convert_utf8(ui: &mut Ui, what: &str, name: &str, detected: bool) -> Option<bool> {
    let found = if detected { " (detected)" } else { "" };
    question(ui, format!("This {what} is {name}{found}. Convert to UTF-8?"), ["Convert to UTF-8".to_string(), format!("Keep {name}")]).map(|i| i == 0)
}

/// The question about the encoding of a text file: converted at the next save, or kept as it is.
fn encoding_bar(ui: &mut Ui, doc: &TextDoc) -> Option<Act> {
    if doc.charset == Charset::Utf8 {
        return None;
    }
    ask_convert_utf8(ui, "file", doc.charset.name(), doc.detected).map(|convert| if convert { Act::ConvertUtf8 } else { Act::KeepEncoding })
}

/// The bars above the text: a character the file's set cannot hold stopped the save (offer: UTF-8); else the questions about the
/// encoding and about the line ends, which may both show (a kept answer is not asked again, EDIT-315).
fn bars(ui: &mut Ui, doc: &TextDoc, (kept_ends, kept_encoding): (bool, bool)) -> Option<Act> {
    if let Some((c, line)) = doc.blocked {
        let words = format!("“{c}” on line {line} is not in {}, so the file is not saved.", doc.charset.name());
        return question(ui, words, ["Save as UTF-8".to_string(), "Dismiss".to_string()]).filter(|i| *i == 0).map(|_| Act::SaveUtf8);
    }
    let encoding = if kept_encoding { None } else { encoding_bar(ui, doc) };
    let ends = if kept_ends { None } else { ends_bar(ui, doc) };
    encoding.or(ends)
}

/// The colours of `text` for the language `word`, hashed with it; `None` while the worker is still at it (plain text shows meanwhile).
fn colours_of(ui: &Ui, word: &str, text: &str) -> Option<(u64, Arc<Spans>)> {
    let shown = paint::spans(word, text);
    if shown.pending {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        return None;
    }
    Some((crate::fold_ui::hash_of(text), shown.spans))
}

/// The text box of a file that is edited: the numbers at the left, the text coloured by `colours` (only while they are those of
/// this very text), no wrapping, Tab typing a tab. Whether the text changed.
fn editor(ui: &mut Ui, text: &mut String, colours: Option<&(u64, Arc<Spans>)>, size: f32, scroll_to: Option<usize>, id: egui::Id) -> bool {
    let row = ui.ctx().fonts_mut(|f| f.row_height(&FontId::new(size, FontFamily::Monospace)));
    let lines = text.split('\n').count();
    let mut changed = false;
    let mut area = egui::ScrollArea::both().auto_shrink([false, false]);
    if let Some(line) = scroll_to {
        area = area.vertical_scroll_offset(row * line as f32);
    }
    area.show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(egui::Label::new(paint::numbers_job(1, lines, size)).selectable(false));
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                let t = buf.as_str();
                let spans: &[(std::ops::Range<usize>, crate::syntax::Kind)] = match colours {
                    Some((hash, spans)) if *hash == crate::fold_ui::hash_of(t) => spans.as_slice(),
                    _ => &[],
                };
                let mut job = paint::job(t, spans, 0..t.len(), size);
                job.wrap.max_width = f32::INFINITY;
                ui.painter().layout_job(job)
            };
            let edit = egui::TextEdit::multiline(text).id(id).frame(egui::Frame::NONE).desired_width(f32::INFINITY).lock_focus(true).layouter(&mut layouter);
            changed = ui.add(edit).changed();
        });
    });
    changed
}

/// The tab of a file that is edited (EDIT-315).
fn edit_tab(ui: &mut Ui, tab: &mut TextTab, word: &str, size: f32, id: egui::Id) {
    let TextTab { doc: Some(doc), colours, scroll_to, .. } = tab else { return };
    if colours.is_none() {
        *colours = colours_of(ui, word, &doc.text);
    }
    if editor(ui, &mut doc.text, colours.as_ref(), size, scroll_to.take(), id) {
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now();
        *colours = None;
    }
}

/// The tab of a file that is read-only: its rows in view, with the numbers (EDIT-202).
fn read_only_tab(ui: &mut Ui, tab: &mut TextTab, text: &TextFile, word: &str, size: f32) {
    if tab.spans.is_none() {
        tab.spans = colours_of(ui, word, &text.text).map(|(_, spans)| spans);
    }
    let spans = tab.spans.clone().unwrap_or_default();
    rows(ui, text, &spans, size, tab.scroll_to.take());
}

impl crate::app::ShaleApp {
    /// Write the vault's state; a failure is told.
    fn save_vault_state(&mut self) {
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
    }

    /// Remember (or forget, `None`) the character set chosen for the file `rel`, in the vault's state (EDIT-315).
    fn remember_charset(&mut self, rel: &Path, set: Option<Charset>) {
        let key = crate::vault::rel_to_string(rel);
        match set {
            Some(set) => self.vdata.state.text_charsets.insert(key, set.name().to_string()),
            None => self.vdata.state.text_charsets.remove(&key),
        };
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
    }

    /// Do what the status line or the bar asked for the text file `rel` (EDIT-315).
    fn text_act(&mut self, rel: &Path, abs: &Path, act: Act) {
        match act {
            Act::Reopen(set) => {
                self.remember_charset(rel, set);
                self.text_tabs.entry(rel.to_path_buf()).or_default().reopen(abs, set);
            }
            Act::SaveUtf8 => {
                self.remember_charset(rel, None);
                let tab = self.text_tabs.entry(rel.to_path_buf()).or_default();
                tab.forced = None;
                if let Some(doc) = tab.doc.as_mut() {
                    doc.use_utf8();
                }
                self.save_text(rel);
            }
            Act::Convert(end) => {
                if let Some(doc) = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()) {
                    doc.convert_to(end);
                }
            }
            Act::KeepEnds => {
                self.vdata.state.keep_line_ends.push(crate::vault::rel_to_string(rel));
                self.save_vault_state();
            }
            Act::KeepEncoding => {
                self.vdata.state.keep_encoding.push(crate::vault::rel_to_string(rel));
                self.save_vault_state();
            }
            Act::ConvertUtf8 => {
                self.remember_charset(rel, None);
                let tab = self.text_tabs.entry(rel.to_path_buf()).or_default();
                tab.forced = None;
                if let Some(doc) = tab.doc.as_mut() {
                    doc.use_utf8();
                }
            }
        }
    }

    /// The tab of the text file `rel`: its lines, edited in place (EDIT-315) or, for a file that cannot be edited, read-only
    /// (EDIT-202). A file that is no text any more, or cannot be read, says so.
    pub(crate) fn text_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        let Some(vault) = &self.vault else { return };
        let abs = vault.abs(&rel);
        let size = (self.fonts.editor().rendered.size * 0.9).round();
        let key = crate::vault::rel_to_string(&rel);
        let kept = (self.vdata.state.keep_line_ends.contains(&key), self.vdata.state.keep_encoding.contains(&key));
        // the choice made in the menu of the status line wins over the detector
        let chosen = self.vdata.state.text_charsets.get(&key).and_then(|n| Charset::from_name(n));
        let loaded = file::cached(&abs);
        let tab = self.text_tabs.entry(rel.clone()).or_default();
        tab.forced = chosen;
        tab.sync(&abs, &loaded);
        let (open_program, menu) = status_row(ui, tab, &loaded);
        let asked = tab.doc.as_ref().and_then(|doc| bars(ui, doc, kept));
        ui.add_space(4.0);
        let word = super::kind::language_of(&rel.to_string_lossy());
        let id = ui.scope_id().with(("text-edit", &rel));
        match &*loaded {
            _ if tab.doc.is_some() => edit_tab(ui, tab, &word, size, id),
            Loaded::Text(text) => read_only_tab(ui, tab, text, &word, size),
            _ => {}
        }
        if let Some(act) = menu.or(asked) {
            self.text_act(&rel, &abs, act);
        }
        if open_program {
            self.open_in_program(&abs);
        }
    }
}
