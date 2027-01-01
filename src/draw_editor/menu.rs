//! The right-click menu of the canvas (DRAW-040): opened by a right click, the menu key or Shift+F10, drawn as the rows of the note
//! editor's menu are, with the entries of [`commands`]. It names no file format.

use super::commands::Command;
use super::keys::Openings;
use super::{points, ring, text};
use super::{Change, Document, Editor};
use crate::diagram_canvas::{View, HEADS};
use crate::i18n::tr;
use crate::typed_ahead::After;
use eframe::egui::{self, Id, Key, Modifiers, Pos2, Rect, Ui};

/// The menu that is open.
pub(super) struct Open {
    /// where it stands on the screen
    pos: Pos2,
    /// the point of the drawing it was opened at, none for the keys
    at: Option<Pos2>,
    /// the board when it was opened: a change closes it
    stamp: u64,
    /// no mouse button was down since it was opened
    armed: bool,
    /// the keys opened it: the first entry takes the keyboard
    focus: bool,
    /// what had the keyboard when it was opened
    back: Option<Id>,
}

/// What a chosen entry asks for.
enum Chosen {
    Run(Command),
    Ends(Change),
}

/// The entries of a menu, one list for each part; a part without an entry is left out.
const SELECTION: [&[Command]; 7] = [
    &[Command::Cut, Command::Copy, Command::Paste],
    &[Command::Duplicate, Command::Delete],
    &[Command::Group, Command::Ungroup, Command::SelectOnly],
    &[Command::ToFront, Command::ToBack],
    &[Command::Style, Command::EditText, Command::Connect, Command::Straighten, Command::OpenLink],
    &[Command::PrevPoint, Command::NextPoint, Command::AddPoint, Command::RemovePoint, Command::RemoveBends],
    &[Command::UpdateShapes],
];
const EMPTY: [&[Command]; 6] = [&[Command::Paste, Command::SelectAll], &[Command::Connect], &[Command::Fit], &SWITCHES, &[Command::UpdateShapes], &[Command::Undo, Command::Redo]];
const SHOWN_ONLY: [&[Command]; 2] = [&[Command::Fit], &SWITCHES];
const SWITCHES: [Command; 4] = [Command::CablesOff, Command::CablesOwn, Command::CablesByKind, Command::SignalTints];

/// Whether the menu of the canvas is open.
pub(super) fn is_open(ed: &Editor) -> bool {
    ed.menu.is_some()
}

fn open(ctx: &egui::Context, doc: &mut impl Document, pos: Pos2, at: Option<Pos2>) {
    let stamp = doc.stamp();
    doc.editor_mut().menu = Some(Open { pos, at, stamp, armed: false, focus: at.is_none(), back: ctx.memory(|m| m.focused()) });
    ctx.request_repaint();
}

/// A right click at the screen point `sp`: what is not selected under it is selected first, with its group; a click inside the box
/// of the selection keeps it.
pub(super) fn right_click<D: Document>(doc: &mut D, ui: &Ui, view: &View, sp: Pos2) {
    if doc.editor().editing_text.is_some() {
        doc.commit_text(ui);
    }
    let wp = view.to_world(sp);
    if doc.history().is_some() {
        match doc.hit(wp, 6.0 / doc.editor().camera.zoom) {
            Some(id) if !doc.editor().selection.contains(&id) => doc.pick(&id, false),
            Some(_) => {}
            None if doc.selection_bounds().is_some_and(|b| b.contains(wp)) => {}
            None => doc.clear_selection(),
        }
        // a point of the selected line under the pointer is the one "Remove point" takes (DRAW-066)
        points::click(doc, wp);
    }
    open(ui.ctx(), doc, sp, Some(wp));
}

/// The menu key and Shift+F10 open the menu at the selection, else at the ringed item, else in the middle of the view.
pub(super) fn take_key<D: Document>(doc: &mut D, ui: &Ui) {
    // without the app the keys are read here, in their place among the other presses
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Menu) || i.consume_key(Modifiers::SHIFT, Key::F10)) {
        open_by_key(doc, ui);
    }
}

/// The app takes its menu key, as the person has set it, before any view is drawn, and holds back what was typed after it: so
/// every press of the frame is older, and this is asked when they have acted (DRAW-074).
pub(super) fn take_flag<D: Document>(doc: &mut D, ui: &Ui) {
    if crate::clickable::menu_key::take(ui.ctx()) {
        // what the app kept waits until the first entry has the focus
        crate::typed_ahead::opened(ui.ctx());
        open_by_key(doc, ui);
    }
}

