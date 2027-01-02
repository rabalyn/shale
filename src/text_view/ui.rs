//! The tab of a text file (EDIT-202, EDIT-203, EDIT-204, EDIT-315): line numbers, coloured by the language of the file's
//! extension, edited in place (a file over the limit, in UTF-16 or with characters that are not shown as they are stays
//! read-only and says why). A link with `#L10` scrolls to the line (LINK-026).

use super::cache::{Cache, Colours, Key};
use super::edit::{Eol, TextDoc};
use super::file::{self, Loaded, TextFile};
use super::paint;
use crate::encoding::Charset;
use crate::i18n::{tr, tr_args};
use crate::syntax::Spans;
use crate::theme;
use crate::vault::Stamp;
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
    /// the character set remembered for the file in the vault's state (EDIT-315)
    remembered: Option<Charset>,
    /// what the file held when the person chose the set in this session: for these bytes the choice wins (EDIT-340)
    chosen_for: Option<Stamp>,
    /// the colours of the buffer: of the text as it is, or of the text before the last edits moved by them (EDIT-315)
    colours: Option<Colours>,
    /// the layouts of the text and of the numbers, kept while their key is the same (EDIT-315, DEV-130)
    text_layout: Cache<egui::text::LayoutJob>,
    numbers_layout: Cache<egui::text::LayoutJob>,
    /// the box was asked for the keyboard when its text was first shown (EDIT-315): a file opened is typed into at once, as a note is
    focus_asked: bool,
    /// how many edits the box made in this text since it was read: a layout is kept under it (EDIT-315)
    edit_total: u64,
    /// what the worker was last asked the colours of the text for: the edits and the blocks it had finished then; it is not asked again before one changes
    asked: Option<(u64, u64)>,
    /// the id the text box was drawn under: the keyboard stays with the box when the frame of a move draws it under another (VAULT-076)
    edit_id: Option<egui::Id>,
}

impl TextTab {
    /// Is `loaded` a read of the file that this tab has not taken in yet?
    fn is_news(&self, loaded: &Arc<Loaded>) -> bool {
        !self.loaded.as_ref().is_some_and(|l| Arc::ptr_eq(l, loaded))
    }

    /// Take in a new read of the file: a buffer without unsaved edits becomes what is on disk now (an outside change is handled
    /// as a note's: reloaded, or a conflict at the save when there are edits, EDIT-315). The caller holds on to a buffer that is the only copy of its text
    /// ([`ShaleApp::hold_on_to_only_copy`]).
    fn sync(&mut self, abs: &Path, loaded: &Arc<Loaded>) {
        if !self.is_news(loaded) {
            return;
        }
        self.loaded = Some(loaded.clone());
        self.spans = None;
        if !self.doc.as_ref().is_some_and(|d| d.dirty) {
            self.take_disk(abs);
        }
    }

    /// The buffer is what is on disk: kept when it holds that already (an edit's own save), else read anew. A buffer with unsaved edits is never replaced
    /// (#1372, DATA-009): it keeps its text and its base, and its next save finds the file changed and makes a conflict copy.
    pub(crate) fn take_disk(&mut self, abs: &Path) {
        if self.doc.as_ref().is_some_and(|d| d.dirty) {
            return;
        }
        self.take_disk_dropping_edits(abs);
    }

    /// [`TextTab::take_disk`] after a write of Shale's own: what the buffer reads then is not another program's version.
    pub(crate) fn take_own_write(&mut self, abs: &Path) {
        let outside = self.holds_outside();
        self.take_disk(abs);
        self.set_outside(outside);
    }

    fn holds_outside(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.outside)
    }

    fn set_outside(&mut self, outside: bool) {
        if let Some(d) = &mut self.doc {
            d.outside = outside;
        }
    }

    /// [`TextTab::take_disk`] for a caller that has put the unsaved edits somewhere else: the conflict copy of a save was written.
    pub(crate) fn take_disk_dropping_edits(&mut self, abs: &Path) {
        match TextDoc::open(abs, self.remembered, self.chosen_for) {
            Ok(fresh) if self.doc.as_ref().is_some_and(|d| d.base == fresh.base) => {}
            Ok(mut fresh) => {
                // another version than the buffer had: the next save keeps it first (DATA-047)
                fresh.outside = self.doc.is_some();
                (self.doc, self.why, self.colours, self.text_layout, self.numbers_layout, self.asked) = (Some(fresh), None, None, Cache::default(), Cache::default(), None);
            }
            Err(why) => (self.doc, self.why, self.colours, self.text_layout, self.numbers_layout, self.asked) = (None, Some(why), None, Cache::default(), Cache::default(), None),
        }
    }

    /// Read the file again in the character set `set` (`None`: the detector's); unsaved edits are dropped (the menu offers it only
    /// without any).
    pub(super) fn reopen(&mut self, abs: &Path, set: Option<Charset>) {
        // (a version still to be kept stays one in every character set)
        let outside = self.holds_outside();
        self.remembered = set;
        self.chosen_for = set.and_then(|_| super::edit::read_bytes(abs).ok()).map(|bytes| Stamp::of_bytes(&bytes));
        self.doc = None;
        self.take_disk(abs);
        self.set_outside(outside);
    }
}

