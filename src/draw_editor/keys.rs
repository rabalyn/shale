//! The keys of the drawing editor, taken while the canvas has the pointer or the keyboard.

use super::clip::{self, Ask};
use super::commands::Command;
use super::{library, menu, nudge, place, points, ring, text, Document, Editor, Tool};
use crate::typed_ahead::After;
use crate::vault::Vault;
use eframe::egui::{self, Key, Ui};

const TOOL_KEYS: [(Key, Tool); 20] = [
    (Key::Num1, Tool::Hand),
    (Key::H, Tool::Hand),
    (Key::Num2, Tool::Select),
    (Key::V, Tool::Select),
    (Key::Num3, Tool::Rectangle),
    (Key::R, Tool::Rectangle),
    (Key::Num4, Tool::Diamond),
    (Key::D, Tool::Diamond),
    (Key::Num5, Tool::Ellipse),
    (Key::O, Tool::Ellipse),
    (Key::Num6, Tool::Arrow),
    (Key::A, Tool::Arrow),
    (Key::Num7, Tool::Line),
    (Key::L, Tool::Line),
    (Key::Num8, Tool::Draw),
    (Key::P, Tool::Draw),
    (Key::Num9, Tool::Text),
    (Key::T, Tool::Text),
    (Key::Num0, Tool::Eraser),
    (Key::E, Tool::Eraser),
];

/// Whether a widget other than the canvas `canvas` has the keyboard: a field that types, or a button or card whose Enter and
/// Space are its own (UX-002). The canvas with the keyboard is no such widget.
pub(super) fn elsewhere(ui: &Ui, canvas: egui::Id) -> bool {
    ui.memory(|m| m.focused()).is_some_and(|f| f != canvas)
}

/// What a key can open that takes the keyboard (DRAW-074): a press that opened one of these ends the canvas's turn.
pub(super) struct Openings {
    editing: Option<String>,
    /// the menu, the connect list, the picker, the update preview, a link that is followed, the style panel
    asked: [bool; 6],
}

impl Openings {
    pub(super) fn of(ed: &Editor) -> Openings {
        let asked = [ed.menu.is_some(), ed.connect.is_some(), ed.shapes.pick, ed.shapes.update, ed.follow.is_some(), ed.panel_keys.asked];
        Openings { editing: ed.editing_text.clone(), asked }
    }

    /// Whether something is open or asked for now that was not `before`.
    pub(super) fn since(&self, before: &Openings) -> bool {
        (self.editing.is_some() && self.editing != before.editing) || self.asked.iter().zip(before.asked).any(|(now, was)| *now && !was)
    }
}

/// The keys, when they are the canvas's: nothing types, no menu of the canvas is open, and the pointer is over it, or it has the
/// keyboard, or the document was just made and no press, dialog or menu came since (DRAW-036).
pub(super) fn keyboard_of_canvas<D: Document>(doc: &mut D, ui: &mut Ui, resp: &egui::Response, typing: bool, vault: &Vault) {
    // a held key's change ends before anything else of this frame is done
    nudge::follow(doc, ui, resp);
    let ed = doc.editor_mut();
    // (`take_keys` stays: the same drawing may be open where the keys are, and the person may come back)
    if ed.keys_elsewhere {
        return;
    }
    ed.take_keys &= !ui.input(|i| i.pointer.any_pressed());
    if ed.menu.is_some() || ed.connect.is_some() {
        return;
    }
    let ringed = resp.has_focus() || ed.take_keys;
    // neither the focus nor the pointer gives keys to what a dialog or a popup covers: an Esc closes the open list only
    if !typing && !covered(ui.ctx()) && (resp.contains_pointer() || ringed) {
        let ctx = ui.ctx().clone();
        // one press at a time, in the order they were pressed (DRAW-074)
        let opened = one_press_at_a_time(&ctx, || keyboard(doc, ui, ringed, vault));
        // a release after the last press is shown to no press
        if ringed {
            ring::let_go(doc, ui, false);
        }
        if !opened {
            menu::take_flag(doc, ui);
        }
    }
}

/// `act` for each press in the order pressed (DRAW-074). When one opened something, the presses of Esc that are still in the
/// input are older than it and have acted: they would close it, so they are taken out. Says whether one opened something.
pub(super) fn one_press_at_a_time(ctx: &egui::Context, mut act: impl FnMut() -> After) -> bool {
    let mut opened = false;
    crate::typed_ahead::in_order(ctx, || {
        let after = act();
        opened |= matches!(after, After::Opened);
        after
    });
    if opened {
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Escape, pressed: true, .. })));
    }
    opened
}