fn open_by_key<D: Document>(doc: &mut D, ui: &Ui) {
    let place = ring::menu_place(doc);
    let canvas = doc.editor().canvas;
    let view = doc.editor().camera.view(canvas);
    let pos = place.map_or(canvas.center(), |p| canvas.clamp(view.to_screen(p)));
    open(ui.ctx(), doc, pos, None);
}

/// Draw the open menu and do what was chosen. It closes on a choice, Escape, a press elsewhere, when the window loses the focus
/// and when the drawing changes under it.
pub(super) fn show<D: Document>(doc: &mut D, ui: &Ui) {
    let Some(mut state) = doc.editor_mut().menu.take() else { return };
    let left = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))));
    if left || doc.stamp() != state.stamp {
        return;
    }
    let ctx = ui.ctx().clone();
    let mut open = true;
    let mut chosen = None;
    let (by_keys, back) = (state.at.is_none(), state.back);
    // The layer given to the popup is the one it is opened from, not its own: egui shows no hover text in a layer with an open
    // popup, and the reason of a greyed entry is one (DRAW-055).
    egui::Popup::new(Id::unique("draw-menu"), ctx.clone(), egui::PopupAnchor::Position(state.pos), ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::LEFT))
        .gap(0.0)
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(200.0);
            chosen = entries(doc, ui, &mut state);
        });
    let mut opened = false;
    match chosen {
        Some(Chosen::Run(c)) => {
            let before = Openings::of(doc.editor());
            c.run(doc, state.at);
            opened = Openings::of(doc.editor()).since(&before);
            ctx.request_repaint();
        }
        Some(Chosen::Ends(change)) => doc.apply(vec![change]),
        None if !open && state.armed => {}
        None => {
            // the click that opened it is over once no button is down
            state.armed |= !ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
            doc.editor_mut().menu = Some(state);
        }
    }
    if by_keys && doc.editor().menu.is_none() {
        give_back(doc, &ctx, back);
    }
    // the keys that follow are for what the entry opened (DRAW-074); said after the focus went back, which is not it
    if opened {
        crate::typed_ahead::opened(&ctx);
    }
}

/// A menu of the keys gives the keyboard back when it closes; when its entry began to type, after that.
fn give_back<D: Document>(doc: &mut D, ctx: &egui::Context, back: Option<Id>) {
    if let Some(id) = doc.editor().editing_text.as_deref().map(text::box_id) {
        doc.editor_mut().ring.typing_in(id);
        return;
    }
    match back {
        Some(back) => ctx.memory_mut(|m| m.request_focus(back)),
        None => doc.editor_mut().take_keys = true,
    }
}

fn entries<D: Document>(doc: &mut D, ui: &mut Ui, state: &mut Open) -> Option<Chosen> {
    let parts: &[&[Command]] = if doc.history().is_none() {
        &SHOWN_ONLY
    } else if doc.editor().selection.is_empty() {
        &EMPTY
    } else {
        &SELECTION
    };
    let mut chosen = None;
    for (n, part) in parts.iter().enumerate() {
        if n > 0 && part.iter().any(|c| c.offered(doc, state.at)) {
            ui.separator();
        }
        for &c in part.iter() {
            if c.offered(doc, state.at) && entry(doc, ui, state, c) {
                chosen = Some(Chosen::Run(c));
            }
        }
    }
    if let Some(change) = line_ends(doc, ui) {
        chosen = Some(Chosen::Ends(change));
    }
    chosen
}

fn entry<D: Document>(doc: &mut D, ui: &mut Ui, state: &mut Open, c: Command) -> bool {
    // "Remove point" is what Delete does while a point is picked
    let keyed = if c == Command::RemovePoint { Command::Delete } else { c };
    // while a point is picked the key takes the point, not the line
    let taken = c == Command::Delete && points::has_picked(doc);
    let key = keyed.shortcuts().next().filter(|_| !taken).map(|s| ui.ctx().format_shortcut(&s)).unwrap_or_default();
    let words = if c.checked(doc) { format!("✓ {}", c.words()) } else { c.words() };
    let button = egui::Button::new(words).shortcut_text(key);
    let mut response = ui.add_enabled(c.enabled(doc, state.at), button);
    if let Some(why) = c.why_off(doc).filter(|_| !response.enabled()) {
        response = response.on_disabled_hover_text(why);
    }
    doc.editor_mut().ui_rects.push(format!("menu:{c:?}"), response.rect);
    if state.focus && response.enabled() {
        response.request_focus();
        state.focus = false;
    }
    response.clicked()
}

