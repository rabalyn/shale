//! Copy, cut and paste of the drawing editor (DRAW-043): the clipboard, the order of a cut, and what this running Shale remembers
//! of its last copy. What the text says is the document's matter.

use super::{Document, Tool};
use crate::i18n::tr;
use crate::vault::Vault;
use eframe::egui::{Pos2, Ui};
use std::cell::RefCell;

/// What a key or the menu asked for; done at the end of the frame, where the vault is at hand.
pub enum Ask {
    Copy,
    Cut,
    /// the text a paste key brought; none for the menu, which reads the clipboard
    Paste(Option<String>),
}

/// What a copy of the selection gives.
pub struct Copied {
    /// what the text holds, without the labels, which go with their shapes: a cut deletes these and no other
    pub ids: Vec<String>,
    /// for the clipboard
    pub text: String,
    /// what the text cannot carry, by id: it comes along when exactly this text is pasted in this running Shale
    pub kept: Vec<(String, String)>,
    /// why a cut must not delete
    pub cut_stops: Option<String>,
    /// what to tell the person about a copy
    pub note: Option<String>,
}

/// The system's clipboard. It is kept for as long as the program runs: on some desktops the content goes with its owner.
#[cfg(not(test))]
#[derive(Default)]
struct System(Option<arboard::Clipboard>);

#[cfg(not(test))]
impl System {
    fn open(&mut self) -> Result<&mut arboard::Clipboard, String> {
        if self.0.is_none() {
            self.0 = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        self.0.as_mut().ok_or_else(String::new)
    }

    fn put(&mut self, text: &str) -> Result<(), String> {
        self.open()?.set_text(text).map_err(|e| e.to_string())
    }

    fn get(&mut self) -> Result<String, String> {
        self.open()?.get_text().map_err(|e| e.to_string())
    }
}

/// The clipboard of the tests: no test reaches the system's.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Recorder {
    pub(crate) text: Option<String>,
    /// it takes nothing
    pub(crate) refuses: bool,
    /// what it gives back instead of what it took
    pub(crate) gives: Option<String>,
}

#[cfg(test)]
impl Recorder {
    fn put(&mut self, text: &str) -> Result<(), String> {
        if self.refuses {
            return Err("refused".into());
        }
        self.text = Some(text.to_string());
        Ok(())
    }

    fn get(&mut self) -> Result<String, String> {
        self.gives.clone().or_else(|| self.text.clone()).ok_or_else(|| "empty".into())
    }
}

#[cfg(not(test))]
type Board = System;
#[cfg(test)]
type Board = Recorder;

/// A copied text, and by name what it cannot carry.
type CopiedText = (String, Vec<(String, String)>);

thread_local! {
    static BOARD: RefCell<Board> = RefCell::default();
    /// the last copy of this running Shale: its text and what the text cannot carry
    static LAST: RefCell<Option<CopiedText>> = RefCell::default();
}

#[cfg(test)]
pub(crate) fn test_board<T>(f: impl FnOnce(&mut Recorder) -> T) -> T {
    BOARD.with_borrow_mut(f)
}

/// Do what was asked for; the sentence to tell the person, if there is one.
pub(super) fn run<D: Document>(doc: &mut D, ui: &Ui, vault: &Vault) -> Option<String> {
    let (ask, at) = doc.editor_mut().clip.take()?;
    ui.ctx().request_repaint();
    match ask {
        Ask::Copy => copy(doc, vault, false),
        Ask::Cut => copy(doc, vault, true),
        Ask::Paste(text) => paste(doc, ui, text, at),
    }
}

/// Copy the selection; a cut deletes it only after the clipboard gave the same text back.
fn copy<D: Document>(doc: &mut D, vault: &Vault, cut: bool) -> Option<String> {
    let copied = match doc.copy(vault) {
        Ok(copied) => copied,
        Err(why) => return Some(why),
    };
    if cut && copied.cut_stops.is_some() {
        return copied.cut_stops;
    }
    let written = BOARD.with_borrow_mut(|b| b.put(&copied.text).is_ok() && b.get().is_ok_and(|back| back == copied.text));
    if !written {
        return Some(if cut { tr("draw-cut-failed") } else { tr("draw-copy-failed") });
    }
    LAST.set(Some((copied.text, copied.kept)));
    if cut {
        doc.editor_mut().selection = copied.ids;
        doc.delete_selection();
    }
    copied.note
}

/// Paste at the pointer, or where the menu was opened, else in the middle of the view.
fn paste<D: Document>(doc: &mut D, ui: &Ui, text: Option<String>, at: Option<Pos2>) -> Option<String> {
    let Some(text) = text.or_else(|| BOARD.with_borrow_mut(|b| b.get().ok())) else { return Some(tr("draw-paste-nothing")) };
    let kept = LAST.with_borrow(|last| last.as_ref().filter(|(of, _)| *of == text).map(|(_, kept)| kept.clone())).unwrap_or_default();
    let canvas = doc.editor().canvas;
    let view = doc.editor().camera.view(canvas);
    let at = at.unwrap_or_else(|| {
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas.contains(*p));
        view.to_world(pointer.unwrap_or(canvas.center()))
    });
    match doc.paste(&text, &kept, at) {
        Ok(said) => {
            doc.editor_mut().tool = Tool::Select;
            said
        }
        Err(why) => Some(why),
    }
}
