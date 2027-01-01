//! Link helpers for any text box: `[[` suggests notes and drawings, `[[p ` suggests people,
//! `[!` / `[[!` opens the file picker. Used by the note editor and by text in drawings.
//!
//! A text box that wants the helpers calls, each frame:
//! 1. [`LinkAssist::take_keys`] before the text box is drawn (the popups need the arrow keys,
//!    Enter, Tab and Esc before the text box sees them),
//! 2. [`LinkAssist::arm`] right before the text box (after any other change to the text),
//! 3. [`LinkAssist::after`] with the text box's output (popups, picking, safety net).

mod at;
mod at_names;
mod group;
mod tick;
pub use at_names::{NOTES, PEOPLE};

use crate::editor::EditorAction;
use crate::link_list;
use crate::markdown;
use crate::media::intake::{Choice, OutsideFiles};
use crate::name_match::{self, Names, Needle};
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Key, Modifiers, Ui};
use egui::text::{CCursor, CCursorRange};
use std::path::Path;

/// State of the `[!path` file picker.
/// The items, the labels and the new blocks of a list of suggestions.
type Listed = (Vec<(String, bool)>, Vec<String>, Vec<Option<NewBlock>>);

/// A block that has no ID yet, listed after `[[Note#^`: picking it writes `id` at the end of its line `line`
/// (which reads `text`) in the note `note` (the link's name; none: the note being edited).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewBlock {
    pub note: Option<String>,
    pub line: usize,
    pub text: String,
    pub id: String,
}

#[derive(Default)]
pub(crate) struct MediaPicker {
    pub(crate) active: bool,
    pub(crate) sel: usize,
    pub(crate) items: Vec<crate::media::Entry>,
    /// (folder, partial) the items were listed for
    key: Option<(std::path::PathBuf, String)>,
    /// Esc pressed for the picker starting at this byte
    dismissed: Option<usize>,
    /// cursor (byte) when the picker was last shown
    cursor: Option<usize>,
    /// the popup was drawn in the last frame
    shown: bool,
    /// byte where the `[!` of the shown picker starts
    start: Option<usize>,
    error: Option<String>,
    /// what to do with files from outside the vault for this pick, set with Alt+Shift+L (MEDIA-019);
    /// None: what the setting says
    pub(crate) how: Option<Choice>,
    /// a media file from outside the vault was picked and the setting is Ask: the picker asks
    /// whether to copy or link it
    pub(crate) asking: Option<std::path::PathBuf>,
}

/// What [`LinkAssist::take_keys`] did this frame.
#[derive(Default)]
pub struct Keys {
    /// the text changed (a pick or a Tab completion)
    pub changed: bool,
    pub action: Option<EditorAction>,
    /// the file picker took a key
    pub handled: bool,
    /// the file picker is open: Enter / Tab must not reach other helpers of the text box
    pub picker_open: bool,
    /// an entry of the `[[` list is being picked
    pub picking: bool,
}

/// What a `[[` list was made from (PERF-043): the names of the vault, the text typed, whether it is an embed, and for the
/// people list the vault's generation (the contacts are read from the notes), the address books and the new-contact folder.
#[derive(PartialEq)]
struct Made {
    stamp: (u64, u64),
    q: String,
    embed: bool,
    people: Option<(u64, Vec<String>, String)>,
}

pub struct LinkAssist {
    /// id of the text box the helpers work on
    pub id: egui::Id,
    /// where the text of that box starts in the note (EDIT-240)
    pub base: crate::editor::Base,
    /// folder where `[[p` makes a new contact note (the first own address book; set from the app's settings)
    pub people_dir: String,
    /// the folders of all address books (PPL-001): `[[p` lists the people of every one
    pub books: Vec<String>,
    /// the folder and the name of each address book: two groups of one name are told apart by it (PPL-041)
    pub book_names: Vec<(String, String)>,
    /// the setting for numbered headings (CFG-042): the heading list shows the numbers
    pub numbered_headings: bool,
    /// the setting for files from outside the vault (MEDIA-019): what a pick does with them
    pub outside: OutsideFiles,
    /// the text box only takes text (the capture window, a question of a template, #1205): no entry makes a note, a contact or a
    /// block ID, and the `[!` picker and the `[[d ` list stay shut, so no pick needs the app to do more than write its link
    pub links_only: bool,
    /// this frame: the `!` menu asked for a contact group
    asked_group: bool,
    /// the box shows a note, so a pick of the list of a link source may download the file into the vault (EXT-441); [`LinkAssist::after_or_at`] says so each frame
    pub downloads: bool,
    pub(crate) ac_active: bool,
    /// byte where the `[[` of the open suggestions starts
    ac_start: Option<usize>,
    /// Esc was pressed for the suggestions starting at this byte
    ac_dismissed: Option<usize>,
    pub(crate) ac_sel: usize,
    pub(crate) ac_items: Vec<(String, bool)>,
    /// what the items were made from: while it is the same, the items are kept (PERF-043)
    ac_made: Option<Made>,
    /// the names of the vault the list scores the typed text against, collected again only when they change (PERF-040)
    names: name_match::Cache,
    /// for each item of the list: the block that has no ID yet and gets one when the item is picked (LINK-009)
    ac_new: Vec<Option<NewBlock>>,
    /// what the list shows for each item (the people list shows names, not link texts)
    pub(crate) ac_labels: Vec<String>,
    /// the open list is the `[[p` people list
    ac_people: bool,
    pub(crate) media: MediaPicker,
    /// the `[[d ` list of Paperless documents (DMS-031): idle while no server is configured
    pub(crate) dms: crate::dms::completion::Completion,
    /// this frame: the Paperless row picked by keyboard
    dms_pick: Option<usize>,
    /// the `[[x ` list of an add-on that declares a prefix (EXT-024, FRG-204): idle while no add-on does
    pub(crate) ext: crate::link_prefix::Open,
    /// this frame: the row of that list picked by keyboard, by its link (the rows may be made again before the pick is written, and a row that is gone is not written)
    ext_pick: Option<String>,
    /// a list opened at a place (EXT-444)
    at: Option<at::At>,
    /// the list of people on a presence line of an attendee list (EDIT-475)
    tick: tick::Tick,
    /// this frame: the text before that list wrote a pick into it, for the step of undo
    pub(crate) tick_written: Option<String>,
    /// the tag list for `#ta` and `tags:` (EDIT-120)
    pub(crate) tags: crate::tag_assist::ListAssist,
    /// the list of citation keys and labels after `@` (EDIT-124)
    pub(crate) cites: crate::tag_assist::ListAssist,
    /// the callout types after `[!` in a quote (EDIT-169)
    pub(crate) callouts: crate::tag_assist::ListAssist,
    /// the `!` menu of insert actions (EDIT-170)
    pub(crate) bang: crate::tag_assist::ListAssist,
    /// the lists of a template note: the placeholders after `{{` and the keys of its `template:` block (EDIT-295 to EDIT-297)
    pub(crate) template: crate::tag_assist::TemplateLists,
    /// the lists of the front matter of any note: the property names and their values (EDIT-310 to EDIT-314)
    pub(crate) front: crate::tag_assist::TemplateLists,
    /// the document of the note, which the list of citations reads from
    pub(crate) thesis: std::sync::Arc<crate::thesis::View>,
    /// this frame: the `[[` entry picked by keyboard
    ac_pick: Option<usize>,
    /// this frame: the text going into the text box, and the picker state then
    text_before: String,
    picker_before: Option<(usize, usize, String)>,
}

/// What a text box with the helpers reads besides its text: the vault and the settings that shape the lists.
#[derive(Clone, Copy)]
pub struct Setup<'a> {
    pub vault: &'a Vault,
    pub cfg: &'a crate::config::Config,
    pub vault_settings: &'a crate::vault_state::VaultSettings,
}

impl<'a> Setup<'a> {
    /// The setup when a vault is open (none: the text box has no helpers).
    pub fn of(vault: Option<&'a Vault>, cfg: &'a crate::config::Config, vault_settings: &'a crate::vault_state::VaultSettings) -> Option<Setup<'a>> {
        vault.map(|vault| Setup { vault, cfg, vault_settings })
    }
}

impl LinkAssist {
    /// The helpers for a text box that only takes text (`links_only`), id `id`.
    pub fn for_text(id: egui::Id) -> LinkAssist {
        LinkAssist { links_only: true, ..LinkAssist::new(id) }
    }

    /// Before the text box of a frame: the settings of `setup` (see [`LinkAssist::apply_settings`]).
    pub fn set_up(&mut self, setup: &Setup) {
        self.apply_settings(setup.cfg, setup.vault_settings);
    }
}

/// Keep the elements of `v` whose place in `keep` is true (those past its end stay).
fn masked<T>(v: &mut Vec<T>, keep: &[bool]) {
    let mut i = 0;
    v.retain(|_| {
        i += 1;
        keep.get(i - 1).copied().unwrap_or(true)
    });
}

/// What was typed after a `[!` in the text: the path so far (`typed`) sits at `start..cursor` (byte
/// offsets), to be completed against the vault and the home folder.
#[derive(Clone, Copy)]
struct MediaTyped<'a> {
    vault: &'a Vault,
    home: &'a Path,
    start: usize,
    cursor: usize,
    typed: &'a str,
}

impl LinkAssist {
    pub fn new(id: egui::Id) -> Self {
        LinkAssist {
            id,
            base: crate::editor::Base::WHOLE,
            people_dir: crate::import::people::DEFAULT_DIR.into(),
            books: vec![crate::import::people::DEFAULT_DIR.into()],
            book_names: vec![],
            numbered_headings: true,
            outside: OutsideFiles::default(),
            links_only: false,
            asked_group: false,
            downloads: false,
            ac_active: false,
            ac_start: None,
            ac_dismissed: None,
            ac_sel: 0,
            ac_items: vec![],
            ac_made: None,
            names: Default::default(),
            ac_new: vec![],
            ac_labels: vec![],
            ac_people: false,
            media: MediaPicker::default(),
            dms: Default::default(),
            dms_pick: None,
            ext: Default::default(),
            ext_pick: None,
            at: None,
            tick: Default::default(),
            tick_written: None,
            tags: Default::default(),
            cites: Default::default(),
            callouts: Default::default(),
            bang: Default::default(),
            template: Default::default(),
            front: Default::default(),
            thesis: Default::default(),
            ac_pick: None,
            text_before: String::new(),
            picker_before: None,
        }
    }

    /// Is the `[!` file picker popup on screen?
    pub fn picker_visible(&self) -> bool {
        self.media.shown
    }

