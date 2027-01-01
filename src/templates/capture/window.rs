//! The two small windows of a capture: the one-key menu (TPL-030, TPL-031) and the capture window that shows only the new text
//! (TPL-035). They draw and say what the person did; what is written where, and the way back, is `app/capture.rs`.

use super::follow::Move;
use super::keys::{up, Keys, Press};
use super::plan::Spot;
use crate::dialog::Dialog;
use crate::i18n::tr;
use crate::link_assist::{LinkAssist, Setup};
use crate::templates::merge::{Decision, Plan};
use crate::templates::muted;
use crate::theme;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, Key, Modifiers};
use std::path::PathBuf;

/// The one-key menu: the keys and the level (prefix) that is shown.
pub struct Menu {
    pub keys: Keys,
    pub prefix: String,
    /// why the drop-ins cannot be used now (TPL-103): they are greyed
    pub blocked: Option<String>,
}

/// What the menu did in a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuStep {
    Open,
    /// Esc on the first level, the cross, or a click outside
    Close,
    /// the template (its id) the person picked
    Pick(String),
}

impl Menu {
    pub fn new(keys: Keys, blocked: Option<String>) -> Menu {
        Menu { keys, prefix: String::new(), blocked }
    }

    fn press(&mut self, c: char) -> Option<MenuStep> {
        match self.keys.press(&self.prefix, c) {
            // a greyed drop-in does nothing
            Press::Pick(_) if self.blocked.is_some() && self.keys.item(&format!("{}{c}", self.prefix)).is_some_and(|i| i.drop_in) => None,
            Press::Pick(id) => Some(MenuStep::Pick(id)),
            Press::Enter(prefix) => {
                self.prefix = prefix;
                None
            }
            Press::Nothing => None,
        }
    }

    /// One frame. Letters and digits go by the keys; Esc goes up one level and then closes.
    pub fn show(&mut self, ctx: &egui::Context) -> MenuStep {
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.prefix.is_empty() {
                return MenuStep::Close;
            }
            self.prefix = up(&self.prefix);
        }
        let typed: Vec<char> = ctx.input(|i| i.events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.chars().collect::<Vec<_>>()) } else { None }).flatten().collect());
        for c in typed {
            if let Some(step) = self.press(c) {
                return step;
            }
        }
        let mut clicked = None;
        let title = if self.prefix.is_empty() { "Capture".to_string() } else { format!("Capture: {} ({})", self.keys.group_name(&self.prefix), self.prefix) };
        let resp = Dialog::new("capture-menu", title).width(340.0).show(ctx, |ui| {
            let (drop_ins, captures): (Vec<_>, Vec<_>) = self.keys.rows(&self.prefix).into_iter().partition(|r| r.drop_in);
            for (title, rows, greyed) in [(tr("tpl-capture-drop-ins"), drop_ins, self.blocked.as_deref()), (tr("tpl-capture-captures"), captures, None)] {
                if rows.is_empty() {
                    continue;
                }
                ui.label(muted(title));
                if let Some(why) = greyed {
                    ui.label(muted(why));
                }
                for row in rows {
                    let text = format!("{}   {}{}", row.key, row.label, if row.group { " ▸" } else { "" });
                    // a level can be opened and looked at; a template of it cannot be picked
                    if ui.add_enabled(greyed.is_none() || row.group, egui::Button::new(text)).clicked() {
                        clicked = Some(row.key);
                    }
                }
            }
            if !self.keys.problems.is_empty() {
                ui.separator();
                ui.label(muted(format!("{} template key problem(s)", self.keys.problems.len())));
                for (id, why) in &self.keys.problems {
                    ui.label(muted(format!("{id}: {why}")));
                }
            }
            theme::hint(ui, "Press the key. Esc: back.");
        });
        if let Some(c) = clicked {
            if let Some(step) = self.press(c) {
                return step;
            }
        }
        if resp.should_close() {
            return MenuStep::Close;
        }
        MenuStep::Open
    }
}

