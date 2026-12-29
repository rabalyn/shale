//! Area 2 of DATA-035: the writes of the boards. Every change of a board's file and of a card's note goes through `edit_note_text` (and so
//! through `try_edit_note_text`): an open note is changed in its buffer and saved the editor's way, a note without a buffer is edited on disk.
//! Edit a lane (`edit_board`), move a card (`carry_out`: the card's note, then the board file), and make a board (`new_board`).
//!
//! Not tested: another program that saved a closed note before the edit. By design (`try_edit_note_text`) the change is then not made
//! and the next frame shows the new state; there is no text of the person in it.

use super::*;
use crate::board::drag::Plan;
use crate::board::file::Board;

const LANE: &str = "Fresh lane";

/// The board note as the starter makes it, and the same with one more lane (what `edit_board` writes).
fn board_texts() -> (String, String) {
    let old = crate::app::boards::starter("Board");
    let mut b = Board::parse(&old);
    b.add_lane(LANE);
    (old.clone(), b.write())
}

/// A board `Board.md`, the current board of the window; `open`: its note has a buffer.
fn make_board(open: bool) -> (World, Expect) {
    let (old, new) = board_texts();
    let mut w = world(if open { "board-open" } else { "board-closed" }, &[("Board.md", old.as_bytes())]);
    w.app.boards.current = Some(PathBuf::from("Board.md"));
    if open {
        w.app.open(Path::new("Board.md"), false);
    } else {
        close_all(&mut w);
    }
    let mut x = note_expect(if open { "edit_board of an open board" } else { "edit_board of a closed board" }, "Board.md", &old, &new);
    x.theirs = b"# Board\n\n## Written elsewhere\n".to_vec();
    x.buffered = open;
    x.redo = Some(if open { save_board_buffer } else { add_lane_unless_done });
    (w, x)
}

fn make_board_open() -> (World, Expect) {
    make_board(true)
}

fn make_board_closed() -> (World, Expect) {
    make_board(false)
}

fn add_lane(w: &mut World) {
    w.app.edit_board(|b| b.add_lane(LANE));
}

/// The same change again, but only where the file does not hold it yet (a failing step need not fail the save): a second one would add a second lane.
fn add_lane_unless_done(w: &mut World) {
    if !crate::fsutil::read_to_string(w.dir.join("Board.md")).unwrap().contains(LANE) {
        add_lane(w);
    }
}

