//! The boards in the window (BOARD-006 to BOARD-014): the view in the main area, the key that opens
//! it, the lanes' searches on the worker, the peek, and the one place that rewrites a board file
//! when the view changes it. The pieces are in `src/board/`.

use super::{handle_editor_action, ShaleApp, View};
use crate::board::blockers;
use crate::board::deps::Graph;
use crate::board::drag::{self, Dropped, TreeDropped};
use crate::board::file::{self, Board, Chip, Key};
use crate::board::lanes::PRESETS;
use crate::board::links::{Edit, Lists, Picker};
use crate::board::peek::{Peek, With};
use crate::board::view::{self, Act, Data, Env};
use crate::link_preview::{clamp_size, size_of};
use crate::note_props;
use eframe::egui::{self, Pos2, Rect, Ui, Vec2};
use std::path::{Path, PathBuf};

/// The name of the lane that "Add lane" makes; it is renamed right away.
const NEW_LANE: &str = "New lane";

/// The note a new board starts as: the front matter that makes it a board, a title and one lane.
pub(in crate::app) fn starter(title: &str) -> String {
    format!("---\ntype: board\n---\n# {title}\n\n## To do\nquery: #todo\n")
}

/// A message that names two cards: each name is a link to its note (NOTIF-178).
fn names_two(text: String, one: (String, &Path), two: (String, &Path)) -> crate::messages::Message {
    let note = |p: &Path| crate::messages::Target::Note(p.to_path_buf());
    crate::messages::Message::new(text).link(one.0, note(one.1)).link(two.0, note(two.1))
}