/// What the status line or the bar above the text asked for.
pub(crate) enum Act {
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
    ui.menu_button(RichText::new(label), |ui| {
        let choices = std::iter::once((None, "Detect the encoding".to_string())).chain(crate::encoding::ALL.into_iter().map(|set| (Some(set), format!("Reopen as {}", set.name()))));
        for (set, label) in choices {
            if ui.add_enabled(!dirty, egui::Button::new(label)).on_disabled_hover_text("Save or undo the edits first").clicked() {
                act = Some(Act::Reopen(set));
                ui.close();
            }
        }
        if ui.add_enabled(tab.doc.as_ref().is_some_and(|d| d.unused.is_none()), egui::Button::new(tr("text-save-utf8-button"))).clicked() {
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
        ui.label(RichText::new(words).color(theme::palette().muted));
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
        ui.label(RichText::new(words).color(theme::palette().muted));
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

/// The question when the remembered set does not fit the file (EDIT-340): keep the detected one, or the remembered one again.
fn unused_bar(ui: &mut Ui, remembered: Charset, found: Charset) -> Option<Act> {
    let names = [("remembered", remembered.name()), ("found", found.name())];
    // the words are long: they wrap on lines of their own, so the buttons are never pushed out of the window
    ui.add(egui::Label::new(RichText::new(tr_args("text-charset-unused", &names)).color(theme::palette().muted)).wrap());
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        if ui.small_button(tr_args("text-charset-unused-keep", &names[1..])).clicked() {
            act = Some(Act::Reopen(None));
        }
        if ui.small_button(tr_args("text-charset-unused-again", &names[..1])).clicked() {
            act = Some(Act::Reopen(Some(remembered)));
        }
    });
    act
}

/// The bars above the text: a character the file's set cannot hold stopped the save (offer: UTF-8); else the questions about the
/// encoding and about the line ends, which may both show (a kept answer is not asked again, EDIT-315).
fn bars(ui: &mut Ui, doc: &TextDoc, (kept_ends, kept_encoding): (bool, bool)) -> Option<Act> {
    // nothing else is asked, and nothing is written, until this is answered (EDIT-340)
    if let Some(remembered) = doc.unused {
        return unused_bar(ui, remembered, doc.charset);
    }
    if let Some((c, line)) = doc.blocked {
        let words = format!("“{c}” on line {line} is not in {}, so the file is not saved.", doc.charset.name());
        return question(ui, words, [tr("text-save-utf8-button"), "Dismiss".to_string()]).filter(|i| *i == 0).map(|_| Act::SaveUtf8);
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

/// The colours of the edited text: nothing to do while they are of the text as it is; else (the text was edited) the grammar is asked, once for the
/// text as it is and again only when the worker has finished a block since (it repaints the window when it does), and the old colours, moved by
/// the edits, stay until the new ones are there. Each ask is a pass over the whole text, so a frame that waits makes none (EDIT-315).
fn refresh_colours(ui: &Ui, colours: &mut Option<Colours>, asked: &mut Option<(u64, u64)>, edit_total: u64, word: &str, text: &str) {
    let now = (edit_total, crate::syntax::generation());
    if colours.as_ref().is_some_and(|c| c.fresh) || *asked == Some(now) {
        return;
    }
    *asked = Some(now);
    super::cache::note_ask();
    let shown = paint::spans(word, text);
    if shown.pending {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    } else {
        *colours = Some(Colours::new(shown.spans, colours.as_ref()));
    }
}

/// What a frame of the edited text keeps: the layouts, the colours and the edits the box made in the frame.
struct Layouts<'a> {
    text: &'a mut Cache<egui::text::LayoutJob>,
    numbers: &'a mut Cache<egui::text::LayoutJob>,
    colours: Option<&'a Colours>,
    /// the edits the box made before this frame; the box adds its own to `made`
    before: u64,
    made: &'a std::cell::RefCell<Vec<(usize, usize, usize)>>,
    /// the text is only shown (EDIT-340)
    locked: bool,
}

/// The key of a layout of `len` bytes (or `len` lines, for the numbers) in this frame.
fn key_of(ui: &Ui, colours: u64, edits: u64, len: usize, size: f32) -> Key {
    Key { colours, edits, len, size: size.to_bits(), scale: ui.ctx().pixels_per_point().to_bits(), palette: theme::generation() }
}

/// The text box of a file that is edited: the numbers at the left, the text coloured by the colours (moved by the edits the box has made in this
/// very frame, so one layout is the right one; a part that is not of this text is plain, never out of range), no wrapping, Tab typing a tab. Its
/// layouts are kept while nothing changed, so a frame without an edit lays out nothing.
fn editor(ui: &mut Ui, text: &mut String, kept: Layouts, size: f32, scroll_to: Option<usize>, id: egui::Id) {
    let row = ui.ctx().fonts_mut(|f| f.row_height(&FontId::new(size, FontFamily::Monospace)));
    let lines = text.matches('\n').count() + 1;
    let Layouts { text: text_layout, numbers, colours, before, made, locked } = kept;
    // the box scrolls the cursor into view at every key: in one step, never an animation that repaints every frame (as the note editor scrolls, and the
    // panels' scroll areas)
    let mut area = egui::ScrollArea::both().auto_shrink([false, false]).animated(false);
    if let Some(line) = scroll_to {
        area = area.vertical_scroll_offset(row * line as f32);
    }
    let generation = colours.map_or(0, |c| c.generation);
    area.show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            // (the job is kept, the layout is asked of egui at every frame: it answers from its own cache, which stays warm; a frame that did not ask would
            // lose every paragraph of the text from it, and the next key would shape the whole text again)
            let gutter = ui.painter().layout_job(numbers.get(key_of(ui, 0, 0, lines, size), || paint::numbers_job(1, lines, size)));
            ui.add(egui::Label::new(egui::WidgetText::Galley(gutter)).selectable(false));
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                let t = buf.as_str();
                let edits = before + made.borrow().len() as u64;
                let job = text_layout.get(key_of(ui, generation, edits, t.len(), size), || {
                    let moved;
                    let spans: &[(std::ops::Range<usize>, crate::syntax::Kind)] = match (colours, made.borrow().as_slice()) {
                        (None, _) => &[],
                        (Some(c), []) => c.spans.as_slice(),
                        (Some(c), edited) => {
                            moved = super::cache::shift_spans(&c.spans, edited);
                            moved.as_slice()
                        }
                    };
                    let mut job = paint::job(t, spans, 0..t.len(), size);
                    job.wrap.max_width = f32::INFINITY;
                    job
                });
                ui.painter().layout_job(job)
            };
            // (the text box edits through `NoteText`, which finds the byte of a char without walking the text from the start, PERF-075)
            let mut buffer = crate::text_buffer::NoteText::between(text, 0, usize::MAX).logging(made);
            let edit = egui::TextEdit::multiline(&mut buffer).id(id).frame(egui::Frame::NONE).desired_width(f32::INFINITY).lock_focus(true).interactive(!locked).layouter(&mut layouter);
            ui.add(edit);
        });
    });
}