    /// Is a suggestion list or the file picker open?
    pub fn is_open(&self) -> bool {
        self.at.is_some()
            || self.tick.list.open
            || self.media.active
            || self.ac_active
            || self.dms.open
            || self.ext.open
            || self.tags.active
            || self.cites.is_open()
            || self.callouts.is_open()
            || self.bang.is_open()
            || self.template.is_open()
            || self.front.is_open()
    }

    /// Short description of the picker state (testing aid).
    pub fn debug_state(&self) -> String {
        format!(
            "picker active={} shown={} sel={} items={} dismissed={:?} start={:?} | suggestions active={} (input method is switched off while either is open)",
            self.media.active,
            self.media.shown,
            self.media.sel,
            self.media.items.len(),
            self.media.dismissed,
            self.media.start,
            self.ac_active
        )
    }

    /// Where the cursor is in a `[!path` that is being typed: (cursor byte, byte where the `[!` starts, the path so far).
    fn media_context(&self, ui: &Ui, text: &str) -> Option<(usize, usize, String)> {
        let cur = self.sel().get(ui.ctx()).filter(|r| r.is_empty()).map(|r| self.sel().byte_of(text, r.primary.index.0)).or(self.media.cursor)?;
        crate::media::media_query(text, cur).map(|(start, typed)| (cur, start, typed))
    }

    fn set_cursor_byte(&self, ui: &Ui, text: &str, byte: usize) {
        let c = markdown::byte_to_char(text, byte);
        self.sel().set(ui.ctx(), CCursorRange::one(CCursor::new(c)));
    }

    /// The selection of the text box the helpers work on (EDIT-240).
    fn sel(&self) -> crate::editor::Sel {
        crate::editor::Sel { id: self.id, base: self.base }
    }

    fn picking(&self) -> bool {
        self.ac_pick.is_some()
            || self.tick.pick.is_some()
            || self.dms_pick.is_some()
            || self.ext_pick.is_some()
            || self.tags.pick.is_some()
            || self.cites.pick.is_some()
            || self.callouts.pick.is_some()
            || self.bang.pick.is_some()
            || self.template.picking()
            || self.front.picking()
    }

    /// Does an open list take keys now, so that Ctrl+J and Ctrl+K are its rows' and no key sequence begins (KEY-089)? A list with no row does not.
    pub fn takes_keys(&self) -> bool {
        let lists = [&self.tags, &self.cites, &self.callouts, &self.bang];
        self.ac_active && !self.ac_items.is_empty()
            || self.tick.list.open && self.tick.list.rows().next().is_some()
            || self.media.active && !self.media.items.is_empty()
            || self.media.asking.is_some()
            || self.dms.open && (!self.dms.rows.is_empty() || self.dms.rest().can_ask())
            || self.ext.open && self.ext.takes_keys()
            || lists.iter().any(|l| l.takes_keys())
            || self.template.takes_keys()
            || self.front.takes_keys()
    }