/// Where the person was when the capture started (TPL-035): to go back there when it is done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Back {
    /// the pane that had the focus, and its active tab
    pub pane: usize,
    pub tab: usize,
    /// the note of that tab (none: a view that is no note)
    pub note: Option<PathBuf>,
    /// the cursor (primary, secondary) of the note, as char indices
    pub cursor: Option<(usize, usize)>,
}

/// Where the text of the window goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dest {
    /// a new note named `name` in `folder`; `prefix`: the vault's date prefix goes in front of the name (not for the template's own `filename`, TPL-090)
    NewNote { folder: PathBuf, name: String, prefix: bool },
    /// into the note `rel` at `spot`; `existed`: the note was there when the window opened, so a note that is gone later is not made again (TPL-098);
    /// a note that was not there is made (a name alone goes into `folder`)
    Note { rel: PathBuf, spot: Spot, existed: bool },
}

impl Dest {
    /// What the window says about where the text goes.
    pub fn describe(&self) -> String {
        match self {
            Dest::NewNote { folder, name, .. } => {
                if folder.as_os_str().is_empty() {
                    format!("Into a new note “{name}”")
                } else {
                    format!("Into a new note “{name}” in {}", folder.display())
                }
            }
            Dest::Note { rel, spot, .. } => {
                let note = rel.file_name().map(|n| crate::markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
                match spot {
                    Spot::Heading { path, prepend } => format!("Into “{note}” under {}{}", path.join(" ▸ "), if *prepend { " (at the top)" } else { "" }),
                    Spot::Journal { heading } => format!("Into “{note}” under today: {heading}"),
                }
            }
        }
    }
}

/// The capture window: only the new text (TPL-035).
pub struct Window {
    pub title: String,
    pub dest: Dest,
    pub text: String,
    pub back: Back,
    /// the merge of the template's properties into the target note, planned and decided before the window opened (TPL-092); none for a new note
    pub props: Option<(Plan, Vec<Decision>)>,
    /// the front matter of a new note: not shown, written unchanged in front of the text by Done (TPL-093); empty for a capture into a note
    pub front: String,
    /// why the last Done did not write; the window stays open and the text is kept
    pub error: Option<String>,
    /// the char index the cursor starts at, until the first frame has put it there
    cursor: Option<usize>,
    /// how many of the recorded moves (`Follow`) the window has applied to its paths (TPL-098)
    followed: usize,
    /// the note editor's completion for the text box (TPL-035): `[[`, `![[`, `[[Note#`, aliases and `#tags`, as in a note
    assist: LinkAssist,
    /// the text the window opened with (#1509): what differs from it is what the person typed
    opened: String,
    /// the window opened with text that is nowhere else: the answers of the template's questions, or a text handed in (#1509)
    given: bool,
}

/// What the window did in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Open,
    /// Done, Ctrl+Enter: write the text
    Done,
    /// Cancel, Esc, the cross: nothing is written
    Cancel,
}

/// The id of the text box, which the completion works on.
fn text_id() -> egui::Id {
    egui::Id::unique("capture-text")
}

