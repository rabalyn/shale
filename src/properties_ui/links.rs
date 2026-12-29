//! Draw the segments of a property value and say what was clicked (EDIT-218). It needs a vault (does a
//! note exist) and the note the value is in (the place a relative link starts from) and nothing of the reading
//! view, so the card, the folded line and the properties of an add-on's ticket view use the same one.

use crate::properties::Segment;
use crate::reader::ReaderAction;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Color32, RichText, Ui};
use std::path::Path;

/// What a click on a link of a value asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// open the note, at the heading; a new tab for Ctrl or the middle button (EDIT-064)
    Note { target: String, heading: Option<String>, new_tab: bool },
    /// open the address through the opener, which checks it
    Url(String),
}

impl From<Click> for ReaderAction {
    fn from(c: Click) -> ReaderAction {
        match c {
            Click::Note { target, heading, new_tab } => ReaderAction::OpenLink { target, heading, new_tab, at: None },
            Click::Url(url) => ReaderAction::OpenUrl(url),
        }
    }
}

/// Draw `segments` one after the other in the layout of `ui` (wrapping when it is a wrapped one): text in
/// `text`, a note in the link colour (in the colour of a broken link when `from` finds no such note, as in a body,
/// where a click makes it), a web address in the link colour. The link that was clicked, if any.
pub fn show(ui: &mut Ui, segments: &[Segment], text: Color32, vault: &Vault, from: &Path) -> Option<Click> {
    let mut clicked = None;
    // the pieces of one value join as one text; the gap before the first stays what the caller left
    let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
    for s in segments {
        match s {
            Segment::Text(t) => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(t).color(text)));
            }
            Segment::Note { label, target, heading } => {
                let ok = vault.exists(target, Some(from));
                let colour = if ok { theme::palette().link } else { theme::palette().link_missing };
                let r = crate::clickable::clickable(ui, egui::Label::new(RichText::new(label).color(colour)));
                crate::text_select::gather(ui.ctx(), r.rect, None, label);
                let tip = if ok { format!("Open “{target}”") } else { format!("Create note “{target}”") };
                let r = r.on_hover_ui(|ui| {
                    ui.label(RichText::new(tip).color(colour));
                    if let Some(h) = vault.link_hint(target, Some(from)) {
                        ui.label(RichText::new(&h).small().color(theme::palette().text));
                    }
                });
                if r.clicked() || r.middle_clicked() {
                    let new_tab = r.middle_clicked() || ui.input(|i| i.modifiers.command);
                    clicked = Some(Click::Note { target: target.clone(), heading: heading.clone(), new_tab });
                }
            }
            Segment::Url { label, url } => {
                let r = crate::clickable::clickable(ui, egui::Label::new(RichText::new(label).color(theme::palette().link)));
                crate::text_select::gather(ui.ctx(), r.rect, None, label);
                let r = r.on_hover_ui(|ui| {
                    ui.label(RichText::new(url).color(theme::palette().link));
                    ui.label(RichText::new("Opens in your browser").small().color(theme::palette().muted));
                });
                if r.clicked() || r.middle_clicked() {
                    clicked = Some(Click::Url(url.clone()));
                }
            }
        }
    }
    ui.spacing_mut().item_spacing.x = gap;
    clicked
}