impl ShaleApp {
    /// The view of the boards (BOARD-007), and the peek over it.
    pub(crate) fn boards_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let acts = {
            let Some(vault) = self.vault.as_ref() else { return };
            let b = &mut self.boards;
            let infos = b.listing(vault).to_vec();
            // the board that was open may be gone, or no board any more: the first one is shown
            if !b.current.as_ref().is_some_and(|c| infos.iter().any(|i| i.rel == *c)) {
                b.current = infos.first().map(|i| i.rel.clone());
            }
            let keys = self.modal.is_none() && !egui::Popup::is_any_open(&ctx) && ctx.memory(|m| m.focused().is_none());
            let mut env = Env { vault, worker: &mut self.search_worker, scenes: &mut self.scenes, dark: self.cfg.interface.dark_canvas, advanced: &mut self.cfg.search.advanced };
            match b.current.clone() {
                Some(rel) => {
                    let text = vault.notes.get(&rel).map(|n| n.text.as_str()).unwrap_or_default();
                    let board = Board::parse(text);
                    let props = file::props(text);
                    let queries: Vec<&str> = board.lanes.iter().map(|l| l.query()).collect();
                    b.runs.update(&mut *env.worker, vault, &rel, &queries);
                    let lanes = b.shown.get(vault, &rel, text, &board, props.every_lane, &b.runs);
                    let data = Data { boards: &infos, current: Some(&rel), props: &props, lanes, selected: b.selected.as_deref(), keys };
                    view::show(ui, &mut b.view, &data, &mut env)
                }
                None => {
                    let props = file::props("");
                    let data = Data { boards: &infos, current: None, props: &props, lanes: &[], selected: None, keys: false };
                    view::show(ui, &mut b.view, &data, &mut env)
                }
            }
        };
        // a click outside the peek closes it, unless it was on a card: that card's act replaces the peek (BOARD-012)
        if !self.uses_peek() && self.clicked_outside_peek(&ctx) && !acts.iter().any(|a| matches!(a, Act::Peek(..) | Act::OpenTab(..))) {
            self.close_peek();
        }
        for act in acts {
            self.board_act(&ctx, act);
        }
        // (the peek of a use of a formula SVG belongs to the builder's dialog and is drawn with it)
        if !self.uses_peek() {
            self.boards_peek(&ctx);
        }
    }

    /// Does the peek show a use of a formula SVG (EDIT-152)?
    pub(crate) fn uses_peek(&self) -> bool {
        self.boards.peek.as_ref().is_some_and(|p| p.uses.is_some())
    }

    /// Was there a click (a press and a release without a drag, so not the start of a card's drag)
    /// outside the peek this frame? The frame of the peek, its menus and the lists of its editor are
    /// layers above the board, so a click on them is not outside; neither is one in the lane settings,
    /// which are such a layer too (they stay open, #632).
    fn clicked_outside_peek(&self, ctx: &egui::Context) -> bool {
        let Some(peek) = self.boards.peek.as_ref() else { return false };
        let Some(at) = ctx.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None }) else { return false };
        // (a notice is a `Middle` layer too, and a click on it is not one beside the peek, CFG-105)
        let on_board = ctx.layer_id_at(at).is_none_or(|l| matches!(l.order, egui::Order::Background | egui::Order::Middle) && !crate::notice_stack::is_notice(ctx, l));
        on_board && !peek.rect.is_some_and(|r| r.contains(at))
    }

    /// What the view asked for.
    fn board_act(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Switch(rel) => {
                self.close_peek();
                self.boards.view.settings = None;
                self.boards.current = Some(rel);
                self.boards.selected = None;
                self.remember_open_files();
            }
            Act::NewBoard => self.new_board(),
            Act::EditFile => {
                if let Some(rel) = self.boards.current.clone() {
                    self.open(&rel, true);
                }
            }
            Act::ExportPdf => {
                if let Some(rel) = self.boards.current.clone() {
                    self.open_export_board_dialog(&rel);
                }
            }
            Act::AddLane => {
                self.boards.view.settings = None;
                let n = self.edit_board(|b| b.add_lane(NEW_LANE)).map_or(0, |b| b.lanes.len());
                self.boards.view.rename(n.saturating_sub(1), NEW_LANE);
            }
            Act::AddPreset(n) => {
                if let Some(preset) = PRESETS.get(n) {
                    self.boards.view.settings = None;
                    self.edit_board(|b| {
                        b.add_lane(preset.name);
                        if let Some(lane) = b.lanes.last_mut() {
                            lane.set(Key::Query, preset.query);
                            lane.set(Key::Sort, preset.sort);
                            lane.set_shared(preset.shared);
                        }
                    });
                }
            }
            Act::RemoveLane(i) => {
                self.boards.view.settings = None;
                self.edit_board(|b| b.remove_lane(i));
            }
            Act::RenameLane(i, name) => {
                self.edit_board(|b| b.rename_lane(i, &name));
            }
            Act::MoveLane(from, to) => {
                self.boards.view.settings = None;
                self.edit_board(|b| b.move_lane(from, to));
            }
            Act::SetQuery(i, text) => self.set_lane_line(i, Key::Query, &text),
            Act::SetSort(i, text) => self.set_lane_line(i, Key::Sort, &text),
            Act::SetDrop(i, text) => self.set_lane_line(i, Key::Drop, &text),
            Act::SetDone(i, done) => {
                self.edit_board(|b| {
                    if let Some(l) = b.lanes.get_mut(i) {
                        l.set_done(done);
                    }
                });
            }
            Act::SetShared(i, shared) => {
                self.edit_board(|b| {
                    if let Some(l) = b.lanes.get_mut(i) {
                        l.set_shared(shared);
                    }
                });
            }
            Act::SetEveryLane(on) => self.edit_board_text(|t| if on { note_props::set_property(t, "cards", "every-lane") } else { note_props::remove_property(t, "cards") }),
            Act::SetShows(shows) => self.edit_board_text(|t| set_shows(t, &shows)),
            Act::Select(rel) => self.boards.selected = Some(rel),
            Act::Peek(rel, anchor) => {
                self.boards.selected = Some(rel.clone());
                self.open_peek(rel, anchor, ctx);
            }
            Act::OpenTab(rel) => {
                self.boards.selected = Some(rel.clone());
                self.open(&rel, true);
            }
            Act::Drop(d) => self.drop_card(d),
            Act::Block { blocker, waiting } => self.block(&blocker, &waiting),
            Act::Unblock { blocker, waiting } => self.unblock(&blocker, &waiting),
            Act::AddBlock(rel, anchor, blocked) => {
                self.boards.selected = Some(rel.clone());
                self.open_peek(rel.clone(), anchor, ctx);
                let worker = &self.search_worker;
                if let Some(peek) = self.boards.peek.as_mut().filter(|p| p.rel == rel) {
                    peek.picker = Some(Picker::new(worker, blocked));
                }
            }
            Act::TreeDrop(d) => self.drop_from_tree(d),
            Act::SaveSettings => self.save_config(),
        }
    }

    /// A card was dropped on a lane (BOARD-019 to BOARD-022): its note gets the property of the lane
    /// first, then the board file the new lists of pinned cards. When the note cannot be changed
    /// (it changed on disk since the view drew it) nothing else is, and the user is told.
    fn drop_card(&mut self, d: Dropped) {
        let (Some(vault), Some(board_rel)) = (self.vault.as_ref(), self.boards.current.clone()) else { return };
        let Some(text) = vault.notes.get(&board_rel).map(|n| n.text.clone()) else { return };
        let board = Board::parse(&text);
        let Some(plan) = drag::plan(vault, &board_rel, &board, self.boards.shown.lanes(), &d) else { return };
        if self.carry_out(&d.card, &plan) {
            // where the card shows now, a search later, is up to the lanes' queries: it is shown
            self.boards.selected = Some(d.card);
            self.boards.view.reveal();
        }
    }

    /// A note, drawing or folder of the file list was dropped on the board (BOARD-035 to BOARD-037): a
    /// note or drawing as a card is (BOARD-019 to BOARD-022), a folder pins its notes in the lane or
    /// makes a lane of its own, and the board file is rewritten once.
    fn drop_from_tree(&mut self, d: TreeDropped) {
        let (Some(vault), Some(board_rel)) = (self.vault.as_ref(), self.boards.current.clone()) else { return };
        let Some(text) = vault.notes.get(&board_rel).map(|n| n.text.clone()) else { return };
        let board = Board::parse(&text);
        let Some(todo) = drag::tree(vault, &board_rel, &board, self.boards.shown.lanes(), &d.path, &d.target).todo else { return };
        if !self.carry_out(&d.path, &todo.plan) {
            return;
        }
        if let Some((name, query)) = &todo.new_lane {
            self.boards.view.settings = None;
            self.edit_board(|b| {
                b.add_lane(name);
                if let Some(lane) = b.lanes.last_mut() {
                    lane.set(Key::Query, query);
                }
            });
        }
        if let Some(notice) = todo.notice {
            self.toast(notice);
        }
        if self.vault.as_ref().is_some_and(|v| v.file(&d.path).is_some()) {
            self.boards.selected = Some(d.path);
            self.boards.view.reveal();
        }
    }

    /// Write what a drop of the card `card` plans: the property into its note first, then the new pin
    /// lists into the board file. False when the note cannot be changed (it changed on disk since the
    /// view drew it): nothing else is then, and the user is told.
    pub(in crate::app) fn carry_out(&mut self, card: &Path, plan: &drag::Plan) -> bool {
        if let Some((key, value)) = &plan.property {
            let Some(seen) = self.vault.as_ref().and_then(|v| v.notes.get(card)).map(|n| n.text.clone()) else { return false };
            self.edit_note_text(card, &seen, |t| Some(note_props::set_property(t, key, value)));
            let now = self.vault.as_ref().and_then(|v| v.notes.get(card)).map(|n| n.text.clone()).unwrap_or_default();
            if note_props::set_property(&now, key, value) != now {
                self.toast_note(format!("“{}” changed in the meantime or cannot be written, so it was not moved", crate::vault::rel_to_string(card)), card.to_path_buf());
                return false;
            }
        }
        if !plan.pins.is_empty() {
            self.edit_board(|b| {
                for (lane, pins) in &plan.pins {
                    if let Some(l) = b.lanes.get_mut(*lane) {
                        l.set_pins(pins);
                    }
                }
            });
        }
        true
    }

    /// `blocker` blocks `waiting` (BOARD-041): its link is added to the `blocked-by:` of the waiting
    /// note, which keeps its other blockers and its formatting. A card cannot block itself, a blocker
    /// that is there is not added again (BOARD-043), and one that closes a cycle is added with a hint.
    /// The note is changed as a drop changes it (`edit_note_text`): the checked save, one undo step,
    /// `modified:` as it was.
    pub(crate) fn block(&mut self, blocker: &Path, waiting: &Path) {
        let Some(vault) = self.vault.as_ref() else { return };
        let title = |rel: &Path| vault.file(rel).map(|f| f.title()).unwrap_or_else(|| crate::vault::rel_to_string(rel));
        if blocker == waiting {
            self.toast_note(format!("“{}” cannot block itself", title(blocker)), blocker.to_path_buf());
            return;
        }
        let (Some(key), Some(seen)) = (blockers::key(vault, blocker), vault.notes.get(waiting).map(|n| n.text.clone())) else {
            let text = format!("“{}” and “{}” must both be notes: only a note has a blocked-by line", title(blocker), title(waiting));
            let message = names_two(text, (title(blocker), blocker), (title(waiting), waiting));
            self.say(message);
            return;
        };
        if !vault.notes.contains_key(blocker) {
            self.toast_note(format!("“{}” is no note, so it cannot block", title(blocker)), blocker.to_path_buf());
            return;
        }
        let Some(new) = blockers::add(&seen, &blockers::link(vault, waiting, blocker), &key) else {
            let text = format!("“{}” is blocked by “{}” already", title(waiting), title(blocker));
            let message = names_two(text, (title(waiting), waiting), (title(blocker), blocker));
            self.say(message);
            return;
        };
        let cycle = Graph::new(vault, &std::collections::HashSet::new()).waits_for(blocker, waiting);
        let (name_blocker, name_waiting) = (title(blocker), title(waiting));
        self.edit_note_text(waiting, &seen, |_| Some(new.clone()));
        if !self.names_blocker(waiting, &key, true) {
            self.toast_note(format!("“{name_waiting}” changed in the meantime or cannot be written, so the blocker was not added"), waiting.to_path_buf());
        } else if cycle {
            let text = format!("“{name_waiting}” now waits for “{name_blocker}”, which already waits for it: a cycle, the cards show “circular”");
            self.say(names_two(text, (name_waiting, waiting), (name_blocker, blocker)));
        }
    }

    /// Does the note `rel` now name the blocker `key` in its `blocked-by:` (or, with `false`, not any more)? The
    /// answer after a change, which the note may have been stamped with `created:` besides (VAULT-045).
    fn names_blocker(&self, rel: &Path, key: &str, named: bool) -> bool {
        self.vault.as_ref().and_then(|v| v.notes.get(rel)).is_some_and(|n| crate::search_all::deps::blocked_by(&n.text).iter().any(|k| k == key) == named)
    }

    /// `blocker` does not block `waiting` any more (BOARD-042): its entry leaves the `blocked-by:` of the
    /// waiting note, and the line goes with the last one.
    pub(crate) fn unblock(&mut self, blocker: &Path, waiting: &Path) {
        let Some(vault) = self.vault.as_ref() else { return };
        let (Some(key), Some(seen)) = (blockers::key(vault, blocker), vault.notes.get(waiting).map(|n| n.text.clone())) else { return };
        let Some(new) = blockers::remove(&seen, &key) else {
            let (name, other) = (crate::vault::rel_to_string(waiting), crate::vault::rel_to_string(blocker));
            let text = format!("“{name}” does not name “{other}” in its blocked-by line (a hand edit?)");
            self.say(names_two(text, (name, waiting), (other, blocker)));
            return;
        };
        self.edit_note_text(waiting, &seen, |_| Some(new.clone()));
        if !self.names_blocker(waiting, &key, false) {
            self.toast_note(format!("“{}” changed in the meantime or cannot be written, so the blocker was not removed", crate::vault::rel_to_string(waiting)), waiting.to_path_buf());
        }
    }

    /// The keys of the boards (BOARD-033) moved the selected card `step` lanes on (1 next, -1 previous): the same as a drop
    /// below the pinned cards of that lane. Nothing happens in another view, with a text field or the peek's editor
    /// holding the keyboard, without a selected card, or at the first or last lane.
    /// Do the keys of the scope Boards count now (KEY-078): the boards are the open view of the focused pane, no card is
    /// peeked at, and no text field, dialog or list has the keyboard.
    pub(crate) fn boards_keys_active(&self, ctx: &egui::Context) -> bool {
        self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.view == View::Boards) && self.boards.peek.is_none() && self.main_keys_active(ctx)
    }

    pub(crate) fn board_move_card(&mut self, ctx: &egui::Context, step: isize) {
        let in_boards = self.tabbar.tabs.get(self.tabbar.active).map(|t| &t.view) == Some(&View::Boards);
        if !in_boards || self.boards.view.dragging() || ctx.memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(ctx) {
            return;
        }
        let Some(card) = self.boards.selected.clone() else { return };
        let lanes = self.boards.shown.lanes();
        let Some(from) = lanes.iter().position(|l| l.cards.iter().any(|c| c.rel == card)) else { return };
        let Some(to) = from.checked_add_signed(step).filter(|t| *t < lanes.len()) else { return };
        let index = lanes[to].pinned;
        self.drop_card(Dropped { card, from, to, index });
    }

    /// Set the `key:` line of lane `i` (the form of the lane, QUERY-028).
    fn set_lane_line(&mut self, i: usize, key: Key, value: &str) {
        self.edit_board(|b| {
            if let Some(l) = b.lanes.get_mut(i) {
                l.set(key, value);
            }
        });
    }

    /// Change the board file as `f` changes the lanes: read from the note as it is now, written back
    /// as it is, so that every line the view does not know stays (BOARD-006). Gives the board as written.
    pub(in crate::app) fn edit_board(&mut self, mut f: impl FnMut(&mut Board)) -> Option<Board> {
        let mut made = None;
        let written = self.edit_board_text_ok(|text| {
            let mut b = Board::parse(text);
            f(&mut b);
            let out = b.write();
            made = Some(b);
            out
        });
        // a change that was not written (the person was told) is no board that was made
        made.filter(|_| written)
    }

    /// Change the text of the board note with `f`.
    fn edit_board_text(&mut self, f: impl FnMut(&str) -> String) {
        self.edit_board_text_ok(f);
    }

    /// [`Self::edit_board_text`] that says whether the change was written (or nothing was to be written): false when it failed and the person was told.
    fn edit_board_text_ok(&mut self, mut f: impl FnMut(&str) -> String) -> bool {
        let Some(rel) = self.boards.current.clone() else { return false };
        let Some(seen) = self.vault.as_ref().and_then(|v| v.notes.get(&rel)).map(|n| n.text.clone()) else { return false };
        self.edit_note_text(&rel, &seen, |t| Some(f(t)))
    }

    /// Change the text of the note `rel` with `f`, which is given what the note says and answers
    /// with the new text, or none. `expected` is the text the change was made for (what the view
    /// drew): when the note says something else now, nothing changes and the next frame shows
    /// the new state. An open buffer is changed and saved as the editor saves it (DATA-003, an
    /// undo step each side), a note without one is edited on disk, where `f` may run more than once (`Vault::edit_note` reads the note again when another
    /// program saved it meanwhile, #1430): it must work from the text it is given and set what it captures afresh on each run.
    /// False when the change failed and the person was told (a caller that goes on with what `f` captured must not count a failed write).
    pub(crate) fn edit_note_text(&mut self, rel: &Path, expected: &str, f: impl FnMut(&str) -> Option<String>) -> bool {
        match self.try_edit_note_text(rel, expected, f) {
            Ok(()) => true,
            Err(why) => {
                self.toast(why);
                false
            }
        }
    }

    /// `edit_note_text` that says why nothing was written when the note could not be changed (the sync holds the
    /// tree, the buffer could not be read, the file could not be written): `Ok` is a change that was made or one
    /// that was not wanted (the note said something else than `expected` at the first read, or `f` gave no new text). A note on disk that another program
    /// saved **after `f` made its change** (the replace found other bytes and the next read says something else than `expected`) is an `Err`, not an `Ok`:
    /// the change was made for a text that is gone and was never written. A caller that tells the person "done" calls this, so that a failure is never
    /// reported as success (#1373).
    pub(crate) fn try_edit_note_text(&mut self, rel: &Path, expected: &str, f: impl FnMut(&str) -> Option<String>) -> Result<(), String> {
        let Some(tree) = self.hold_sync_tree() else { return Err("The sync is still changing files in the vault; try again in a moment".to_string()) };
        self.edit_note_text_held(&tree, rel, expected, f)
    }

    /// [`Self::try_edit_note_text`] for a caller that has the lock on the vault's files already (`tree` is the proof): it takes none, so a caller that holds it
    /// across more than one step (a move, and what follows it) never waits for itself (#1540, SYNC-145).
    pub(crate) fn edit_note_text_held(&mut self, tree: &crate::git::TreeGuard, rel: &Path, expected: &str, mut f: impl FnMut(&str) -> Option<String>) -> Result<(), String> {
        if let Some(doc) = self.notes.get_mut(rel) {
            if doc.unreadable.is_some() {
                return Err(format!("“{}” could not be read, so it is not changed", crate::vault::rel_to_string(rel)));
            }
            if doc.text != expected {
                return Ok(());
            }
            let Some(new) = f(&doc.text).filter(|n| *n != doc.text) else { return Ok(()) };
            self.undo.of(rel).checkpoint(&doc.text);
            let old = std::mem::replace(&mut doc.text, new.into());
            doc.dirty = true;
            doc.last_edit = crate::scheduler::now();
            let text = doc.text.clone();
            if let Some(v) = self.vault.as_mut() {
                v.set_note_text(rel, &text);
            }
            self.undo.of(rel).checkpoint(&text);
            self.editors_follow(rel, &old, &text);
            self.save_note(tree, rel);
            Ok(())
        } else if let Some(v) = self.vault.as_mut() {
            // `f` ran in an earlier try and a later try finds other text: its change was not written, which is no "nothing wanted" (#1373)
            let (mut ran, mut overtaken) = (false, false);
            let r = v.edit_note(tree, rel, |disk| {
                if disk != expected {
                    overtaken |= ran;
                    return None;
                }
                ran = true;
                f(disk)
            });
            let name = crate::vault::rel_to_string(rel);
            match r {
                Ok(_) if overtaken => Err(format!("Could not change “{name}”: it was changed by another program meanwhile")),
                Ok(_) => Ok(()),
                Err(e) => Err(format!("Could not change “{name}”: {e}")),
            }
        } else {
            Ok(())
        }
    }

    /// The cursor of every editor that shows the note `rel` stays at its place in the text when the app changes it from `old` to `new`.
    pub(super) fn editors_follow(&mut self, rel: &Path, old: &str, new: &str) {
        let Some(ctx) = self.ctx.clone() else { return };
        for tab in self.all_tabs_mut().filter(|t| matches!(&t.view, View::Note(p) if p == rel)) {
            tab.editor.follow_change(&ctx, old, new);
        }
        if let Some(peek) = self.boards.peek.as_mut().filter(|p| p.rel == rel) {
            peek.editor.follow_change(&ctx, old, new);
        }
    }

    /// Make a board note with one starter lane in the current folder and show it (BOARD-001).
    pub(in crate::app) fn new_board(&mut self) {
        let name = self.with_date_prefix("Board");
        let folder = self.boards.current.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| self.current_folder());
        let text = starter("Board");
        let Some(tree) = self.hold_for_new_note() else { return };
        let made = self.write_note(&tree, |root| crate::note_create::create_path(&tree, root, &folder, &name, Some(text.as_str())));
        drop(tree);
        match made {
            Ok(rel) => {
                self.close_peek();
                self.boards.current = Some(rel);
                self.boards.selected = None;
            }
            Err(e) => self.toast(format!("Could not create the board: {e}")),
        }
    }

    /// Open the peek of a card (BOARD-012): its note in a buffer, next to the card.
    fn open_peek(&mut self, rel: PathBuf, anchor: Rect, ctx: &egui::Context) {
        if self.boards.peek.as_ref().is_some_and(|p| p.rel == rel) {
            return;
        }
        self.close_peek();
        if !self.vault.as_ref().is_some_and(|v| v.file(&rel).is_some_and(|f| f.kind == crate::vault::FileKind::Note)) {
            // (a drawing has no text to edit: its card opens in a tab)
            self.open(&rel, true);
            return;
        }
        self.ensure_buffer(&rel);
        let size = clamp_size(size_of(&self.cfg), ctx.content_rect().size());
        self.boards.peek = Some(Peek::new(rel, anchor, size));
    }

    /// Save what was typed in a peek that goes away. The window never waits: while the files are in use the buffer stays dirty and the autosave saves it
    /// when they are free (SYNC-160).
    fn save_peek(&mut self, rel: &Path) {
        if let Some(tree) = self.try_hold_sync_tree() {
            self.save_note(&tree, rel);
        }
    }

    /// Close the peek (Esc, BOARD-012); what was typed is saved.
    pub(crate) fn close_peek(&mut self) {
        if let Some(peek) = self.boards.peek.take() {
            self.boards.used_stale |= peek.uses.is_some();
            self.save_peek(&peek.rel);
        }
    }

    /// Open the peek on use `at` of `used` (EDIT-152): over the formula builder, at the right of the window, so that the
    /// dialog stays in view; a peek that is open is replaced and keeps its place and size.
    pub(crate) fn open_formula_use(&mut self, ctx: &egui::Context, used: crate::formula_builder::Used, at: usize) {
        let Some(rel) = used.embeds.get(at).map(|e| e.rel.clone()) else { return };
        let like = self.boards.peek.take();
        if let Some(old) = &like {
            self.save_peek(&old.rel);
        }
        if !self.vault.as_ref().is_some_and(|v| v.file(&rel).is_some_and(|f| f.kind == crate::vault::FileKind::Note)) {
            return;
        }
        self.ensure_buffer(&rel);
        let text = self.notes.get(&rel).map(|d| d.text.clone()).unwrap_or_default();
        let screen = ctx.content_rect();
        let anchor = Rect::from_min_size(Pos2::new(screen.right(), screen.top() + 48.0), Vec2::ZERO);
        let size = clamp_size(size_of(&self.cfg), screen.size());
        self.boards.peek = Peek::for_use(used, at, &text, anchor, size, like.as_ref());
    }

    /// The peek of a use, over the builder's dialog: drawn above the dialog and its backdrop, which would otherwise take
    /// its clicks. What Previous and Next ask is done here (EDIT-152).
    pub(crate) fn formula_use_peek(&mut self, ctx: &egui::Context) {
        if !self.uses_peek() {
            return;
        }
        self.boards_peek(ctx);
        if let Some(peek) = &self.boards.peek {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, peek.id()));
        }
    }

    /// Draw the peek and carry out what was done in it (BOARD-013).
    fn boards_peek(&mut self, ctx: &egui::Context) {
        let uses = self.uses_peek();
        let board = self.boards.current.clone();
        if board.is_none() && !uses {
            return;
        }
        // (what the card waits for and what waits for it, and the cards the field offers first)
        let (blockers, dependants, cards) = if uses {
            Default::default()
        } else {
            let (Some(peek), Some(vault)) = (self.boards.peek.as_ref(), self.vault.as_ref()) else { return };
            let lanes = self.boards.shown.lanes();
            let dep = lanes.iter().flat_map(|l| &l.cards).find(|c| c.rel == peek.rel).map(|c| c.dep.clone()).unwrap_or_default();
            let named = |list: &[PathBuf]| list.iter().map(|r| (r.clone(), vault.file(r).map(|f| f.title()).unwrap_or_default())).collect::<Vec<_>>();
            (named(&dep.blockers), named(&dep.dependants), lanes.iter().flat_map(|l| l.cards.iter().map(|c| c.rel.clone())).collect::<Vec<_>>())
        };
        let board = board.unwrap_or_default();
        let (Some(peek), Some(vault)) = (self.boards.peek.as_mut(), self.vault.as_ref()) else { return };
        let rel = peek.rel.clone();
        let Some(doc) = self.notes.get_mut(&rel) else {
            self.boards.peek = None;
            return;
        };
        let fonts = self.fonts.editor();
        peek.editor.apply_settings(&self.cfg, &self.vdata.settings, &self.media);
        let title = vault.file(&rel).map(|f| f.title()).unwrap_or_default();
        let priority = note_props::priority(&doc.text);
        let lists = (!uses).then_some(Lists { card: &rel, board: &board, blockers: &blockers, dependants: &dependants, cards: &cards });
        let out = peek.show(ctx, With { doc, vault, undo: &mut self.undo, fonts: &fonts, ctrl_to_follow: self.cfg.ctrl_to_follow, title: &title, priority, lists, worker: &mut self.search_worker });
        if out.changed {
            if let Some(doc) = self.notes.get_mut(&rel) {
                doc.dirty = true;
                doc.last_edit = crate::scheduler::now();
                let text = doc.text.clone();
                if let Some(v) = self.vault.as_mut() {
                    v.set_note_text(&rel, &text);
                }
            }
        }
        if let Some(p) = out.priority {
            // the front matter only: the body is the same, so `modified:` stays (VAULT-046)
            let seen = self.notes.get(&rel).map(|d| d.text.clone()).unwrap_or_default();
            self.edit_note_text(&rel, &seen, |t| Some(note_props::with_priority(t, p)));
        }
        match out.edit {
            Some(Edit::Add { blocker, waiting }) => self.block(&blocker, &waiting),
            Some(Edit::Remove { blocker, waiting }) => self.unblock(&blocker, &waiting),
            None => {}
        }
        if let Some(a) = out.action {
            handle_editor_action(&mut self.actions, a, &rel);
        }
        if let Some(size) = out.resized {
            // the size is the setting every preview uses (EDIT-037)
            self.cfg.link_preview_width = size.x.round() as u32;
            self.cfg.link_preview_height = size.y.round() as u32;
            self.save_config();
        }
        if let Some(delta) = out.step {
            let next = self.boards.peek.as_ref().and_then(|p| p.uses.as_ref()).map(|u| (u.used.clone(), u.used.step(u.at, delta)));
            if let Some((used, at)) = next {
                self.open_formula_use(ctx, used, at);
            }
        } else if out.open_tab {
            self.close_peek();
            self.open(&rel, true);
        } else if out.close {
            self.close_peek();
        }
    }

    /// The keys of the boards that come before the editors: Esc closes the peek (BOARD-012), also
    /// when its editor has the keyboard, except where Esc leaves the insert mode of vim-style editing.
    /// A peek of a view that is not shown any more is closed.
    pub(crate) fn boards_keys(&mut self, ui: &Ui) {
        // the peek of a use of a formula SVG lives with the builder's dialog, in any view (EDIT-152)
        let builder = matches!(self.modal, Some(crate::app::Modal::Formula(_)));
        if self.uses_peek() && !builder {
            self.close_peek();
        }
        if !self.uses_peek() && self.tabbar.tabs.get(self.tabbar.active).map(|t| &t.view) != Some(&View::Boards) {
            self.boards.view.settings = None;
            self.close_peek();
            return;
        }
        if self.boards.view.dragging() {
            return;
        }
        // (Esc in the menu of the title row closes the menu only)
        if crate::clickable::menu_key::is_open(ui.ctx()) {
            return;
        }
        let Some(peek) = self.boards.peek.as_mut() else { return };
        // (Esc in the field of a blocker closes the field only, BOARD-044)
        // (Esc goes to the innermost layer: a picture shown fullscreen in the peek closes first, KEY-062)
        crate::overlay::register(ui.ctx(), egui::Id::unique("board-peek"));
        if peek.picker.is_some() && crate::overlay::take_esc(ui.ctx(), egui::Id::unique("board-peek-picker")) {
            peek.picker = None;
            return;
        }
        let in_insert = peek.editor.vim_enabled && peek.editor.vim.mode != crate::vim::Mode::Normal;
        // (Esc in an open list of the form of a lane closes the list only)
        if !in_insert && !crate::search_form::list_open(ui.ctx()) && !egui::Popup::is_any_open(ui.ctx()) && crate::overlay::take_esc(ui.ctx(), egui::Id::unique("board-peek")) {
            self.close_peek();
        }
    }
}

/// `text` with `card-shows:` set to `shows`; all the chips are the default and need no line.
fn set_shows(text: &str, shows: &[Chip]) -> String {
    if shows == Chip::ALL {
        note_props::remove_property(text, "card-shows")
    } else {
        note_props::set_property(text, "card-shows", &shows.iter().map(|c| c.word()).collect::<Vec<_>>().join(", "))
    }
}