    /// The keys of the open Paperless list.
    fn take_dms_keys(&mut self, ui: &mut Ui, switch: &crate::keys::LinkKey) {
        if !self.dms.open {
            return;
        }
        let n = self.dms.rows.len();
        // (taken first and acted on after: a step can ask the server for more, which must not happen inside the input's lock)
        let further = self.dms.rest().can_ask();
        let (down, up, flip, pick, esc) = ui.input_mut(|i| {
            let any = n > 0;
            ((any || further) && down_key(i), any && up_key(i), any && switch.take(i), any && (i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab)), i.consume_key(Modifiers::NONE, Key::Escape))
        });
        if down {
            self.dms.step(true, ui.ctx());
        }
        if up {
            self.dms.step(false, ui.ctx());
        }
        // this pick does the other one of link and download (DMS-039, EXT-447)
        if flip {
            self.dms.flip = !self.dms.flip;
        }
        if pick {
            self.dms_pick = Some(self.dms.sel.min(n - 1));
        }
        if esc {
            self.dms.open = false;
            self.ac_dismissed = self.ac_start;
        }
    }

    /// Before the text box: take the keys the open popups need.
    pub fn take_keys(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault) -> Keys {
        let mut out = Keys::default();
        self.ac_pick = None;
        if self.ac_active && !self.ac_items.is_empty() {
            let n = self.ac_items.len();
            ui.input_mut(|i| {
                if down_key(i) {
                    self.ac_sel = (self.ac_sel + 1) % n;
                }
                if up_key(i) {
                    self.ac_sel = (self.ac_sel + n - 1) % n;
                }
                if i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab) {
                    self.ac_pick = Some(self.ac_sel.min(n - 1));
                }
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    self.ac_active = false;
                    self.ac_dismissed = self.ac_start;
                }
            });
        }
        self.dms_pick = None;
        let switch = crate::keys::link_switch(ui.ctx());
        self.take_dms_keys(ui, &switch);
        self.take_list_keys(ui, text);
        out.picking = self.picking();

        // `[!path` file picker: Tab completes, arrows choose, Enter picks, Esc closes.
        let home = crate::userdirs::home_dir().unwrap_or_default();
        // the question "copy or link?" for a file that was just picked: C, L, Esc and nothing else
        if let Some(src) = self.media.asking.clone() {
            let (copy, link, esc) = ui.input_mut(|i| {
                let keys = (i.consume_key(Modifiers::NONE, Key::C) || i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::L), i.consume_key(Modifiers::NONE, Key::Escape));
                // what else is typed does not reach the text
                i.events.retain(|e| match e {
                    egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(_) => false,
                    egui::Event::Key { key, modifiers, pressed: true, .. } => {
                        modifiers.any() || !matches!(key, Key::Tab | Key::Backspace | Key::Delete | Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End)
                    }
                    _ => true,
                });
                keys
            });
            out.handled = true;
            out.picker_open = true;
            let how = if copy {
                Some(Choice::Copy)
            } else if link {
                Some(Choice::Link)
            } else {
                None
            };
            if esc {
                self.media.asking = None;
            } else if let Some(how) = how {
                match self.media_context(ui, text) {
                    Some((cb, start, typed)) => {
                        let (c, a) = self.media_finish(ui, text, &MediaTyped { vault, home: &home, start, cursor: cb, typed: &typed }, &src, how);
                        out.changed |= c;
                        out.action = a;
                    }
                    None => self.media.asking = None,
                }
            }
            return out;
        }
        // Esc closes the picker whenever it was on screen, whatever state the cursor is in.
        if self.media.shown && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.media.dismissed = self.media.start;
            self.media.active = false;
            self.media.shown = false;
            out.handled = true;
        }
        if self.media.active {
            if let Some((cb, start, typed)) = self.media_context(ui, text) {
                let n = self.media.items.len();
                // for this pick, files from outside the vault are linked where they are, or copied (MEDIA-019, EXT-447)
                let toggle = ui.input_mut(|i| switch.take(i));
                if toggle {
                    self.media.how = Some(self.media.how.or(self.outside.choice()).map_or(Choice::Link, Choice::toggled));
                }
                let (down, up, tab, enter, esc) =
                    ui.input_mut(|i| (n > 0 && down_key(i), n > 0 && up_key(i), n > 0 && i.consume_key(Modifiers::NONE, Key::Tab), n > 0 && i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
                if down {
                    self.media.sel = (self.media.sel + 1) % n;
                }
                if up {
                    self.media.sel = (self.media.sel + n - 1) % n;
                }
                if esc {
                    self.media.dismissed = Some(start);
                    self.media.active = false;
                }
                if tab {
                    out.changed |= self.media_tab(ui, text, &MediaTyped { vault, home: &home, start, cursor: cb, typed: &typed });
                }
                if enter {
                    if let Some(e) = self.media.items.get(self.media.sel.min(n - 1)).cloned() {
                        let (c, a) = self.media_accept(ui, text, &MediaTyped { vault, home: &home, start, cursor: cb, typed: &typed }, &e);
                        out.changed |= c;
                        if a.is_some() {
                            out.action = a;
                        }
                    }
                }
                // only count as handled when the picker actually took a key
                out.handled = down || up || tab || enter || esc || toggle;
                // a list with no row holds no key: Enter and Tab do what they do without it (EDIT-002, #1613)
                out.picker_open = n > 0;
            } else {
                self.media.active = false;
            }
        }
        out
    }

    /// Right before the text box is drawn: remember the text and picker state going in, for the
    /// safety net in [`LinkAssist::after`]. `handled` = [`Keys::handled`] of this frame.
    pub fn arm(&mut self, text: &str, handled: bool) {
        self.picker_before = if self.media.active && !handled { self.media.cursor.and_then(|cb| crate::media::media_query(text, cb).map(|(st, typed)| (cb, st, typed))) } else { None };
        // the copy of the text is for the picker's safety net only: a note of 100 000 lines is not copied for every frame (EDIT-290)
        self.text_before.clear();
        if self.picker_before.is_some() {
            self.text_before.push_str(text);
        }
    }

    /// What this frame's lists asked the app to do: a contact group of the `!` menu (EDIT-484), or the vault's settings.
    fn asked(&mut self, notice: bool) -> Option<EditorAction> {
        let group = std::mem::take(&mut self.asked_group).then_some(EditorAction::InsertGroup);
        group.or_else(|| notice.then_some(EditorAction::OpenVaultSettings))
    }

    /// After the text box: the `[[` list and the `[!` picker. `typing` = keys type text (not
    /// vim's normal mode); `handled` = [`Keys::handled`] of this frame.
    pub fn after(&mut self, ui: &mut Ui, text: &mut String, vault: &Vault, output: &egui::text_edit::TextEditOutput, typing: bool, handled: bool) -> (bool, Option<EditorAction>) {
        let mut changed = false;
        let mut action = None;
        let out = &crate::editor::BoxOut::of(output, self.sel(), ui.clip_rect());
        let resp = out.response;
        let home = crate::userdirs::home_dir().unwrap_or_default();
        let mut media_handled = handled;
        if media_handled && self.media.active && !resp.has_focus() {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            ui.ctx().request_repaint();
        }

        // --- [[ suggestions
        // A press on the open list takes the keyboard from the text box (egui gives up the focus
        // on a press elsewhere) and the list is only shown while the text box has it: keep the
        // list (at the cursor the text box had) and give the keyboard back, so the click can pick.
        let on_list = self.pressed_on_list(ui);
        if on_list && !resp.has_focus() {
            ui.ctx().memory_mut(|m| m.request_focus(self.id));
            ui.ctx().request_repaint();
        }
        let cursor = out.cursor_range.filter(|r| r.is_empty()).map(|r| r.primary.index.0).or_else(|| on_list.then(|| self.sel().get(ui.ctx()).filter(|r| r.is_empty()).map(|r| r.primary.index.0).filter(|c| out.on_screen(*c))).flatten());
        let query = if (resp.has_focus() || on_list) && typing { cursor.and_then(|c| self.typed_query(text, c)) } else { None };
        // a dismissed `[[` stays closed until that `[[` is gone from the text
        if let Some(d) = self.ac_dismissed {
            if !text.get(d.saturating_sub(2)..).map(|t| t.starts_with("[[")).unwrap_or(false) {
                self.ac_dismissed = None;
            }
        }
        let query = query.filter(|(qs, _)| Some(*qs) != self.ac_dismissed);
        // after `[[d ` (the prefix of the vault's Paperless server) the list is the server's, not the notes' (DMS-031)
        let paperless = query.as_ref().and_then(|(qs, q)| self.dms.context(q).map(|t| (*qs, t.to_string())));
        // after `[[g ` (the prefix an add-on declares, EXT-024) the list is the add-on's, made from what the host holds of it (FRG-204)
        let query = self.external_step(ui, (&mut *text, vault), out, cursor, query.filter(|_| paperless.is_none()), (&mut changed, &mut action));
        match query {
            Some((qstart_byte, q)) => {
                self.ac_start = Some(qstart_byte);
                if !self.ac_active {
                    self.ac_sel = 0;
                }
                self.ac_active = true;
                self.fill_suggestions(vault, &q, text);
                if self.ac_sel >= self.ac_items.len() {
                    self.ac_sel = 0;
                }
                let picked = if let Some(pick) = self.ac_pick.take() {
                    Some(pick)
                } else if !self.ac_items.is_empty() {
                    let c = cursor.unwrap_or(0);
                    let pos = out.below(c);
                    let clicked = self.suggestion_popup(ui, pos);
                    if clicked.is_some() {
                        ui.ctx().memory_mut(|m| m.request_focus(self.id));
                    }
                    clicked
                } else {
                    None
                };
                let new_block = picked.and_then(|i| self.ac_new.get(i).cloned().flatten());
                if let Some((name, exists)) = picked.and_then(|i| self.ac_items.get(i).cloned()) {
                    if self.ac_people && !exists {
                        action = Some(EditorAction::CreatePerson(name.clone()));
                    }
                    let cur_byte = markdown::char_to_byte(text, cursor.unwrap_or(0));
                    // `Note|Alias` in a table row (LINK-085)
                    let name = markdown::fit_to_row(text, qstart_byte, &name).into_owned();
                    let insert = if text[cur_byte..].starts_with("]]") { name.clone() } else { format!("{name}]]") };
                    text.replace_range(qstart_byte..cur_byte, &insert);
                    let mut cursor_at = qstart_byte + name.len() + 2;
                    if let Some(nb) = new_block {
                        match nb.note {
                            // the note being edited: the ID goes into the same text, so it is one undo step with the link
                            None => {
                                if let Some(new_text) = markdown::blocks::add_id(text, nb.line, &nb.text, &nb.id) {
                                    let line_end = markdown::line_start_byte(text, nb.line) + text.lines().nth(nb.line).map_or(0, |l| l.trim_end().len());
                                    if line_end <= qstart_byte {
                                        cursor_at += new_text.len() - text.len();
                                    }
                                    *text = new_text;
                                }
                            }
                            Some(note) => action = Some(EditorAction::AddBlockId { note, line: nb.line, text: nb.text, id: nb.id }),
                        }
                    }
                    self.set_cursor_byte(ui, text, cursor_at);
                    if !exists && !self.ac_people && action.is_none() {
                        action = Some(EditorAction::CreateLinkedNote { name: name.clone(), cursor: markdown::byte_to_char(text, cursor_at) });
                    }
                    changed = true;
                    self.ac_active = false;
                }
            }
            None => {
                self.ac_active = false;
                self.ac_start = None;
            }
        }

        // --- [[d  Paperless documents (DMS-031 to DMS-038)
        match paperless {
            Some((qstart_byte, typed)) => {
                self.ac_start = Some(qstart_byte);
                let (c, a) = self.paperless_list(ui, text, out, cursor, qstart_byte, &typed);
                changed |= c;
                action = action.or(a);
            }
            None => {
                self.dms.poll(None, std::time::Instant::now(), ui.ctx());
                self.dms.open = false;
            }
        }

        // --- [! picker safety net: if a key reached the text box instead of the picker, undo what
        // the text box did with it and do the picker's job instead.
        let armed = self.picker_before.is_some();
        if let Some((pcb, pstart, ptyped)) = self.picker_before.take() {
            let before = std::mem::take(&mut self.text_before);
            // (with no row there is nothing to do in the box's place: what it typed stays)
            let rows = !self.media.items.is_empty();
            let inserted = |what: &str| rows && text.len() == before.len() + what.len() && text.get(..pcb) == before.get(..pcb) && text.get(pcb..pcb + what.len()) == Some(what) && text.get(pcb + what.len()..) == before.get(pcb..);
            let (k_down, k_up, k_esc) = ui.input(|i| (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Escape)));
            if inserted("\t") {
                *text = before.clone();
                self.set_cursor_byte(ui, text, pcb);
                self.media_tab(ui, text, &MediaTyped { vault, home: &home, start: pstart, cursor: pcb, typed: &ptyped });
                changed = true;
                media_handled = true;
            } else if inserted("\n") || inserted("\r\n") || inserted("\r") {
                *text = before.clone();
                self.set_cursor_byte(ui, text, pcb);
                if let Some(e) = self.media.items.get(self.media.sel.min(self.media.items.len().saturating_sub(1))).cloned() {
                    let (_, a) = self.media_accept(ui, text, &MediaTyped { vault, home: &home, start: pstart, cursor: pcb, typed: &ptyped }, &e);
                    if a.is_some() {
                        action = a;
                    }
                }
                changed = true;
                media_handled = true;
            } else if k_esc {
                self.media.dismissed = Some(pstart);
                self.media.active = false;
                media_handled = true;
            } else if (k_down || k_up) && *text == before {
                let n = self.media.items.len();
                if n > 0 {
                    self.media.sel = if k_down { (self.media.sel + 1) % n } else { (self.media.sel + n - 1) % n };
                }
                self.set_cursor_byte(ui, text, pcb);
                media_handled = true;
                ui.ctx().request_repaint();
            }
            // keep the text box focused while the picker is in use (unless the person clicked away)
            if self.media.active && !resp.has_focus() && !ui.input(|i| i.pointer.any_pressed()) {
                ui.ctx().memory_mut(|m| m.request_focus(self.id));
                ui.ctx().request_repaint();
            }
        }

        // --- [! file picker popup
        self.media.shown = false;
        let cur_byte = out.cursor_range.filter(|r| r.is_empty()).map(|r| out.byte_of(text, r.primary.index.0));
        let keep = (media_handled || armed) && self.media.active;
        if std::env::var_os("SHALE_DEBUG").is_some() {
            if let Some(cb) = cur_byte {
                if crate::media::media_query(text, cb).is_some() && !resp.has_focus() && !keep {
                    eprintln!("picker hidden because the text box has no focus: focused={:?} me={:?} t={:.2}", ui.ctx().memory(|m| m.focused()), self.id, ui.input(|i| i.time));
                }
            }
        }
        let mq = if (resp.has_focus() || keep) && typing && !self.links_only { cur_byte.or(self.media.cursor).and_then(|cb| crate::media::media_query(text, cb).map(|q| (cb, q))) } else { None };
        match mq {
            Some((cb, (start, typed))) if self.media.dismissed != Some(start) => {
                let (dir, partial, _) = crate::media::split_typed(&typed, &vault.root, &home);
                let key = (dir.clone(), partial.clone());
                if self.media.key.as_ref() != Some(&key) {
                    self.media.items = crate::media::list_matches(&dir, &partial);
                    self.media.key = Some(key);
                    self.media.sel = 0;
                    self.media.error = None;
                }
                self.media.active = true;
                self.media.shown = true;
                self.media.start = Some(start);
                self.media.cursor = Some(cb);
                let shown_dir = if typed.starts_with("~") {
                    format!("~/{}", dir.strip_prefix(&home).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
                } else {
                    format!("vault/{}", dir.strip_prefix(&vault.root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
                };
                let pos = out.below(markdown::byte_to_char(text, cb));
                let (clicked, close, answer) = self.picker_popup(ui, pos, &shown_dir, typed.is_empty());
                if let Some(answer) = answer {
                    match (answer, self.media.asking.clone()) {
                        (Some(how), Some(src)) => {
                            let (c, a) = self.media_finish(ui, text, &MediaTyped { vault, home: &home, start, cursor: cb, typed: &typed }, &src, how);
                            changed |= c;
                            if a.is_some() {
                                action = a;
                            }
                        }
                        _ => self.media.asking = None,
                    }
                    ui.ctx().memory_mut(|m| m.request_focus(self.id));
                } else if close {
                    self.media.dismissed = Some(start);
                    self.media.active = false;
                    self.media.shown = false;
                    ui.ctx().memory_mut(|m| m.request_focus(self.id));
                    ui.ctx().request_repaint();
                } else if let Some(e) = clicked {
                    let (c, a) = self.media_accept(ui, text, &MediaTyped { vault, home: &home, start, cursor: cb, typed: &typed }, &e);
                    changed |= c;
                    if a.is_some() {
                        action = a;
                    }
                    ui.ctx().memory_mut(|m| m.request_focus(self.id));
                }
            }
            Some(_) => self.media.active = false,
            None => {
                self.media.active = false;
                self.media.key = None;
                self.media.cursor = None;
                // forget a dismissal only once that `[!` is gone from the text, so a brief loss of
                // focus or a cursor jump doesn't bring the closed picker back
                if let Some(d) = self.media.dismissed {
                    if !text.get(d..).map(|t| t.starts_with("[!")).unwrap_or(false) {
                        self.media.dismissed = None;
                    }
                }
            }
        }
        // --- #tag list (EDIT-120)
        changed |= self.tags.after_in(ui, self.id, text, &crate::tag_assist::Tags(vault), out, typing);
        let (listed, notice) = self.note_lists(ui, text, out, typing);
        changed |= listed;
        if let Some(asked) = self.asked(notice) {
            action = Some(asked);
        }
        // While a suggestion popup is open, switch the desktop input method (IBus, Fcitx, dead
        // keys) off for this window: otherwise it may keep Esc and the arrow keys for itself and
        // hand Tab / Enter over as typed text.
        if self.is_open() {
            ui.ctx().output_mut(|o| o.ime = None);
        }
        if !self.media.active {
            self.media.asking = None;
            self.media.how = None;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) && self.media.shown {
            // an Esc that arrived after the popup was drawn this frame: close on the next frame
            ui.ctx().request_repaint();
        }
        (changed, action)
    }

    /// Give the helpers the settings of the window, as the note editor and every other text box with them has it
    /// ([`crate::editor::NoteEditor::apply_settings`], the capture window, the palette's questions): the numbered headings, the
    /// files from outside the vault, the address books and, unless the box only takes text, the Paperless server.
    pub fn apply_settings(&mut self, cfg: &crate::config::Config, vault_settings: &crate::vault_state::VaultSettings) {
        self.people_dir = vault_settings.new_contact_folder();
        self.books = vault_settings.book_folders();
        self.book_names = vault_settings.book_names();
        self.numbered_headings = cfg.numbered_headings;
        self.outside = cfg.outside_files;
        if !self.links_only {
            self.set_paperless(&vault_settings.paperless);
        }
    }

    /// The query at the cursor. A `|` begins the alias of a note link, so the notes' list has no query with one; the list of a
    /// link source and that of Paperless take it as part of the name, `\|` of a table row too (EXT-522).
    fn typed_query(&self, text: &str, cursor_char: usize) -> Option<(usize, String)> {
        let (start, q) = open_query(text, cursor_char)?;
        if !q.contains('|') {
            return Some((start, q));
        }
        let q = if markdown::in_table_row(text, start) { q.replace("\\|", "|") } else { q };
        let owned = self.dms.context(&q).is_some() || (!self.links_only && crate::link_prefix::context(&q).is_some());
        owned.then_some((start, q))
    }

    /// Is the pointer pressed on the open list of `[[` suggestions, or on that of a link source?
    fn pressed_on_list(&self, ui: &Ui) -> bool {
        let pressed_on = |name: &str| ui.input(|i| i.pointer.interact_pos()).zip(ui.ctx().memory(|m| m.area_rect(self.id.with(name)))).is_some_and(|(p, r)| r.contains(p));
        (self.ac_active && pressed_on("ac")) || (self.dms.open && pressed_on("dms")) || (self.ext.open && pressed_on("ext"))
    }

    /// The keys of the open `[[x ` list of an add-on (EXT-024): the arrows move, Enter and Tab pick, Esc closes it for this `[[`.
    fn take_ext_keys(&mut self, ui: &mut Ui) {
        self.ext_pick = None;
        if !self.ext.open {
            return;
        }
        let n = self.ext.rows().count();
        let (switch, size, location) = (crate::keys::link_switch(ui.ctx()), crate::keys::link_size(ui.ctx()), crate::keys::link_location(ui.ctx()));
        let (down, up) = ui.input_mut(|i| {
            // (a key that the list has no use for is left to whoever else has it)
            if self.ext.downloadable() && switch.take(i) {
                self.ext.flip();
            }
            if self.ext.downloading() && size.take(i) {
                self.ext.next_size();
            }
            if self.ext.downloading() && location.take(i) {
                self.ext.other_location();
            }
            let takes = self.ext.takes_keys();
            (takes && down_key(i), takes && up_key(i))
        });
        // (outside the lock of the input: a step near the end asks the source for more, which wakes the window)
        if down {
            self.ext.step(true);
        }
        if up {
            self.ext.step(false);
        }
        ui.input_mut(|i| {
            if n > 0 && (i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab)) {
                self.ext_pick = self.ext.rows().nth(self.ext.sel.min(n - 1)).map(|r| r.link.clone());
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                self.ext.open = false;
                self.ac_dismissed = self.ext.start;
            }
        });
    }

    /// The keys of the open list of tags, citations, callout types, the `!` menu and, in a template note, the placeholders and keys:
    /// each takes its keys before the text box sees them.
    fn take_list_keys(&mut self, ui: &mut Ui, text: &str) {
        self.take_tick_keys(ui, text);
        self.take_ext_keys(ui);
        self.tags.take_keys(ui, self.id.with("tags"));
        self.cites.take_keys(ui, self.id.with("cites"));
        self.callouts.take_keys(ui, self.id.with("callout-types"));
        self.bang.take_keys(ui, self.id.with("bang-menu"));
        self.template.take_keys(ui, self.id.with("template-lists"));
        self.front.take_keys(ui, self.id.with("front-lists"));
    }

    /// The lists of a note that a box which only takes text (`links_only`) does not have: the citation keys after `@` (EDIT-124),
    /// the callout types after `[!` (EDIT-169), the `!` menu (EDIT-170) and, in a template note, the `{{` list and the keys of its
    /// `template:` block (EDIT-295 to EDIT-297). Whether the text changed, and whether the notice of the
    /// citations, which opens the settings, was clicked.
    fn note_lists(&mut self, ui: &mut Ui, text: &mut String, out: &crate::editor::BoxOut, typing: bool) -> (bool, bool) {
        if self.links_only {
            return (false, false);
        }
        let mut changed = self.cites.after_in(ui, self.id, text, &crate::cite_assist::Cites(&self.thesis), out, typing);
        if self.callouts.after_in(ui, self.id, text, &crate::insert_assist::CalloutTypes, out, typing) {
            // an attendee list picked here gets its first line at once (EDIT-474)
            self.start_box(ui, text);
            changed = true;
        }
        changed |= self.bang.after_in(ui, self.id, text, &crate::insert_assist::Bang, out, typing);
        self.asked_group = self.bang.took.take().is_some_and(|label| label == crate::insert_assist::GROUP_ACTION);
        changed |= self.template.after_in(ui, self.id, text, out, typing);
        changed |= self.front.after_in(ui, self.id, text, out, typing);
        (changed, self.cites.notice_clicked)
    }

    /// Follow the vault's Paperless settings (DMS-030): without a server the `[[d ` list never opens and nothing is asked.
    pub fn set_paperless(&mut self, s: &crate::dms::settings::PaperlessVault) {
        self.dms.configure(s);
    }

    /// A Paperless search is running on its worker (a settling test waits for it).
    #[cfg(test)]
    pub(crate) fn dms_busy(&self) -> bool {
        self.dms.busy()
    }

    /// The `[[d ` list: ask (debounced, on a worker), draw, and write the link of a pick (DMS-032 to DMS-037).
    fn paperless_list(&mut self, ui: &mut Ui, text: &mut String, out: &crate::editor::BoxOut, cursor: Option<usize>, qstart_byte: usize, typed: &str) -> (bool, Option<EditorAction>) {
        self.ac_active = false;
        self.dms.poll(Some(typed), std::time::Instant::now(), ui.ctx());
        self.dms.open = true;
        let picked = match self.dms_pick.take() {
            Some(p) => Some(p),
            None => {
                let c = cursor.unwrap_or(0);
                let pos = out.below(c);
                let (clicked, _) = self.dms.popup(ui, self.id.with("dms"), pos, None);
                if clicked.is_some() {
                    ui.ctx().memory_mut(|m| m.request_focus(self.id));
                }
                clicked
            }
        };
        let Some(row) = picked.and_then(|i| self.dms.rows.get(i).cloned()) else { return (false, None) };
        let cur_byte = markdown::char_to_byte(text, cursor.unwrap_or(0));
        // the `]]` a typed `[[` may have closed already goes with the query
        let end = if text[cur_byte..].starts_with("]]") { cur_byte + 2 } else { cur_byte };
        let link = crate::dms::completion::pick_text(&row, self.dms.base());
        let start = qstart_byte - 2;
        let link = markdown::fit_to_row(text, start, &link).into_owned();
        text.replace_range(start..end, &link);
        self.set_cursor_byte(ui, text, start + link.len());
        self.dms.open = false;
        ui.ctx().request_repaint();
        // the app decides link or download from the note and the vault's setting (DMS-039); the link as written above is the placeholder (DMS-069)
        (true, Some(EditorAction::PaperlessPick { id: row.id, title: row.title.clone(), link, flip: std::mem::take(&mut self.dms.flip) }))
    }

    /// The `[[x ` list of an add-on, when the query is one (EXT-024): the list is drawn and a pick writes its link (`changed` and `action` say so), and the query is none of the notes' list
    /// any more (it comes back as none); any other query comes back as it was, and an open list of an add-on is closed.
    fn external_step(
        &mut self,
        ui: &mut Ui,
        (text, vault): (&mut String, &Vault),
        out: &crate::editor::BoxOut,
        cursor: Option<usize>,
        query: Option<(usize, String)>,
        (changed, action): (&mut bool, &mut Option<EditorAction>),
    ) -> Option<(usize, String)> {
        let found = query.as_ref().filter(|_| !self.links_only).and_then(|(qs, q)| crate::link_prefix::context(q).map(|f| (*qs, f)));
        let Some((qstart_byte, found)) = found else {
            self.ext.close();
            return query;
        };
        self.ext.start = Some(qstart_byte);
        // (a source that asks a server has the notes of the whole typed text below its hits, EXT-436)
        let whole = query.as_ref().map(|(_, q)| q.as_str()).unwrap_or_default();
        let names = &mut self.names;
        self.ext.downloads = self.downloads;
        self.ext.update(&found, || if found.source.asks_server() { notes_beginning(vault, names.get(vault), whole) } else { Vec::new() });
        let (c, a) = self.external_list(ui, text, out, cursor, qstart_byte);
        *changed |= c;
        *action = action.take().or(a);
        None
    }

    /// The `[[g ` list of an add-on (EXT-024, FRG-204): the rows of its source, made when the typed text changes, drawn under the cursor, and the link of a pick written in
    /// place of `[[query` and the `]]` after it, as one change of the text. Nothing else in the note is touched (FRG-205).
    fn external_list(&mut self, ui: &mut Ui, text: &mut String, out: &crate::editor::BoxOut, cursor: Option<usize>, qstart_byte: usize) -> (bool, Option<EditorAction>) {
        self.ac_active = false;
        self.ext.open = true;
        // a key picks the row it was on by its link: when the rows were made again meanwhile and that row is gone, nothing is written in this frame
        let keyed = self.ext_pick.take();
        let by_key = keyed.and_then(|link| self.ext.rows().position(|r| r.link == link));
        let mut picked = by_key.and_then(|i| self.ext.pick(i, false));
        if picked.is_none() {
            let c = cursor.unwrap_or(0);
            let pos = out.below(c);
            self.ext.line = Some(out.line(c));
            let drawn = self.ext.popup(ui, self.id.with("ext"), pos, None);
            if drawn.used || drawn.clicked.is_some() {
                ui.ctx().memory_mut(|m| m.request_focus(self.id));
                ui.ctx().request_repaint();
            }
            picked = drawn.clicked.and_then(|c| self.ext.pick(c.row, c.download));
        }
        let Some(picked) = picked else { return (false, None) };
        let cur_byte = markdown::char_to_byte(text, cursor.unwrap_or(0));
        // the `]]` a typed `[[` may have closed already goes with the query
        let end = if text[cur_byte..].starts_with("]]") { cur_byte + 2 } else { cur_byte };
        let start = qstart_byte - 2;
        // (a name may have a bar, which a table row takes escaped, LINK-085)
        let link = markdown::fit_to_row(text, start, &picked.link).into_owned();
        text.replace_range(start..end, &link);
        self.set_cursor_byte(ui, text, start + link.len());
        self.ext.close();
        ui.ctx().request_repaint();
        // (the link as written is the placeholder of a download: NBX-016)
        (true, picked.download.map(|d| EditorAction::LinkDownload(Box::new(crate::link_file::Request { placeholder: link, ..d }))))
    }

    /// The headings for a query with a `#` (LINK-016): `Note#fil` or `#fil` (the text being typed,
    /// `open`, for the open note). Each item is what replaces the query (`Note#Heading`), each
    /// label the heading indented by level with its number. Headings that a link cannot hold
    /// (with `|`, `[` or `]` in their text) are left out.
    fn heading_items(&self, vault: &Vault, q: &str, open: &str) -> Listed {
        let (target, typed) = q.split_once('#').unwrap_or((q, ""));
        let note;
        let text = if target.trim().is_empty() {
            open
        } else {
            note = vault.resolve(target, None).and_then(|rel| vault.notes.get(&rel)).map(|n| n.text.as_str());
            match note {
                Some(t) => t,
                None => return (vec![], vec![], vec![]),
            }
        };
        let typed = typed.trim();
        // after `#^` the blocks with an ID (LINK-009)
        if let Some(part) = typed.strip_prefix('^') {
            let lines: Vec<&str> = text.lines().collect();
            let (mut items, mut labels, mut new) = (Vec::new(), Vec::new(), Vec::new());
            for b in markdown::blocks::find(text) {
                if !part.is_empty() && markdown::fuzzy_score(part, &b.id).is_none() {
                    continue;
                }
                let snippet = lines.get(b.target).map_or(String::new(), |l| markdown::blocks::strip(l).trim().to_string());
                labels.push(format!("^{}  {}", b.id, snippet.chars().take(60).collect::<String>()));
                items.push((format!("{target}#^{}", b.id), true));
                new.push(None);
            }
            // then the blocks without an ID: picking one gives it one
            for c in markdown::blocks::without_id(text) {
                if c.text.rfind("[[") > c.text.rfind("]]") {
                    continue; // the line the link is being typed on
                }
                let id = markdown::blocks::new_id(text, c.line);
                if !part.is_empty() && markdown::fuzzy_score(part, &c.text).is_none() {
                    continue;
                }
                labels.push(format!("＋ ^{id}  {}", c.text.chars().take(60).collect::<String>()));
                items.push((format!("{target}#^{id}"), true));
                new.push(Some(NewBlock { note: (!target.trim().is_empty()).then(|| target.to_string()), line: c.line, text: c.text, id }));
            }
            return (items, labels, new);
        }
        let numbered = markdown::headings_numbered(text, self.numbered_headings);
        let mut items = Vec::new();
        let mut labels = Vec::new();
        for (_, level, title, number) in markdown::heading_numbers(text) {
            let plain = markdown::heading_plain(&title);
            if plain.is_empty() || plain.contains(['|', '[', ']']) || (!typed.is_empty() && markdown::fuzzy_score(typed, &plain).is_none()) {
                continue;
            }
            let number = number.filter(|_| numbered).map(|n| format!("{n} ")).unwrap_or_default();
            labels.push(format!("{}{number}{plain}", "\u{2003}".repeat(level - 1)));
            items.push((format!("{target}#{plain}"), true));
        }
        let new = vec![None; items.len()];
        (items, labels, new)
    }

    /// The `[[` list for query `q`: notes and drawings, headings after a `#`, or people for `[[p `. Made again only
    /// when what it is made from changed (PERF-043): the query, the names of the vault (for the people list the vault
    /// itself: the contacts are read from the notes), and the settings of the people list.
    fn fill_suggestions(&mut self, vault: &Vault, q: &str, open: &str) {
        self.fill_all(vault, q, open);
        if self.links_only {
            let keep: Vec<bool> = self.ac_items.iter().enumerate().map(|(i, (_, exists))| *exists && self.ac_new.get(i).is_none_or(Option::is_none)).collect();
            masked(&mut self.ac_items, &keep);
            masked(&mut self.ac_labels, &keep);
            masked(&mut self.ac_new, &keep);
        }
    }

    fn fill_all(&mut self, vault: &Vault, q: &str, open: &str) {
        if q.contains('#') && !q.starts_with("p ") {
            self.ac_people = false;
            self.ac_made = None;
            (self.ac_items, self.ac_labels, self.ac_new) = self.heading_items(vault, q, open);
            return;
        }
        let people_q = q.strip_prefix("p ").map(|r| r.to_string());
        let embed = self.ac_start.is_some_and(|st| st >= 3 && open.get(..st - 2).is_some_and(|t| t.ends_with('!')));
        let people = people_q.as_ref().map(|_| (vault.generation, self.books.clone(), self.people_dir.clone()));
        let key = Made { stamp: name_match::stamp(vault), q: q.to_string(), embed, people };
        self.ac_people = people_q.is_some();
        if self.ac_made.as_ref() == Some(&key) {
            return;
        }
        let (list, labels) = match people_q {
            Some(pq) => {
                let (list, labels, _) = self.people_list(vault, &pq, &Default::default());
                (list, labels)
            }
            None => self.notes_list(vault, q, embed),
        };
        self.ac_items = list;
        self.ac_new.clear();
        self.ac_labels = labels;
        self.ac_made = Some(key);
    }

    /// The `[[p ` list: the people of the address books whose names the text finds, then the row that makes a contact. The people
    /// of the notes `present` are left out (EDIT-475); true with the lists when that left none of the found ones.
    fn people_list(&mut self, vault: &Vault, pq: &str, present: &std::collections::HashSet<std::path::PathBuf>) -> (Vec<(String, bool)>, Vec<String>, bool) {
        let mut labels: Vec<String> = Vec::new();
        let mut list: Vec<(String, bool)> = Vec::new();
        let prefixes: Vec<String> = self.books.iter().map(|b| b.trim().trim_matches('/').to_lowercase()).filter(|b| !b.is_empty()).map(|b| format!("{b}/")).collect();
        let needle = Needle::new(pq);
        let mut items: Vec<(i32, String, std::path::PathBuf)> = self
            .names
            .get(vault)
            .files
            .iter()
            .filter(|f| {
                vault.file(&f.rel).is_some_and(|e| e.kind == crate::vault::FileKind::Note) && !crate::people::groups::is_second_copy(vault, &f.rel) && {
                    let rel = crate::vault::rel_to_string(&f.rel).to_lowercase();
                    prefixes.iter().any(|p| rel.starts_with(p))
                }
            })
            .filter_map(|f| needle.score(&f.shown_key).map(|s| (s, f.shown.clone(), f.rel.clone())))
            .collect();
        items.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let qt = pq.trim();
        let found = !items.is_empty();
        let known = items.iter().any(|(_, name, rel)| present.contains(rel) && crate::vault::name_key(name) == crate::vault::name_key(qt));
        items.retain(|(_, _, rel)| !present.contains(rel));
        let all_in = found && items.is_empty();
        // that the other record of a contact exists (ZAM-066): after the name, in the list only
        let views = crate::contacts::contact_view::of_vault(vault);
        let mut suffixes: Vec<String> = Vec::new();
        for (_, name, rel) in items.into_iter().take(8) {
            let link = crate::import::people::link_to(vault, &rel);
            list.push((link.trim_start_matches("[[").trim_end_matches("]]").to_string(), true));
            labels.push(name);
            suffixes.push(views.suffix(&rel));
        }
        if !qt.is_empty() && !known && !labels.iter().any(|n| crate::vault::name_key(n) == crate::vault::name_key(qt)) {
            list.push((markdown::link_safe_name(qt), false));
            labels.push(format!("＋ New contact “{}” in {}", markdown::link_safe_name(qt), self.people_dir.trim().trim_matches('/')));
        }
        for (label, suffix) in labels.iter_mut().zip(suffixes) {
            label.push_str(&suffix);
        }
        (list, labels, all_in)
    }

    /// The `[[` list of notes and files for `q`, then the row that creates the note typed.
    fn notes_list(&mut self, vault: &Vault, q: &str, embed: bool) -> (Vec<(String, bool)>, Vec<String>) {
        let names = self.names.get(vault);
        let items = note_items_in(vault, names, q, embed, &|_| true);
        let mut labels: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
        let mut list: Vec<(String, bool)> = items.into_iter().map(|i| (i.1, true)).collect();
        let qt = q.trim();
        let key = crate::vault::name_key(qt);
        if !qt.is_empty() && !list.iter().any(|(n, _)| crate::vault::name_key(n) == key) && !names.has_alias(&key) && !names.has_title(&key) {
            list.push((qt.to_string(), false));
            labels.push(format!("＋ Create “{qt}”"));
        }
        (list, labels)
    }

    /// Draw the `[[` list at `pos`; returns the entry clicked.
    fn suggestion_popup(&self, ui: &Ui, pos: egui::Pos2) -> Option<usize> {
        let mut clicked = None;
        egui::Area::new(self.id.with("ac")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(260.0);
                if self.ac_people {
                    ui.label(egui::RichText::new(format!("People in “{}”", self.books.iter().map(|b| b.trim().trim_matches('/')).filter(|b| !b.is_empty()).collect::<Vec<_>>().join(", "))).color(theme::palette().muted));
                }
                for (i, (_, exists)) in self.ac_items.iter().enumerate() {
                    let text = self.ac_labels.get(i).cloned().unwrap_or_default();
                    let label = if *exists { egui::RichText::new(text).color(theme::palette().text) } else { egui::RichText::new(text).color(theme::palette().link_missing) };
                    if ui.selectable_label(i == self.ac_sel, label).clicked() {
                        clicked = Some(i);
                    }
                }
                ui.label(egui::RichText::new("↑↓ or Ctrl+J/K to move · Enter or click to pick · Esc to close").color(theme::palette().faint));
            });
        });
        clicked
    }

    /// What the footer of the `[!` picker says about files from outside the vault (MEDIA-019): what
    /// a pick does with them now, and the key that changes it for this pick.
    fn outside_hint(&self, ctx: &egui::Context) -> String {
        let (now, other) = match self.media.how.or(self.outside.choice()) {
            Some(Choice::Copy) => ("Files from outside the vault are copied to the media folder", "link them instead"),
            Some(Choice::Link) => ("Pictures, PDFs, sound and video from outside the vault are linked where they are, other files are copied", "copy them instead"),
            None => ("Files from outside the vault: you are asked to copy or link them", "link them"),
        };
        match crate::keys::link_switch(ctx).hint() {
            Some(key) => format!("{now} · {key}: {other}"),
            None => now.to_string(),
        }
    }

    /// Draw the `[!` picker at `pos`; returns (entry clicked, close clicked, the answer to the
    /// question about the file picked: `Some(Some(how))` or `Some(None)` for Cancel).
    fn picker_popup(&self, ui: &Ui, pos: egui::Pos2, shown_dir: &str, nothing_typed: bool) -> (Option<crate::media::Entry>, bool, Option<Option<Choice>>) {
        let mut clicked: Option<crate::media::Entry> = None;
        let mut close = false;
        let mut answer = None;
        egui::Area::new(self.id.with("media")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(320.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Insert file from {shown_dir}")).color(theme::palette().muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("Close (Esc)").clicked() {
                            close = true;
                        }
                    });
                });
                if let Some(src) = &self.media.asking {
                    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(egui::RichText::new(format!("“{name}” is outside the vault.")).color(theme::palette().text));
                    ui.horizontal(|ui| {
                        if ui.button(egui::RichText::new("Copy into the vault").strong()).on_hover_text("C or Enter").clicked() {
                            answer = Some(Some(Choice::Copy));
                        }
                        if ui.button("Link where it is").on_hover_text("L").clicked() {
                            answer = Some(Some(Choice::Link));
                        }
                        if ui.button("Cancel").on_hover_text("Esc").clicked() {
                            answer = Some(None);
                        }
                    });
                    ui.label(egui::RichText::new("C copy · L link · Esc cancel").color(theme::palette().faint));
                    return;
                }
                if nothing_typed {
                    ui.label(egui::RichText::new("Type / for the vault or ~/ for your home folder").color(theme::palette().faint));
                }
                if self.media.items.is_empty() {
                    ui.label(egui::RichText::new("Nothing matches here").color(theme::palette().faint));
                }
                let total = self.media.items.len();
                let first = self.media.sel.saturating_sub(9).min(total.saturating_sub(12));
                for (i, e) in self.media.items.iter().enumerate().skip(first).take(12) {
                    let label = if e.is_dir {
                        egui::RichText::new(format!("▸ {}/", e.name)).color(theme::palette().text)
                    } else if crate::media::is_image(Path::new(&e.name)) {
                        egui::RichText::new(format!("▣ {}", e.name)).color(theme::palette().link)
                    } else {
                        egui::RichText::new(format!("  {}", e.name)).color(theme::palette().text)
                    };
                    if ui.selectable_label(i == self.media.sel, label).clicked() {
                        clicked = Some(e.clone());
                    }
                }
                if total > 12 {
                    ui.label(egui::RichText::new(format!("{total} matches")).color(theme::palette().faint));
                }
                if let Some(err) = &self.media.error {
                    ui.colored_label(theme::palette().link_missing, err);
                }
                ui.label(egui::RichText::new("Tab completes the path · ↑↓ or Ctrl+J/K choose · Enter picks · Esc closes").color(theme::palette().faint));
                ui.label(egui::RichText::new(self.outside_hint(ui.ctx())).color(theme::palette().faint));
            });
        });
        (clicked, close, answer)
    }

    /// Tab in the `[!` picker: only ever completes the path, never finishes the link.
    /// 1) extend to the longest common part / unique match (like zsh);
    /// 2) otherwise put the highlighted entry into the path (folders get a `/`).
    fn media_tab(&mut self, ui: &Ui, text: &mut String, m: &MediaTyped) -> bool {
        let MediaTyped { vault, home, start, cursor, typed } = *m;
        let n = self.media.items.len();
        let (_, _, typed_dir) = crate::media::split_typed(typed, &vault.root, home);
        let completed = crate::media::tab_complete(typed, &vault.root, home).or_else(|| {
            let e = self.media.items.get(self.media.sel.min(n.saturating_sub(1)))?;
            let full = format!("{typed_dir}{}{}", e.name, if e.is_dir { "/" } else { "" });
            (full != typed).then_some(full)
        });
        match completed {
            Some(done) => {
                text.replace_range(start + 2..cursor, &done);
                self.set_cursor_byte(ui, text, start + 2 + done.len());
                self.media.sel = 0;
                self.media.key = None;
                true
            }
            None => false,
        }
    }

    /// Pick an entry in the `[!` picker: folders open, files are brought into the vault or linked
    /// where they are (MEDIA-019): by what Alt+Shift+L or the setting says, or after asking.
    fn media_accept(&mut self, ui: &Ui, text: &mut String, m: &MediaTyped, e: &crate::media::Entry) -> (bool, Option<EditorAction>) {
        let MediaTyped { vault, home, start, cursor, typed } = *m;
        let (dir, _partial, typed_dir) = crate::media::split_typed(typed, &vault.root, home);
        if e.is_dir {
            let done = format!("{typed_dir}{}/", e.name);
            text.replace_range(start + 2..cursor, &done);
            self.set_cursor_byte(ui, text, start + 2 + done.len());
            return (true, None);
        }
        let src = dir.join(&e.name);
        match self.media.how.or(self.outside.choice()) {
            Some(how) => self.media_finish(ui, text, m, &src, how),
            None if crate::media::intake::asks(&vault.root, std::slice::from_ref(&src)) => {
                self.media.asking = Some(src);
                (false, None)
            }
            None => self.media_finish(ui, text, m, &src, Choice::Copy),
        }
    }

    /// Bring the picked file `src` into the vault as `how` says and put its link in the text.
    fn media_finish(&mut self, ui: &Ui, text: &mut String, m: &MediaTyped, src: &Path, how: Choice) -> (bool, Option<EditorAction>) {
        let MediaTyped { vault, start, cursor, .. } = *m;
        // a copy writes into the vault: with the lock busy nothing is copied and the text stays as it is (SYNC-147)
        let mut tree = None;
        // a file that is not media is copied even where media are linked, so the lock is taken for that too
        if crate::media::intake::copies(how, src) && !crate::media::take_tree(&mut tree, &vault.root) {
            self.media.asking = None;
            self.media.error = Some(crate::i18n::tr("paste-tree-busy"));
            return (false, None);
        }
        match crate::media::intake::bring(tree.as_ref(), &vault.root, vault.libraries(), src, how, crate::media::local_date()) {
            Ok(taken) => {
                let link = taken.link();
                // `[[!…` written as the start marker: replace the extra `[` too
                let begin = if start > 0 && text[..start].ends_with('[') { start - 1 } else { start };
                // swallow closing brackets right after the path (`]` or `]]`)
                let rest = &text[cursor..];
                let end = cursor
                    + if rest.starts_with("]]") {
                        2
                    } else if rest.starts_with(']') {
                        1
                    } else {
                        0
                    };
                let link = markdown::fit_to_row(text, begin, &link).into_owned();
                text.replace_range(begin..end, &link);
                self.set_cursor_byte(ui, text, begin + link.len());
                self.media.active = false;
                self.media.key = None;
                self.media.asking = None;
                (true, (!matches!(taken, crate::media::intake::Taken::Linked { .. })).then_some(EditorAction::FilesChanged))
            }
            Err(err) => {
                self.media.asking = None;
                self.media.error = Some(format!("Could not add the file: {err}"));
                (false, None)
            }
        }
    }
}