fn save_board_buffer(w: &mut World) {
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Board.md"));
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, open-note branch: remove `doc.dirty = true;` (the buffer holds the lane, is called clean and nothing is saved); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_edit_a_lane_of_an_open_board_fails_with_an_error, data_035_edit_a_lane_of_an_open_board_fails_with_a_full_disk, data_035_edit_a_lane_of_an_open_board_survives_a_crash, make_board_open, add_lane);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, disk branch: `Err(e) => Err(format!("Could not change “{name}”: {e}"))` becomes `Err(_) => Ok(())` (a failed write is not told); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_edit_a_lane_of_a_closed_board_fails_with_an_error, data_035_edit_a_lane_of_a_closed_board_fails_with_a_full_disk, data_035_edit_a_lane_of_a_closed_board_survives_a_crash, make_board_closed, add_lane);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, open-note branch: remove `doc.dirty = true;`
#[test]
fn data_035_edit_a_lane_of_an_open_board_in_a_read_only_folder_keeps_the_edit_in_the_buffer() {
    read_only_folder(&make_board_open, &add_lane, "");
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, disk branch: the `Err(e)` arm returns `Ok(())` (a failed write is not told)
#[test]
fn data_035_edit_a_lane_of_a_closed_board_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_board_closed, &add_lane, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in` (the other program's text, written at the exchange, is overwritten)
#[test]
fn data_035_a_lane_of_an_open_board_edited_while_another_program_saves_it_loses_neither_text() {
    another_program_at_the_replace(&make_board_open, &add_lane);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {`
#[test]
fn data_035_a_lane_of_an_open_board_edited_after_another_program_saved_it_makes_a_conflict_copy() {
    another_program_before_the_save(&make_board_open, &add_lane);
}

// spec: DATA-035
// the break: src/vault.rs, replace_note_file: replace the call of `fsutil::replace_existing_if_unchanged_in` by `fsutil::write_atomic_in(root, &abs, new.as_bytes())` followed by `Ok(NoteWrite::Written)` (the other program's text is overwritten)
#[test]
fn data_035_a_lane_of_a_closed_board_edited_while_another_program_saves_it_is_not_made_and_told() {
    another_program_at_the_replace(&make_board_closed, &add_lane);
}

/// The card `Card.md` (`status: todo`) on the board; the plan of a drop on the lane "Done": the property, and the card pinned in lane 0.
fn make_move(open: bool) -> (World, Expect) {
    let board = crate::app::boards::starter("Board");
    let card = "---\nstatus: todo\n---\n# Card\n\nthe card\n";
    let mut w = world(if open { "card-open" } else { "card-closed" }, &[("Board.md", board.as_bytes()), ("Card.md", card.as_bytes())]);
    w.app.boards.current = Some(PathBuf::from("Board.md"));
    if open {
        w.app.open(Path::new("Board.md"), false);
        w.app.open(Path::new("Card.md"), true);
    } else {
        close_all(&mut w);
    }
    let moved = crate::note_props::set_property(card, "status", "done");
    let mut pinned = Board::parse(&board);
    pinned.lanes[0].set_pins(&["[[Card]]".to_string()]);
    let mut x = note_expect(if open { "move a card, both notes open" } else { "move a card, both notes closed" }, "Card.md", card, &moved);
    x.also = vec![("Board.md".to_string(), vec![plain(board.as_bytes()), plain(pinned.write().as_bytes())])];
    // (an open card that could not be saved keeps the move in its buffer, which is saved later: the board may then be written before it)
    x.check = if open { None } else { Some(pinned_only_when_moved) };
    x.buffered = open;
    if open {
        x.redo = Some(save_both_buffers);
    }
    (w, x)
}

fn make_move_open() -> (World, Expect) {
    make_move(true)
}

fn make_move_closed() -> (World, Expect) {
    make_move(false)
}

/// The board pins the card only when the card's note says it was moved: the board file is written after the note and not at all when the note failed.
fn pinned_only_when_moved(dir: &Path) -> Result<(), String> {
    let board = crate::fsutil::read_to_string(dir.join("Board.md")).map_err(|e| e.to_string())?;
    let card = crate::fsutil::read_to_string(dir.join("Card.md")).map_err(|e| e.to_string())?;
    if board.contains("[[Card]]") && !card.contains("status: done") {
        return Err(format!("the board pins the card but its note does not say it moved: {card:?}"));
    }
    Ok(())
}

fn move_card(w: &mut World) {
    let plan = Plan { property: Some(("status".to_string(), "done".to_string())), pins: vec![(0, vec!["[[Card]]".to_string()])] };
    w.app.carry_out(Path::new("Card.md"), &plan);
}

fn save_both_buffers(w: &mut World) {
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Card.md"));
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Board.md"));
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, open-note branch: remove `doc.dirty = true;` (the buffer holds the move, is called clean and nothing is saved); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_moving_a_card_between_open_notes_fails_with_an_error, data_035_moving_a_card_between_open_notes_fails_with_a_full_disk, data_035_moving_a_card_between_open_notes_survives_a_crash, make_move_open, move_card);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::carry_out: remove the `return false;` after the toast “so it was not moved” (a card that could not be saved is pinned in the board all the same: `pinned_only_when_moved` fails); for Crash: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_moving_a_card_between_closed_notes_fails_with_an_error, data_035_moving_a_card_between_closed_notes_fails_with_a_full_disk, data_035_moving_a_card_between_closed_notes_survives_a_crash, make_move_closed, move_card);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, disk branch: the `Err(e)` arm returns `Ok(())` and `carry_out` does not toast (remove its `self.toast(...)` “so it was not moved”)
#[test]
fn data_035_moving_a_card_between_closed_notes_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_move_closed, &move_card, "");
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, open-note branch: remove `doc.dirty = true;`
#[test]
fn data_035_moving_a_card_between_open_notes_in_a_read_only_folder_keeps_the_edit_in_the_buffer() {
    read_only_folder(&make_move_open, &move_card, "");
}

fn make_new_board() -> (World, Expect) {
    let starter = crate::app::boards::starter("Board");
    let mut w = world("board-new", &[]);
    w.app.cfg.date_prefix_new_notes = false;
    let mut x = note_expect("new_board", "Board.md", "", &starter);
    x.ok = vec![Vec::new(), plain(starter.as_bytes())];
    x.created = true;
    x.buffered = false;
    x.reopen = made_reopen;
    x.reopened = vec!["absent".to_string(), starter];
    (w, x)
}

/// A window on the folder after a crash: the board is not there, or it is whole.
fn made_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    if !app.vault.as_ref().is_some_and(|v| v.abs(rel).exists()) {
        return Some("absent".to_string());
    }
    app.open(rel, false);
    // (the board is a new note: it has its dates)
    app.notes.get(rel).filter(|d| d.unreadable.is_none()).map(|d| crate::note_props::without_new_dates(d.text.as_str()))
}

fn new_board(w: &mut World) {
    w.app.new_board();
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::new_board: the `Err(e)` arm shows nothing (`Err(_) => {}`): a board that could not be made is not told; for Crash:
// src/note_create.rs, make: write the file with `std::fs::write(&abs, text)` instead of `fsutil::create_new` (the hook sees no rename, and a crash would leave half a board)
three_kinds!(data_035_making_a_board_fails_with_an_error, data_035_making_a_board_fails_with_a_full_disk, data_035_making_a_board_survives_a_crash, make_new_board, new_board);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::new_board: the `Err(e)` arm shows nothing (`Err(_) => {}`)
#[test]
fn data_035_making_a_board_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_new_board, &new_board, "");
}