/// The tab of a file that is edited (EDIT-315).
fn edit_tab(ui: &mut Ui, tab: &mut TextTab, word: &str, size: f32, id: egui::Id) {
    let TextTab { doc: Some(doc), colours, scroll_to, text_layout, numbers_layout, focus_asked, edit_total, asked, edit_id, .. } = tab else { return };
    if let Some(old) = edit_id.replace(id).filter(|old| *old != id) {
        if ui.memory(|m| m.has_focus(old)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    // the keyboard goes to the text when it is first shown and nothing else has it, so a file that is opened is typed into at once
    if !std::mem::replace(focus_asked, true) && ui.memory(|m| m.focused().is_none()) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    refresh_colours(ui, colours, asked, *edit_total, word, &doc.text);
    let made = std::cell::RefCell::new(Vec::new());
    let kept = Layouts { text: text_layout, numbers: numbers_layout, colours: colours.as_ref(), before: *edit_total, made: &made, locked: doc.unused.is_some() };
    editor(ui, &mut doc.text, kept, size, scroll_to.take(), id);
    let made = made.into_inner();
    if !made.is_empty() {
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now();
        *edit_total += made.len() as u64;
        // the colours of the text before, moved by the edits (as the layout of this frame moved them), until the grammar has looked at the new text
        *colours = colours.as_ref().map(|c| c.shifted(&made));
    }
}

/// The buffer of a text file that can be edited, and nothing else of its tab: no menu, no bars, and the file is not read (VAULT-072).
pub(crate) fn edit_only(ui: &mut Ui, tab: &mut TextTab, rel: &Path, size: f32) {
    let word = crate::text_view::kind::language_of(&rel.to_string_lossy());
    let id = ui.scope_id().with(("text-edit", rel));
    edit_tab(ui, tab, &word, size, id);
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
    /// Write the vault's state now; a failure is told.
    fn save_state_or_tell(&mut self) {
        if let Err(e) = self.save_vault_state() {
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
    pub(crate) fn text_act(&mut self, rel: &Path, abs: &Path, act: Act) {
        match act {
            Act::Reopen(set) => {
                // the menu offers it only without unsaved edits; the act checks too, since reading the file again drops the buffer (DATA-009)
                if self.is_dirty_at(rel) {
                    return self.toast_note(format!("“{}” has changes that are not saved: save them first, then read the file again", crate::vault::rel_to_string(rel)), rel.to_path_buf());
                }
                self.remember_charset(rel, set);
                self.text_tabs.entry(rel.to_path_buf()).or_default().reopen(abs, set);
            }
            Act::SaveUtf8 => {
                self.remember_charset(rel, None);
                let tab = self.text_tabs.entry(rel.to_path_buf()).or_default();
                tab.remembered = None;
                if let Some(doc) = tab.doc.as_mut() {
                    doc.use_utf8();
                }
                // written like the autosave writes: not while a sync has the files (SYNC-013); the buffer is dirty, so the autosave saves it when it is free
                // and not at the old path while a move of the source folders has ended and is not followed yet (#1372)
                if let Some(held) = self.try_hold_sync_tree() {
                    self.save_text(&held, rel);
                }
            }
            Act::Convert(end) => {
                if let Some(doc) = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()) {
                    doc.convert_to(end);
                }
            }
            Act::KeepEnds => {
                self.vdata.state.keep_line_ends.push(crate::vault::rel_to_string(rel));
                self.save_state_or_tell();
            }
            Act::KeepEncoding => {
                self.vdata.state.keep_encoding.push(crate::vault::rel_to_string(rel));
                self.save_state_or_tell();
            }
            Act::ConvertUtf8 => {
                self.remember_charset(rel, None);
                let tab = self.text_tabs.entry(rel.to_path_buf()).or_default();
                tab.remembered = None;
                if let Some(doc) = tab.doc.as_mut() {
                    doc.use_utf8();
                }
            }
        }
    }

    /// Take a read of the open text file `rel` in ([`TextTab::sync`]), after a buffer that is the only copy of its text is held (DATA-044).
    pub(super) fn take_in_read(&mut self, rel: &Path, abs: &Path, loaded: &Arc<Loaded>) {
        if self.text_tabs.get(rel).is_some_and(|t| t.is_news(loaded)) {
            self.hold_on_to_only_copy(rel);
        }
        if let Some(tab) = self.text_tabs.get_mut(rel) {
            tab.sync(abs, loaded);
        }
    }

    /// The tab of the text file `rel`: its lines, edited in place (EDIT-315) or, for a file that cannot be edited, read-only
    /// (EDIT-202). A file that is no text any more, or cannot be read, says so.
    pub(crate) fn text_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        self.unplaced_bar(ui, &rel);
        let Some(vault) = self.vault.as_ref() else { return };
        let abs = vault.abs(&rel);
        let size = (self.fonts.editor().rendered.size * 0.9).round();
        let key = crate::vault::rel_to_string(&rel);
        let kept = (self.vdata.state.keep_line_ends.contains(&key), self.vdata.state.keep_encoding.contains(&key));
        // the choice made in the menu of the status line wins over the detector
        let chosen = self.vdata.state.text_charsets.get(&key).and_then(|n| Charset::from_name(n));
        let loaded = file::cached(&abs);
        if let Loaded::Text(text) = &*loaded {
            self.xml_diagram_offer(ui, &rel, &text.text);
        }
        self.text_tabs.entry(rel.clone()).or_default().remembered = chosen;
        self.take_in_read(&rel, &abs, &loaded);
        let tab = self.text_tabs.entry(rel.clone()).or_default();
        let (open_program, menu) = status_row(ui, tab, &loaded);
        let asked = tab.doc.as_ref().and_then(|doc| bars(ui, doc, kept));
        ui.add_space(4.0);
        let word = super::kind::language_of(&rel.to_string_lossy());
        // (from the path on disk, not the one in the vault: the same path in another vault is another text box, and its undo cannot bring this one back)
        let id = ui.scope_id().with(("text-edit", &abs));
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