/// A candidate of the `[[` list: (group, score, name to sort by, label, link text, the file).
type Item<'a> = (u8, i32, String, String, String, Option<&'a crate::vault::FileEntry>);

/// The most entries the `[[` list of notes shows.
const MAX_NOTES: usize = 8;

/// The `[[` list for the query `q` (`embed`: after `![[`), as the editor shows it: every file of the vault, matched
/// fuzzily on its name; after `[[` notes and drawings rank before other files (EDIT-001, EDIT-201). Each entry is
/// (what the list shows, the text between the brackets that a pick writes), the best match first, aliases as
/// `Alias → Note` written `Note|Alias` (LINK-020). `keep` is asked for the link text of each entry in that order and drops
/// the ones it refuses **before** the list is cut to eight, so the list is full when enough pass. The chat box asks the same
/// list with its own `keep` (CHAT-540); the editor keeps all.
pub(crate) fn note_items(vault: &Vault, q: &str, embed: bool, keep: &dyn Fn(&str) -> bool) -> Vec<(String, String)> {
    note_items_in(vault, &Names::of(vault), q, embed, keep)
}

/// [`note_items`] over names that were collected already (PERF-043): the editor keeps them while the names of the vault stay.
pub(crate) fn note_items_in(vault: &Vault, names: &Names, q: &str, embed: bool, keep: &dyn Fn(&str) -> bool) -> Vec<(String, String)> {
    let needle = Needle::new(q);
    // (group, score, name to sort by, label, link text, the file)
    let mut items: Vec<Item<'_>> = names
        .files
        .iter()
        .filter_map(|n| {
            let (s, f) = (needle.score(&n.link_key)?, vault.file(&n.rel)?);
            Some((link_list::group(f, embed), s, f.link_name.clone(), f.link_name.clone(), link_list::link_text(vault, f), Some(f)))
        })
        .collect();
    // the aliases of the notes (LINK-020): `Alias → Note`, written `[[Note|Alias]]`
    // the title lines and `title:` properties (VAULT-052) are named the same way
    for t in names.aliases.iter().chain(&names.titles) {
        let (alias, rel) = (t.text.as_str(), t.rel.as_path());
        if let (Some(s), Some(f)) = (needle.score(&t.key), vault.file(rel)) {
            let note = if vault.resolve(&f.link_name, None).as_deref() == Some(rel) { f.link_name.clone() } else { markdown::strip_md_ext(&crate::vault::rel_to_string(rel)).to_string() };
            items.push((0, s, alias.to_string(), format!("{alias} → {}", f.link_name), format!("{note}|{alias}"), None));
        }
    }
    items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    items.dedup_by(|a, b| a.4 == b.4);
    let items: Vec<_> = items.into_iter().filter(|i| keep(&i.4)).take(MAX_NOTES).collect();
    let clash = |f: &crate::vault::FileEntry| items.iter().filter(|i| i.5.is_some_and(|g| crate::vault::name_key(&g.link_name) == crate::vault::name_key(&f.link_name))).count() > 1;
    items.iter().map(|i| (i.5.map_or_else(|| i.3.clone(), |f| link_list::label(f, &i.3, clash(f))), i.4.clone())).collect()
}