/// Whether a dialog or a popup is open over the canvas.
pub(super) fn covered(ctx: &egui::Context) -> bool {
    crate::overlay::any_open(ctx) || egui::Popup::is_any_open(ctx)
}

/// The keys of one press. `ringed`: the ring's keys too, which a canvas that only has the pointer over it does not take
/// (DRAW-069).
fn keyboard<D: Document>(doc: &mut D, ui: &mut Ui, ringed: bool, vault: &Vault) -> After {
    // another key than the held one ends its step before it acts
    nudge::interrupted(doc, ui);
    let before = Openings::of(doc.editor());
    act(doc, ui, ringed);
    // copy, cut and paste are done with their own press, not after what follows it
    if let Some(said) = clip::run(doc, ui, vault) {
        doc.editor_mut().said = Some(said);
    }
    if Openings::of(doc.editor()).since(&before) {
        After::Opened
    } else {
        After::GoOn
    }
}

fn act<D: Document>(doc: &mut D, ui: &mut Ui, ringed: bool) {
    let mut command = None;
    let mut tool = None;
    let mut pick = false;
    let offered = doc.editor().shapes.button.is_some();
    let mut clip = None;
    ui.input_mut(|i| {
        // the window turns the keys of cut, copy and paste into events of their own
        i.events.retain(|e| {
            let ask = match e {
                egui::Event::Cut => Ask::Cut,
                egui::Event::Copy => Ask::Copy,
                egui::Event::Paste(text) => Ask::Paste(Some(text.clone())),
                _ => return true,
            };
            clip = Some(ask);
            false
        });
        command = consume_command(i);
        if command.is_none() && !i.modifiers.command && !i.modifiers.alt {
            pick = offered && i.consume_key(egui::Modifiers::NONE, library::PICKER_KEY);
            if !pick {
                tool = TOOL_KEYS.into_iter().rev().find(|(k, _)| i.key_pressed(*k)).map(|(_, t)| t);
            }
        }
    });
    if pick {
        doc.editor_mut().shapes.pick = true;
        ui.ctx().request_repaint();
    }
    if let Some(c) = command {
        c.run(doc, None);
    }
    // a file that is only shown has nothing to copy or cut; a paste into it is answered with the reason
    if let Some(ask) = clip.filter(|ask| matches!(ask, Ask::Paste(_)) || doc.history().is_some()) {
        doc.editor_mut().clip = Some((ask, None));
    }
    if let Some(t) = tool {
        doc.editor_mut().tool = t;
    }
    // a picked point takes Delete and Esc before the selection does
    points::keys(doc, ui);
    // then the chosen tool and the ring, before the keys that are pressed without regard to where it is
    if ringed {
        place::enter(doc, ui);
        ring::keys(doc, ui);
    }
    for c in Command::ALL {
        if ui.input(|i| c.shortcuts().any(|s| s.modifiers.is_none() && pressed_bare(i, s.logical_key))) {
            c.run(doc, None);
        }
    }
    menu::take_key(doc, ui);
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        doc.clear_selection();
        doc.editor_mut().tool = Tool::Select;
    }
    if let Some(id) = doc.editor().editing_text.as_deref().map(text::box_id) {
        doc.editor_mut().ring.typing_in(id);
    }
}

/// Whether the key of a command without a modifier was pressed. Delete and Enter work with one held too; a letter or a sign
/// with Ctrl, Cmd or Alt is another key, one of the app's.
fn pressed_bare(i: &egui::InputState, key: Key) -> bool {
    let held = i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt;
    i.key_pressed(key) && (!held || matches!(key, Key::Delete | Key::Backspace | Key::Enter))
}

/// The first command whose key with a modifier was pressed. Those with Shift are asked first, for egui takes a key with Shift as
/// the key without it too.
fn consume_command(i: &mut egui::InputState) -> Option<Command> {
    for shifted in [true, false] {
        for c in Command::ALL {
            for s in c.shortcuts().filter(|s| !s.modifiers.is_none() && s.modifiers.shift == shifted) {
                if i.consume_shortcut(&s) {
                    return Some(c);
                }
            }
        }
    }
    None
}