/// The words of the arrow heads, by the value the style panel keeps.
fn head_words(head: Option<&str>) -> String {
    match head {
        Some("arrow") => tr("draw-head-arrow"),
        Some("triangle") => tr("draw-head-triangle"),
        Some("triangle_outline") => tr("draw-head-triangle-outline"),
        Some("bar") => tr("draw-head-bar"),
        Some("circle") => tr("draw-head-circle"),
        Some("circle_outline") => tr("draw-head-circle-outline"),
        Some("diamond") => tr("draw-head-diamond"),
        Some("diamond_outline") => tr("draw-head-diamond-outline"),
        _ => tr("draw-head-none"),
    }
}

/// For one line or arrow: what its two ends look like.
fn line_ends<D: Document>(doc: &mut D, ui: &mut Ui) -> Option<Change> {
    if doc.editor().selection.len() != 1 || doc.history().is_none() {
        return None;
    }
    let panel = doc.panel();
    if !panel.line_ends {
        return None;
    }
    ui.separator();
    let start = end_menu(doc, ui, ("start", tr("draw-menu-line-start")), panel.values.start_head);
    let end = end_menu(doc, ui, ("end", tr("draw-menu-line-end")), panel.values.end_head);
    start.map(Change::StartHead).or_else(|| end.map(Change::EndHead))
}

/// The list of heads of one end; the head that was chosen.
fn end_menu(doc: &mut impl Document, ui: &mut Ui, (end, words): (&str, String), now: Option<String>) -> Option<Option<String>> {
    let mut chosen = None;
    let mut rects: Vec<(String, Rect)> = Vec::new();
    let menu = ui.menu_button(words, |ui| {
        for (value, _) in HEADS {
            let b = ui.selectable_label(now.as_deref() == value, head_words(value));
            rects.push((format!("menu:{end}:{}", value.unwrap_or("none")), b.rect));
            if b.clicked() {
                chosen = Some(value.map(str::to_string));
            }
        }
    });
    rects.push((format!("menu:{end}"), menu.response.rect));
    doc.editor_mut().ui_rects.extend(rects);
    chosen
}

/// The menu of a file that is only shown (a read-only canvas), with the keys of the canvas. Returns what to tell the person: a paste
/// is not taken and is answered with the reason (DRAW-043).
pub fn shown_only<D: Document>(doc: &mut D, ui: &mut Ui, canvas: Rect, resp: &egui::Response) -> Option<String> {
    doc.editor_mut().canvas = canvas;
    ring::take_keyboard(doc, resp);
    if resp.secondary_clicked() {
        if let Some(sp) = resp.interact_pointer_pos() {
            let view = doc.editor().camera.view(canvas);
            right_click(doc, ui, &view, sp);
        }
    }
    let mut pasted = false;
    let has_keyboard = resp.has_focus();
    if doc.editor().menu.is_none() && !super::keys::covered(ui.ctx()) && (resp.contains_pointer() || has_keyboard) {
        // one press at a time, and what follows the menu key is the menu's (DRAW-074)
        let ctx = ui.ctx().clone();
        let opened = super::keys::one_press_at_a_time(&ctx, || {
            if has_keyboard {
                ring::keys(doc, ui);
            }
            take_key(doc, ui);
            if doc.editor().menu.is_some() {
                After::Opened
            } else {
                After::GoOn
            }
        });
        if !opened {
            take_flag(doc, ui);
        }
        // a text field that types keeps its paste
        if !super::keys::elsewhere(ui, resp.id) {
            ui.input_mut(|i| {
                i.events.retain(|e| {
                    let paste = matches!(e, egui::Event::Paste(_));
                    pasted |= paste;
                    !paste
                })
            });
        }
    }
    let painter = ui.painter_at(canvas);
    ring::paint(doc, ui, resp, &painter);
    show(doc, ui);
    pasted.then(|| tr("draw-paste-shown-only"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DRAW-041
    #[test]
    fn draw_041_every_command_is_in_a_menu_and_every_key_of_it_is_a_key() {
        let [selection, empty] = [&SELECTION[..], &EMPTY[..]].map(|menu| menu.iter().flat_map(|p| p.iter().copied()).collect::<Vec<Command>>());
        for c in Command::ALL {
            assert!(selection.contains(&c) || empty.contains(&c), "{c:?} has no entry");
            assert_eq!(c.shortcuts().count(), c.row().keys.len(), "a key of {c:?} cannot be read");
        }
        for menu in [selection, empty] {
            assert!(menu.iter().enumerate().all(|(n, c)| !menu[..n].contains(c)), "an entry twice: {menu:?}");
        }
    }
}