/// The most notes below the hits of a source that asks a server.
const MAX_NOTES_BELOW: usize = 3;

/// Up to three notes whose name, title or alias begins with `typed` (EXT-436), by name, each with the note link a pick writes (EDIT-001).
/// From the names in memory: no file is read.
fn notes_beginning(vault: &Vault, names: &Names, typed: &str) -> Vec<crate::link_prefix::Row> {
    let key = crate::vault::name_key(typed);
    if key.is_empty() {
        return Vec::new();
    }
    let files = names.files.iter().filter(|n| n.link_key.starts_with(&key)).filter_map(|n| {
        let f = vault.file(&n.rel).filter(|f| f.kind.is_note_or_drawing())?;
        Some((f.link_name.clone(), link_list::link_text(vault, f)))
    });
    let titled = names.aliases.iter().chain(&names.titles).filter(|t| t.key.starts_with(&key)).filter_map(|t| {
        let f = vault.file(&t.rel)?;
        let note = if vault.resolve(&f.link_name, None).as_deref() == Some(t.rel.as_path()) { f.link_name.clone() } else { markdown::strip_md_ext(&crate::vault::rel_to_string(&t.rel)).to_string() };
        Some((format!("{} → {}", t.text, f.link_name), format!("{note}|{}", t.text)))
    });
    let mut found: Vec<(String, String)> = files.chain(titled).collect();
    found.sort_by_cached_key(|(label, link)| (crate::vault::name_key(label), link.clone()));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().take(MAX_NOTES_BELOW).map(|(label, link)| crate::link_prefix::Row { label, detail: String::new(), link: format!("[[{link}]]"), download: None }).collect()
}

