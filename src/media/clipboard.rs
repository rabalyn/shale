//! "What is on the clipboard" (MEDIA-033): the one step that a paste of the note editor, a mail, a chat box and a social post share. The list of
//! files comes first, then a picture, then the text.
//!
//! egui-winit takes the press of Ctrl+V and hands on `Paste(text)` or `PasteImage`, and **nothing** when the clipboard holds neither (files
//! only). The release of the key still arrives, so [`Watch::arrive`] takes a release without a seen press, after a held Ctrl or Cmd, as a paste
//! that nobody answered. It runs before any widget (the window's raw input hook). What it finds it offers to the widgets of the frame: the one
//! that has the cursor takes it with [`claim`] or [`claim_files`], and [`end_frame`] says when nobody did.

use super::paste_in::Request;
use eframe::egui::{self, ColorImage, Context, Event, Id, Key, RawInput, Rect};
use std::path::PathBuf;
use std::sync::Arc;

/// Where the clipboard's files and picture come from. Text comes with egui's events.
#[derive(Clone, Copy)]
pub struct Reader {
    pub files: fn() -> Vec<PathBuf>,
    pub picture: fn() -> Option<Result<ColorImage, String>>,
}

impl Reader {
    pub fn system() -> Reader {
        Reader { files: system_files, picture: super::clipboard_image }
    }

    /// An empty clipboard: what a test's window has.
    #[cfg(test)]
    pub fn none() -> Reader {
        Reader { files: Vec::new, picture: || None }
    }
}

fn system_files() -> Vec<PathBuf> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get().file_list().ok()).unwrap_or_default()
}

/// The files that the GNOME file manager's "copy" puts on the clipboard **as text** (`x-special/nautilus-clipboard`, `copy` or `cut`, then one
/// `file://` address a line). None for any other text.
pub fn nautilus_files(text: &str) -> Option<Vec<PathBuf>> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next()? != "x-special/nautilus-clipboard" || !matches!(lines.next()?, "copy" | "cut") {
        return None;
    }
    let files: Option<Vec<PathBuf>> = lines.map(super::file_uri_path).collect();
    files.filter(|f| !f.is_empty())
}

/// What a paste of this frame offers to the widgets.
#[derive(Clone, Default)]
struct Offer {
    files: Vec<PathBuf>,
    /// egui also handed on a paste event: whoever does not take the files still gets that
    had_event: bool,
    taken: bool,
}

fn offer_id() -> Id {
    Id::unique("shale-paste-offer")
}

fn requests_id() -> Id {
    Id::unique("shale-paste-requests")
}

fn asked_id() -> Id {
    Id::unique("shale-paste-asked")
}

/// Ask for a paste as Ctrl+V does (a menu's Paste, vim's `p`): egui answers in the next frame, and a mark says that an answer is due even when
/// there is no event.
pub fn request_paste(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(asked_id(), true));
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    ctx.request_repaint();
}

/// What the raw input of the frames said about a paste key that egui-winit swallowed.
#[derive(Default)]
pub struct Watch {
    /// Ctrl or Cmd (Shift for Insert) was held and nothing but the paste key followed
    armed: bool,
    armed_shift: bool,
    /// the press of the paste key was seen, so it was not swallowed
    down: bool,
    /// a paste event came for the press
    answered: bool,
}

const NOTHING: &str = "There is nothing on the clipboard that can be pasted here. A file that has no path of its own (an attachment in another program) cannot be pasted: save it first.";