impl Window {
    /// Enter, Tab and Shift+Tab on lists as the note editor does them (TPL-035, EDIT-005, EDIT-500: `lists::take_key_edit`, the same code). Each
    /// step is an undo point of the text box before and after it, so one Ctrl+Z takes back one step. Before the text box, after the
    /// completion took its keys.
    fn list_keys(&mut self, ui: &egui::Ui, id: egui::Id) {
        if self.cursor.is_some() || !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) else { return };
        let Some(range) = state.cursor.char_range() else { return };
        let (a, b) = (crate::markdown::char_to_byte(&self.text, range.primary.index.into()), crate::markdown::char_to_byte(&self.text, range.secondary.index.into()));
        let Some((text, sel)) = ui.input_mut(|i| crate::lists::take_key_edit(i, &self.text, a.min(b)..a.max(b), crate::callout::quote_enter::enter)) else { return };
        let mut undoer = state.undoer();
        undoer.add_undo(&(range, self.text.clone()));
        self.text = text;
        let now = CCursorRange::two(CCursor::new(crate::markdown::byte_to_char(&self.text, sel.start)), CCursor::new(crate::markdown::byte_to_char(&self.text, sel.end)));
        undoer.add_undo(&(now, self.text.clone()));
        state.set_undoer(undoer);
        state.cursor.set_char_range(Some(now));
        state.store(ui.ctx(), id);
    }

    /// The window for `text` with the cursor at the char index `cursor`.
    pub fn new(title: String, dest: Dest, text: String, cursor: usize, back: Back) -> Window {
        Window { title, dest, back, props: None, front: String::new(), error: None, cursor: Some(cursor), followed: 0, assist: LinkAssist::for_text(text_id()), opened: text.clone(), given: false, text }
    }

    /// Follow the `moves` the window has not seen yet, in order, each once: its target (or the folder of its new note) and the note of its way
    /// back go where Shale moved them (TPL-098, #1405).
    pub fn follow(&mut self, moves: &[Move]) {
        for m in moves.iter().skip(self.followed) {
            let path = match &mut self.dest {
                Dest::Note { rel, .. } => rel,
                Dest::NewNote { folder, .. } => folder,
            };
            if let Some(p) = m.of(path.as_path()) {
                *path = p;
            }
            if let Some(p) = self.back.note.as_deref().and_then(|n| m.of(n)) {
                self.back.note = Some(p);
            }
        }
        self.followed = moves.len();
    }

    /// Is a suggestion list of the completion open (tests)?
    #[cfg(test)]
    pub(crate) fn list_open(&self) -> bool {
        self.assist.is_open()
    }

    /// One frame. With a `setup` the text box completes links and tags as a note does (TPL-035); the list takes Esc first, so the
    /// first Esc with a list open closes only the list.
    pub fn show(&mut self, ctx: &egui::Context, setup: Option<Setup>) -> Outcome {
        let mut outcome = Outcome::Open;
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            outcome = Outcome::Done;
        }
        let id = text_id();
        let resp = Dialog::new("capture", &self.title).width(560.0).show(ctx, |ui| {
            ui.label(muted(self.dest.describe()));
            // the completion takes its keys before the text box (arrows, Enter, Tab, Esc), then looks at what the box did
            if let Some(s) = &setup {
                self.assist.set_up(s);
            }
            let handled = setup.is_some_and(|s| self.assist.take_keys(ui, &mut self.text, s.vault).handled);
            self.assist.arm(&self.text, handled);
            if !handled {
                self.list_keys(ui, id);
            }
            let mut out = egui::TextEdit::multiline(&mut self.text).id(id).desired_rows(8).desired_width(f32::INFINITY).lock_focus(true).show(ui);
            if let Some(at) = self.cursor.take() {
                out.state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
                // (the window was opened just now: what the box would undo to is the text of the one before, EDIT-511)
                out.state.set_undoer(Default::default());
                out.state.clone().store(ui.ctx(), id);
                out.response.request_focus();
            }
            if let Some(s) = setup {
                // (the helpers only take text here, so no pick has an action to do, TPL-035)
                self.assist.after(ui, &mut self.text, s.vault, &out, true, handled);
            }
            if let Some(e) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Done").strong()).clicked() {
                    outcome = Outcome::Done;
                }
                if ui.button("Cancel").clicked() {
                    outcome = Outcome::Cancel;
                }
            });
            theme::hint(ui, "Ctrl+Enter: Done. Esc: close the list, then Cancel: nothing is written.");
        });
        if outcome == Outcome::Open && resp.should_close() {
            outcome = Outcome::Cancel;
        }
        outcome
    }
}

impl Window {
    /// The window opened with text that is nowhere else (#1509).
    pub fn set_given(&mut self, given: bool) {
        self.given = given;
    }

    /// Does the window hold text that would be lost with it (#1509)? A blank window holds nothing; otherwise the text that was given at the start, or the person's typing.
    pub fn changed(&self) -> bool {
        !self.text.trim().is_empty() && (self.given || self.text != self.opened)
    }
}
