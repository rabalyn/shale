//! The commands of the drawing editor, written down once (DRAW-041): name, key, when it can be used and what it does. The keys,
//! the menu and the keymap page read this list, so no key is without an entry. What a command does goes through [`Document`],
//! so it names no file format. The keys of the tools and of the picker, which the toolbar shows, are not in it.

use super::clip::Ask;
use super::{connect, points, straighten, Document, LineColouring};
use crate::i18n::tr;
use crate::keys::Chord;
use eframe::egui::{KeyboardShortcut, Modifiers, Pos2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    Group,
    Ungroup,
    Straighten,
    Style,
    Connect,
    PrevPoint,
    NextPoint,
    AddPoint,
    RemovePoint,
    RemoveBends,
    SelectOnly,
    ToFront,
    ToBack,
    EditText,
    OpenLink,
    SelectAll,
    Fit,
    CablesOff,
    CablesOwn,
    CablesByKind,
    SignalTints,
    UpdateShapes,
    Undo,
    Redo,
}

/// One row of the list: the name on the keymap page and the keys, the first of which the menu shows.
pub struct Row {
    pub label: &'static str,
    pub keys: &'static [&'static str],
}

const fn row(label: &'static str, keys: &'static [&'static str]) -> Row {
    Row { label, keys }
}

impl Command {
    pub const ALL: [Command; 29] = [
        Command::Cut,
        Command::Copy,
        Command::Paste,
        Command::Duplicate,
        Command::Delete,
        Command::Group,
        Command::Ungroup,
        Command::Straighten,
        Command::Style,
        Command::Connect,
        Command::PrevPoint,
        Command::NextPoint,
        Command::AddPoint,
        Command::RemovePoint,
        Command::RemoveBends,
        Command::SelectOnly,
        Command::ToFront,
        Command::ToBack,
        Command::EditText,
        Command::OpenLink,
        Command::SelectAll,
        Command::Fit,
        Command::CablesOff,
        Command::CablesOwn,
        Command::CablesByKind,
        Command::SignalTints,
        Command::UpdateShapes,
        Command::Undo,
        Command::Redo,
    ];

    pub const fn row(self) -> Row {
        match self {
            Command::Cut => row("Shapes: cut", &["Ctrl+X"]),
            Command::Copy => row("Shapes: copy", &["Ctrl+C"]),
            Command::Paste => row("Shapes: paste", &["Ctrl+V"]),
            Command::Duplicate => row("Duplicate", &["Ctrl+D"]),
            Command::Delete => row("Delete shape", &["Delete", "Backspace"]),
            Command::Group => row("Group", &["Ctrl+G"]),
            Command::Ungroup => row("Ungroup", &["Ctrl+Shift+G"]),
            // (no key of its own: the menu of a selection has it)
            Command::Style => row("Style…", &[]),
            Command::Connect => row("Shapes: connect", &["C"]),
            Command::PrevPoint => row("Shapes: previous point", &[","]),
            Command::NextPoint => row("Shapes: next point", &["."]),
            Command::AddPoint => row("Shapes: add a point", &["N"]),
            // (the Delete key while a point is picked, `points::keys`)
            Command::RemovePoint => row("", &[]),
            // (the action `global.remove_bends`)
            Command::RemoveBends => row("", &[]),
            Command::SelectOnly => row("Select only this one", &[]),
            Command::ToFront => row("To front", &[]),
            Command::ToBack => row("To back", &[]),
            Command::EditText => row("Edit text", &["Enter"]),
            Command::OpenLink => row("Open link", &[]),
            Command::SelectAll => row("Shapes: select all", &["Ctrl+A"]),
            Command::Fit => row("Fit to view", &["F"]),
            // (no key of their own: the keymap page has them, with their names, as the actions `global.cable_colours*`)
            Command::CablesOff | Command::CablesOwn | Command::CablesByKind => row("", &[]),
            // (the action `global.straighten_connection`)
            Command::Straighten => row("", &[]),
            // (the action `global.signal_tints`)
            Command::SignalTints => row("", &[]),
            // (the action `global.update_shapes`)
            Command::UpdateShapes => row("", &[]),
            Command::Undo => row("Shapes: undo", &["Ctrl+Z"]),
            Command::Redo => row("Shapes: redo", &["Ctrl+Shift+Z", "Ctrl+Y"]),
        }
    }

    /// What the menu calls it.
    pub fn words(self) -> String {
        match self {
            Command::Cut => tr("menu-cut"),
            Command::Copy => tr("menu-copy"),
            Command::Paste => tr("menu-paste"),
            Command::Duplicate => tr("draw-menu-duplicate"),
            Command::Delete => tr("draw-menu-delete"),
            Command::Group => tr("draw-menu-group"),
            Command::Ungroup => tr("draw-menu-ungroup"),
            Command::Straighten => tr("draw-menu-straighten"),
            Command::Style => tr("draw-menu-style"),
            Command::Connect => tr("draw-menu-connect"),
            Command::PrevPoint => tr("draw-menu-previous-point"),
            Command::NextPoint => tr("draw-menu-next-point"),
            Command::AddPoint => tr("draw-menu-add-point"),
            Command::RemovePoint => tr("draw-menu-remove-point"),
            Command::RemoveBends => tr("draw-menu-remove-bends"),
            Command::SelectOnly => tr("draw-menu-select-only"),
            Command::ToFront => tr("draw-menu-to-front"),
            Command::ToBack => tr("draw-menu-to-back"),
            Command::EditText => tr("draw-menu-edit-text"),
            Command::OpenLink => tr("draw-menu-open-link"),
            Command::SelectAll => tr("menu-select-all"),
            Command::Fit => tr("draw-menu-fit"),
            Command::CablesOff => tr("drawing-cables-off"),
            Command::CablesOwn => tr("drawing-cables-own"),
            Command::CablesByKind => tr("drawing-cables-kind"),
            Command::SignalTints => tr("drawing-signal-tints"),
            Command::UpdateShapes => tr("draw-menu-update-shapes"),
            Command::Undo => tr("draw-menu-undo"),
            Command::Redo => tr("draw-menu-redo"),
        }
    }

    /// Whether the menu shows a tick: the command switches something that is on.
    pub fn checked<D: Document>(self, doc: &D) -> bool {
        self.colouring() == Some(doc.line_colouring()) || (self == Command::SignalTints && doc.signal_tints())
    }

    /// The way of colouring the lines that the command chooses.
    fn colouring(self) -> Option<LineColouring> {
        match self {
            Command::CablesOff => Some(LineColouring::Off),
            Command::CablesOwn => Some(LineColouring::Own),
            Command::CablesByKind => Some(LineColouring::ByKind),
            _ => None,
        }
    }

    /// The keys of the command as egui takes them.
    pub fn shortcuts(self) -> impl Iterator<Item = KeyboardShortcut> {
        self.row().keys.iter().filter_map(|text| Chord::parse(text).ok()).map(|c| {
            let mut mods = Modifiers::NONE;
            for (on, m) in [(c.ctrl, Modifiers::COMMAND), (c.alt, Modifiers::ALT), (c.shift, Modifiers::SHIFT)] {
                if on {
                    mods = mods.plus(m);
                }
            }
            KeyboardShortcut::new(mods, c.key)
        })
    }

    /// Whether the command does something now. `at` is the point of the drawing the menu was opened at, none for a key. A file that
    /// is only shown takes what changes nothing.
    pub fn enabled<D: Document>(self, doc: &D, at: Option<Pos2>) -> bool {
        let selection = &doc.editor().selection;
        if doc.history().is_none() && !matches!(self, Command::Fit | Command::SignalTints) && self.colouring().is_none() {
            return false;
        }
        match self {
            Command::Cut | Command::Copy | Command::Duplicate | Command::Delete | Command::Style | Command::ToFront | Command::ToBack => !selection.is_empty(),
            // what the clipboard holds is asked only when it is pasted
            Command::Paste => true,
            Command::Group => doc.can_group(),
            Command::Ungroup => doc.can_ungroup(),
            Command::Straighten => straighten::why_off(doc).is_none(),
            Command::Connect => connect::why_off(doc).is_none(),
            Command::PrevPoint | Command::NextPoint => points::offered(doc),
            Command::AddPoint => points::can_add(doc),
            Command::RemovePoint => points::can_remove(doc),
            Command::RemoveBends => doc.why_no_bends().is_none(),
            Command::SelectOnly => selection.len() > 1 && at.and_then(|p| doc.hit(p, 6.0 / doc.editor().camera.zoom)).is_some_and(|id| selection.contains(&id) && doc.select_only_changes(&id)),
            Command::EditText => doc.text_to_edit(at).is_some(),
            Command::OpenLink => doc.link_action(at).is_some(),
            Command::SelectAll | Command::Fit => doc.content_bounds().is_some(),
            Command::CablesOff | Command::CablesOwn | Command::CablesByKind | Command::SignalTints => true,
            // the panel says why there is nothing to show; without one there are no libraries
            Command::UpdateShapes => doc.editor().shapes.button.is_some() && doc.editor().shapes.update_off.is_none(),
            Command::Undo => doc.history().is_some_and(|h| h.0),
            Command::Redo => doc.history().is_some_and(|h| h.1),
        }
    }

    /// Whether the menu has the entry at all: "Open link" stands there only for an item with a link.
    pub fn offered<D: Document>(self, doc: &D, at: Option<Pos2>) -> bool {
        match self {
            Command::OpenLink => self.enabled(doc, at),
            Command::Straighten => straighten::offered(doc),
            // with nothing selected only where the ring stands on something to start at
            Command::Connect => !doc.editor().selection.is_empty() || connect::why_off(doc).is_none(),
            Command::PrevPoint | Command::NextPoint | Command::AddPoint => points::offered(doc),
            Command::RemovePoint => points::has_picked(doc),
            Command::RemoveBends => doc.editor().selection.iter().any(|id| doc.is_line(id)),
            _ => true,
        }
    }

    /// The reason to give for a command that is off, if there is one (DRAW-055, DRAW-059).
    pub fn why_off<D: Document>(self, doc: &D) -> Option<String> {
        match self {
            Command::UpdateShapes => doc.editor().shapes.update_off.clone(),
            // said also of a file that is only shown (DRAW-066)
            Command::RemoveBends => doc.why_no_bends(),
            _ if doc.history().is_none() => None,
            Command::Group | Command::Ungroup => doc.fixed_reason(self == Command::Group),
            Command::Straighten => straighten::why_off(doc),
            Command::Connect => connect::why_off(doc),
            _ => None,
        }
    }

    /// Do it, if it does something now.
    pub fn run<D: Document>(self, doc: &mut D, at: Option<Pos2>) {
        if !self.enabled(doc, at) {
            if let Some(why) = self.why_off(doc) {
                doc.editor_mut().said = Some(why);
            }
            return;
        }
        match self {
            Command::Cut => doc.editor_mut().clip = Some((Ask::Cut, at)),
            Command::Copy => doc.editor_mut().clip = Some((Ask::Copy, at)),
            Command::Paste => doc.editor_mut().clip = Some((Ask::Paste(None), at)),
            Command::Duplicate => doc.duplicate_selection(),
            Command::Delete => doc.delete_selection(),
            Command::Group => doc.group_selection(),
            Command::Ungroup => doc.ungroup_selection(),
            Command::Straighten => straighten::run(doc),
            Command::Style => doc.editor_mut().panel_keys.asked = true,
            Command::Connect => connect::open(doc),
            Command::PrevPoint => points::go(doc, false),
            Command::NextPoint => points::go(doc, true),
            Command::AddPoint => points::add(doc),
            Command::RemovePoint => points::remove(doc),
            Command::RemoveBends => doc.remove_bends(),
            Command::SelectOnly => select_only(doc, at),
            Command::ToFront => doc.reorder_selection(true),
            Command::ToBack => doc.reorder_selection(false),
            Command::EditText => {
                if let Some(id) = doc.text_to_edit(at) {
                    doc.edit_text(&id);
                }
            }
            Command::OpenLink => doc.editor_mut().follow = Some(at),
            Command::SelectAll => doc.select_all(),
            Command::Fit => doc.editor_mut().camera.refit(),
            Command::CablesOff => doc.set_line_colouring(LineColouring::Off),
            Command::CablesOwn => doc.set_line_colouring(LineColouring::Own),
            Command::CablesByKind => doc.set_line_colouring(LineColouring::ByKind),
            Command::SignalTints => doc.toggle_signal_tints(),
            Command::UpdateShapes => doc.editor_mut().shapes.update = true,
            Command::Undo => doc.undo(),
            Command::Redo => doc.redo(),
        }
    }
}

/// What a click on a selected thing takes: one level into its group, or else its group or itself alone.
fn select_only<D: Document>(doc: &mut D, at: Option<Pos2>) {
    let tol = 6.0 / doc.editor().camera.zoom;
    let Some(id) = at.and_then(|p| doc.hit(p, tol)) else { return };
    if !doc.enter_selected_group(&id) {
        doc.pick(&id, false);
    }
}