impl Watch {
    /// Look at the frame's input before any widget does. Returns a message to show, and offers files to the widgets.
    pub fn arrive(&mut self, ctx: &Context, raw: &mut RawInput, reader: &Reader) -> Option<String> {
        let asked = ctx.data_mut(|d| d.remove_temp::<bool>(asked_id())).unwrap_or(false);
        let (mut had_event, mut swallowed) = (false, false);
        let mut text = None;
        for e in &raw.events {
            match e {
                Event::ModifiersChanged(m) => {
                    self.armed |= m.command;
                    self.armed_shift |= m.shift;
                }
                Event::Paste(t) if !t.is_empty() => {
                    (had_event, self.answered) = (true, true);
                    text = Some(t.clone());
                }
                Event::PasteImage(_) => (had_event, self.answered) = (true, true),
                Event::Key { key: key @ (Key::V | Key::Insert | Key::Paste), pressed, modifiers, .. } => {
                    if *pressed {
                        self.down = true;
                    } else {
                        let held = match key {
                            Key::Insert => (self.armed_shift || modifiers.shift) && cfg!(windows),
                            Key::Paste => true,
                            _ => self.armed || modifiers.command,
                        };
                        swallowed |= !self.down && !self.answered && held;
                        (self.down, self.answered) = (false, false);
                    }
                }
                Event::Key { pressed: true, .. } | Event::Text(_) => (self.armed, self.armed_shift) = (false, false),
                Event::WindowFocused(false) => *self = Watch::default(),
                _ => {}
            }
        }
        if !(had_event || swallowed || asked) {
            return None;
        }
        let mut files = (reader.files)();
        if files.is_empty() {
            files = text.as_deref().and_then(nautilus_files).unwrap_or_default();
        }
        if !files.is_empty() {
            ctx.data_mut(|d| d.insert_temp(offer_id(), Offer { files, had_event, taken: false }));
            return None;
        }
        if had_event {
            return None;
        }
        match (reader.picture)() {
            Some(Ok(img)) => {
                raw.events.push(Event::PasteImage(Arc::new(img)));
                None
            }
            Some(Err(e)) => Some(format!("Could not paste the picture: {e}")),
            None => Some(NOTHING.into()),
        }
    }
}

/// Offer files as a paste would: for tests of the widgets that take them.
#[cfg(test)]
pub fn offer(ctx: &Context, files: Vec<PathBuf>, had_event: bool) {
    ctx.data_mut(|d| d.insert_temp(offer_id(), Offer { files, had_event, taken: false }));
}

/// The pasted files, when there are any: the caller takes them, and the paste events that came with them are dropped.
pub fn claim_files(ctx: &Context) -> Option<Vec<PathBuf>> {
    let files = ctx.data_mut(|d| {
        let mut o = d.get_temp::<Offer>(offer_id())?;
        if o.taken {
            return None;
        }
        o.taken = true;
        let files = o.files.clone();
        d.insert_temp(offer_id(), o);
        Some(files)
    })?;
    ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Paste(_) | Event::PasteImage(_))));
    Some(files)
}

/// What a widget that takes files and pictures gets.
pub enum Claim {
    Files(Vec<PathBuf>),
    Pictures(Vec<Result<Arc<ColorImage>, String>>),
}

/// The pasted files, or else the pasted pictures: a clipboard picture, or a pasted text that is only an `<img>` tag while the clipboard holds a
/// picture (a picture copied in a browser). A text paste is left alone.
pub fn claim(ctx: &Context, picture: impl Fn() -> Option<Result<ColorImage, String>>) -> Option<Claim> {
    if let Some(files) = claim_files(ctx) {
        return Some(Claim::Files(files));
    }
    let mut out = vec![];
    ctx.input_mut(|i| {
        i.events.retain(|e| match e {
            Event::PasteImage(img) => {
                out.push(Ok(img.clone()));
                false
            }
            Event::Paste(t) if super::is_lone_img_tag(t) => match picture() {
                Some(img) => {
                    out.push(img.map(Arc::new));
                    false
                }
                None => true,
            },
            _ => true,
        });
    });
    (!out.is_empty()).then_some(Claim::Pictures(out))
}

/// Whether the keyboard is inside `rect` or nowhere: a paste then belongs to the window drawn there.
pub fn focus_in(ctx: &Context, rect: Rect) -> bool {
    ctx.memory(|m| m.focused()).is_none_or(|id| ctx.read_response(id).is_some_and(|r| rect.contains(r.rect.center())))
}

/// The files that nobody took, at the end of the frame: a message when they would have vanished without a word.
pub fn end_frame(ctx: &Context) -> Option<String> {
    let o = ctx.data_mut(|d| d.remove_temp::<Offer>(offer_id()))?;
    (!o.taken && !o.had_event).then(|| "Files can be pasted into a note, a mail, a chat message or a post: click into one first.".into())
}

/// Hand over a paste to be copied into the vault and put where it belongs.
pub fn submit(ctx: &Context, request: Request) {
    ctx.data_mut(|d| {
        let mut all = d.get_temp::<Vec<Request>>(requests_id()).unwrap_or_default();
        all.push(request);
        d.insert_temp(requests_id(), all);
    });
    ctx.request_repaint();
}

/// The pastes handed over since the last call.
pub fn take_requests(ctx: &Context) -> Vec<Request> {
    ctx.data_mut(|d| d.remove_temp::<Vec<Request>>(requests_id())).unwrap_or_default()
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