/// ↓ or Ctrl+J in an open list: take the key, say whether it was pressed (EDIT-001, EDIT-002).
pub(crate) fn down_key(i: &mut egui::InputState) -> bool {
    i.consume_key(Modifiers::NONE, Key::ArrowDown) || i.consume_key(Modifiers::CTRL, Key::J)
}

/// ↑ or Ctrl+K in an open list.
pub(crate) fn up_key(i: &mut egui::InputState) -> bool {
    i.consume_key(Modifiers::NONE, Key::ArrowUp) || i.consume_key(Modifiers::CTRL, Key::K)
}

/// If the cursor sits right after an unfinished `[[query`, returns (byte where the query starts, query).
pub fn link_query(text: &str, cursor_char: usize) -> Option<(usize, String)> {
    open_query(text, cursor_char).filter(|(_, q)| !q.contains('|'))
}

/// [`link_query`] with the bars of the typed text.
fn open_query(text: &str, cursor_char: usize) -> Option<(usize, String)> {
    let cb = markdown::char_to_byte(text, cursor_char);
    let line_start = text[..cb].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let before = &text[line_start..cb];
    let open = before.rfind("[[")?;
    let q = &before[open + 2..];
    // `[[!…` is the file picker, not a note link
    if q.starts_with('!') || q.contains("]]") || q.contains('[') || q.chars().count() > 80 {
        return None;
    }
    Some((line_start + open + 2, q.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: NET-014
    #[test]
    fn net_014_typing_a_name_in_the_other_normal_form_finds_the_note_and_offers_no_duplicate() {
        let dir = test_dir::TestDir::new("test-nfc-assist");
        std::fs::write(dir.join("Cafe\u{301}.md"), "").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let mut assist = LinkAssist::new(egui::Id::unique("nfc"));
        assist.fill_suggestions(&vault, "Caf\u{e9}", "");
        assert_eq!(assist.ac_items, [("Cafe\u{301}".to_string(), true)], "the note is listed under the name on disk, and no “Create” entry for the same name");
        assist.fill_suggestions(&vault, "Caf\u{e9}s", "");
        assert_eq!(assist.ac_items, [("Caf\u{e9}s".to_string(), false)], "another name is still offered for creation");
    }

    // spec: LINK-021
    #[test]
    fn link_021_the_completion_offers_aliases_as_alias_arrow_note_and_inserts_note_pipe_alias() {
        let dir = test_dir::TestDir::new("test-alias-assist");
        std::fs::write(dir.join("Plan.md"), "---\naliases: [Roadmap]\n---\n").unwrap();
        std::fs::create_dir_all(dir.join("A")).unwrap();
        std::fs::write(dir.join("A/Dup.md"), "---\nalias: Roadmap two\n---\n").unwrap();
        std::fs::write(dir.join("Dup.md"), "").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let mut assist = LinkAssist::new(egui::Id::unique("alias"));
        assist.fill_suggestions(&vault, "Roadm", "");
        assert_eq!(assist.ac_labels, ["Roadmap → Plan", "Roadmap two → Dup", "＋ Create “Roadm”"]);
        assert_eq!(assist.ac_items[0], ("Plan|Roadmap".to_string(), true));
        assert_eq!(assist.ac_items[1], ("A/Dup|Roadmap two".to_string(), true), "the path when the name alone finds another file");
        assist.fill_suggestions(&vault, "Roadmap", "");
        assert!(assist.ac_items.iter().all(|(_, exists)| *exists), "no “Create” for a name an alias has: {:?}", assist.ac_items);
        assist.fill_suggestions(&vault, "Plan", "");
        assert_eq!(assist.ac_items[0], ("Plan".to_string(), true), "the note itself comes first");
    }

    // spec: LINK-085, LINK-021
    #[test]
    fn link_085_an_alias_picked_in_a_table_row_is_written_with_an_escaped_bar() {
        let dir = test_dir::TestDir::new("test-alias-row");
        std::fs::write(dir.join("Plan.md"), "---\naliases: [Roadmap]\n---\n").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let mut ed = crate::editor::NoteEditor::new(egui::Id::unique("alias-row"));
        ed.request_focus = true;
        let ctx = egui::Context::default();
        let mut text = String::new();
        let (mut time, mut undo) = (0.0, crate::undo::Histories::default());
        let mut frame = |ed: &mut crate::editor::NoteEditor, text: &mut String, events: Vec<egui::Event>| {
            time += 0.1;
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))), time: Some(time), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ed.show(ui, text, &vault, crate::editor::Note { rel: Path::new("Top.md"), undo: &mut undo }, &crate::fonts::EditorFonts::uniform(15.0), false);
                });
            });
            out.textures_delta.clear();
        };
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(&mut ed, &mut text, vec![]);
        frame(&mut ed, &mut text, vec![egui::Event::Text("| a |\n|---|\n| [[Roadm".into())]);
        frame(&mut ed, &mut text, vec![]);
        frame(&mut ed, &mut text, vec![key(egui::Key::Enter)]);
        assert_eq!(text, "| a |\n|---|\n| [[Plan\\|Roadmap]]");
    }

    // spec: VAULT-052, LINK-021
    #[test]
    fn vault_052_the_completion_offers_title_lines_and_title_properties_and_writes_note_pipe_title() {
        let dir = test_dir::TestDir::new("test-title-assist");
        std::fs::write(dir.join("261117_Roadmap.md"), "x\n").unwrap();
        std::fs::write(dir.join("TICKET-4711.md"), "---\ntitle: Printer is on fire\naliases: [Burning]\n---\n").unwrap();
        std::fs::create_dir_all(dir.join("A")).unwrap();
        std::fs::write(dir.join("A/TICKET-1.md"), "---\ntitle: Printer again\n---\n").unwrap();
        std::fs::write(dir.join("TICKET-1.md"), "").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let mut assist = LinkAssist::new(egui::Id::unique("title"));
        // the title line of a name with a date prefix
        assist.fill_suggestions(&vault, "Roadm", "");
        assert_eq!(assist.ac_labels[..2], ["Roadmap → 261117_Roadmap", "261117_Roadmap"], "the title matches from its start, the name does not");
        assert_eq!(assist.ac_items[..2], [("261117_Roadmap|Roadmap".to_string(), true), ("261117_Roadmap".to_string(), true)]);
        // the `title:` property
        assist.fill_suggestions(&vault, "Printer is", "");
        assert_eq!(assist.ac_labels, ["Printer is on fire → TICKET-4711", "＋ Create “Printer is”"]);
        assert_eq!(assist.ac_items[0], ("TICKET-4711|Printer is on fire".to_string(), true));
        // the path when the name alone would find another file
        assist.fill_suggestions(&vault, "Printer ag", "");
        assert_eq!(assist.ac_items[0], ("A/TICKET-1|Printer again".to_string(), true));
        // an alias still works, and no “Create” for a whole title
        assist.fill_suggestions(&vault, "Burning", "");
        assert_eq!(assist.ac_items[0], ("TICKET-4711|Burning".to_string(), true));
        assist.fill_suggestions(&vault, "Printer is on fire", "");
        assert!(assist.ac_items.iter().all(|(_, exists)| *exists), "{:?}", assist.ac_items);
        // a bare `[[Title]]` does not resolve by title: links stay portable
        assert_eq!(vault.resolve("Printer is on fire", None), None);
        assert_eq!(vault.resolve("Roadmap", None), None);
    }

    fn files_vault(tag: &str) -> (test_dir::TestDir, Vault) {
        let dir = test_dir::TestDir::new(tag);
        let media = Path::new("z_media").join("2026").join("12");
        std::fs::create_dir_all(dir.join(&media)).unwrap();
        std::fs::write(dir.join(media.join("261202_Post-quantum readiness - status report.pdf")), "").unwrap();
        std::fs::write(dir.join(media.join("Postcard.png")), "").unwrap();
        std::fs::write(dir.join("Post office.md"), "").unwrap();
        let vault = Vault::open(&dir).unwrap();
        (dir, vault)
    }

    // spec: EDIT-001
    #[test]
    fn edit_001_an_embed_lists_a_pdf_and_a_picture_without_a_dot_in_the_query() {
        let (_dir, vault) = files_vault("test-embed-files");
        let mut assist = LinkAssist::new(egui::Id::unique("embed"));
        let text = "![[post";
        assist.ac_start = Some(text.len() - 4);
        assist.fill_suggestions(&vault, "post", text);
        assert!(assist.ac_labels.iter().any(|l| l == "261202_Post-quantum readiness - status report.pdf  ·  PDF"), "{:?}", assist.ac_labels);
        assert!(assist.ac_labels.iter().any(|l| l == "Postcard.png  ·  Picture"), "{:?}", assist.ac_labels);
    }

    // spec: EDIT-001
    #[test]
    fn edit_001_a_mixed_case_name_and_a_subsequence_find_the_pdf() {
        let (_dir, vault) = files_vault("test-embed-fuzzy");
        for q in ["Post", "pqr"] {
            let found = note_items(&vault, q, true, &|_| true);
            assert!(found.iter().any(|(_, l)| l == "261202_Post-quantum readiness - status report.pdf"), "{q}: {found:?}");
        }
    }

    // spec: EDIT-001
    #[test]
    fn edit_001_after_two_brackets_notes_rank_before_other_files() {
        let (_dir, vault) = files_vault("test-link-rank");
        let found = note_items(&vault, "Post", false, &|_| true);
        assert_eq!(found[0].1, "Post office", "{found:?}");
        assert_eq!(found.len(), 3, "{found:?}");
        let embed = note_items(&vault, "Postcard", true, &|_| true);
        assert_eq!(embed[0].1, "Postcard.png", "after ![[ the best match leads whatever its kind: {embed:?}");
    }

    // spec: EDIT-201
    #[test]
    fn edit_201_an_entry_shows_its_kind_and_two_files_of_one_name_show_their_folders() {
        let dir = test_dir::TestDir::new("test-link-kinds");
        for d in ["a", "b"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("scan.pdf"), "").unwrap();
        }
        std::fs::write(dir.join("clip.mp4"), "").unwrap();
        std::fs::write(dir.join("data.xyz"), "").unwrap();
        std::fs::write(dir.join("Note.md"), "").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let labels: Vec<String> = note_items(&vault, "", true, &|_| true).into_iter().map(|(l, _)| l).collect();
        let pdfs: Vec<&String> = labels.iter().filter(|l| l.starts_with("scan.pdf")).collect();
        assert_eq!(pdfs.len(), 2, "{labels:?}");
        assert!(pdfs.iter().any(|l| l.as_str() == "scan.pdf  ·  PDF  ·  a") && pdfs.iter().any(|l| l.as_str() == "scan.pdf  ·  PDF  ·  b"), "{pdfs:?}");
        assert!(labels.contains(&"clip.mp4  ·  Video".to_string()) && labels.contains(&"data.xyz  ·  XYZ".to_string()) && labels.contains(&"Note".to_string()), "{labels:?}");
        let links: Vec<String> = note_items(&vault, "scan", true, &|_| true).into_iter().map(|(_, l)| l).collect();
        assert_eq!(links.len(), 2);
        assert!(links.iter().all(|l| vault.resolve(l, None).is_some()) && links[0] != links[1], "{links:?}");
    }

    /// A vault with umlauts, a decomposed name, titles, aliases, equal names in two folders, a picture and a drawing.
    fn assist_vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(tag);
        let files: &[(&str, &str)] = &[
            ("Übersicht.md", "x\n"),
            ("Cafe\u{301} Plan.md", "x\n"),
            ("261117_Roadmap.md", "x\n"),
            ("Plan.md", "---\naliases: [Fahrplan, Roadmap]\n---\nx\n"),
            ("A/Plan.md", "x\n"),
            ("B/Plan.md", "---\ntitle: Printer is on fire\n---\nx\n"),
            ("TICKET-4711.md", "---\ntitle: Brennender Drucker\naliases: [Burning]\n---\nx\n"),
            ("Straße.md", "x\n"),
            ("pic.png", ""),
            ("Sketch.excalidraw.md", "x\n"),
            ("Kontakte/Anna Ärztin.md", "---\nemail: a@b.de\n---\nx\n"),
        ];
        for (p, t) in files {
            let abs = d.join(p);
            std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
            std::fs::write(abs, t).unwrap();
        }
        (Vault::open(&d).unwrap(), d)
    }

    /// The `[[` list as it was made before the names were kept: every name normalised again, the titles and aliases walked twice.
    fn old_note_items(vault: &Vault, q: &str, embed: bool, keep: &dyn Fn(&str) -> bool) -> Vec<(String, String)> {
        let mut items: Vec<Item<'_>> =
            vault.files.iter().filter_map(|f| markdown::fuzzy_score(q, &f.link_name).map(|s| (link_list::group(f, embed), s, f.link_name.clone(), f.link_name.clone(), link_list::link_text(vault, f), Some(f)))).collect();
        let titles = vault.all_titles();
        for (alias, rel) in vault.all_aliases().into_iter().chain(titles.iter().map(|(t, p)| (t.as_str(), *p))) {
            if let (Some(s), Some(f)) = (markdown::fuzzy_score(q, alias), vault.file(rel)) {
                let note = if vault.resolve(&f.link_name, None).as_deref() == Some(rel) { f.link_name.clone() } else { markdown::strip_md_ext(&crate::vault::rel_to_string(rel)).to_string() };
                items.push((0, s, alias.to_string(), format!("{alias} → {}", f.link_name), format!("{note}|{alias}"), None));
            }
        }
        items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
        items.dedup_by(|a, b| a.4 == b.4);
        let items: Vec<_> = items.into_iter().filter(|i| keep(&i.4)).take(MAX_NOTES).collect();
        let clash = |f: &crate::vault::FileEntry| items.iter().filter(|i| i.5.is_some_and(|g| crate::vault::name_key(&g.link_name) == crate::vault::name_key(&f.link_name))).count() > 1;
        items.iter().map(|i| (i.5.map_or_else(|| i.3.clone(), |f| link_list::label(f, &i.3, clash(f))), i.4.clone())).collect()
    }

    // spec: PERF-043
    #[test]
    fn perf_043_the_note_list_is_the_one_the_old_way_made_for_every_query() {
        let (vault, _d) = assist_vault("la-same");
        let names = Names::of(&vault);
        for q in ["", "a", "p", "ü", "Übers", "uebersicht", "cafe", "Caf\u{e9}", "PLAN", "plan", "fahrplan", "roadmap", "printer", "brenn", "burning", "strasse", "pic", "png", "sketch", "pl an", "zz"] {
            for embed in [false, true] {
                assert_eq!(note_items_in(&vault, &names, q, embed, &|_| true), old_note_items(&vault, q, embed, &|_| true), "query {q:?} embed {embed}");
            }
        }
        assert_eq!(note_items_in(&vault, &names, "plan", false, &|l| !l.starts_with("A/")), old_note_items(&vault, "plan", false, &|l| !l.starts_with("A/")), "the filter of the chat box");
    }

    // spec: PERF-043
    #[test]
    fn perf_043_the_list_is_made_once_for_a_text_and_a_state_of_the_vault_and_again_when_either_changes() {
        let (mut vault, _d) = assist_vault("la-once");
        let mut assist = LinkAssist::new(egui::Id::unique("once"));
        let per_name = vault.files.len() + vault.all_titles().len() + vault.all_aliases().len();
        let s0 = name_match::scored();
        assist.fill_suggestions(&vault, "pla", "");
        assert_eq!(name_match::scored() - s0, per_name, "a typed character scores each name once");
        let items = assist.ac_items.clone();
        for _ in 0..5 {
            assist.fill_suggestions(&vault, "pla", "");
        }
        assert_eq!((name_match::scored() - s0, &assist.ac_items), (per_name, &items), "frames with the same text and vault: no name scored, the same list");
        // a title typed into a note shows up
        vault.set_note_text(Path::new("Straße.md"), "---\ntitle: Planet\n---\nx\n");
        assist.fill_suggestions(&vault, "pla", "");
        assert!(assist.ac_labels.iter().any(|l| l.starts_with("Planet → ")), "{:?}", assist.ac_labels);
        // a key typed into plain prose keeps the names, so the list stays
        let s1 = name_match::scored();
        vault.set_note_text(Path::new("Straße.md"), "---\ntitle: Planet\n---\nxy\n");
        assist.fill_suggestions(&vault, "pla", "");
        assert_eq!(name_match::scored(), s1, "a plain key typed into a note changes no name");
        // the text decides, and so does what the list is for
        assist.fill_suggestions(&vault, "plan", "");
        assert_eq!(name_match::scored() - s1, per_name + 1, "the other text: each name once, the new title too");
        let s2 = name_match::scored();
        assist.ac_start = Some(3);
        assist.fill_suggestions(&vault, "plan", "![[plan");
        assert_eq!(name_match::scored() - s2, per_name + 1, "after `![[` the list is another");
    }

    // spec: PERF-043
    #[test]
    fn perf_043_the_people_list_is_kept_for_the_same_text_and_made_again_for_other_address_books() {
        let (vault, _d) = assist_vault("la-people");
        let mut assist = LinkAssist::new(egui::Id::unique("people"));
        assist.books = vec!["Kontakte".into()];
        assist.fill_suggestions(&vault, "p ann", "");
        assert_eq!(assist.ac_labels.first().map(|l| l.starts_with("Anna Ärztin")), Some(true), "{:?}", assist.ac_labels);
        let s = name_match::scored();
        assist.fill_suggestions(&vault, "p ann", "");
        assert_eq!(name_match::scored(), s, "the same text again: nothing scored");
        assist.books = vec!["Nowhere".into()];
        assist.fill_suggestions(&vault, "p ann", "");
        assert!(assist.ac_items.iter().all(|(_, exists)| !exists), "no contact in another address book: {:?}", assist.ac_items);
    }

    // spec: SYNC-133
    #[test]
    fn sync_133_the_people_list_offers_no_conflict_copy_of_a_contact() {
        let dir = test_dir::TestDir::new("test-copy-assist");
        std::fs::create_dir_all(dir.join("Kontakte")).unwrap();
        for name in ["Anna.md", "Anna (conflict 2026-11-14 1200).md", "Annika (conflict 2026-11-14 1200).md"] {
            std::fs::write(dir.join("Kontakte").join(name), "").unwrap();
        }
        let vault = Vault::open(&dir).unwrap();
        let mut assist = LinkAssist::new(egui::Id::unique("copies"));
        assist.books = vec!["Kontakte".into()];
        assist.fill_suggestions(&vault, "p ann", "");
        let found: Vec<&String> = assist.ac_items.iter().filter(|(_, exists)| *exists).map(|(t, _)| t).collect();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|t| !t.contains("Anna (conflict")), "{found:?}");
    }
}
