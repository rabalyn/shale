//! The strip below the canvas that names whose shapes the drawing shows, and the window with their notices (SHAPE-111 to SHAPE-113).
//! Who is named is [`crate::shapes::makers`]'s; this only shows it. It has a height of its own below the canvas, so it covers nothing
//! and the drawing keeps its place on the screen when the strip comes or goes.

use super::{Document, Editor};
use crate::diagram_canvas::UiRects;
use crate::i18n::{tr, tr_args};
use crate::shapes::makers::{self, Libraries, Mark, Piece};
use eframe::egui::{self, Ui};

/// What the strip and the window are made from, kept until the file or the libraries change.
#[derive(Default)]
pub struct Credits {
    libraries: Libraries,
    revision: Option<u64>,
    /// the stamp of the file and the revision of the libraries the lines were made from
    made: Option<(u64, Option<u64>)>,
    marks: Vec<Mark>,
    sentence: Vec<Piece>,
    /// while the window is open: what had the keyboard before it
    about: Option<Option<egui::Id>>,
    /// after the window closed: what gets the keyboard again, and after how many frames (a window that was just there
    /// still keeps the keyboard from everything behind it)
    restore: Option<(u8, egui::Id)>,
    /// how often the lines were made
    #[cfg(test)]
    pub builds: u32,
}

impl Editor {
    /// Who made the installed libraries, as the window has it; asked in every frame, taken in only when it changed.
    pub fn set_libraries(&mut self, makers: Option<(&Libraries, u64)>) {
        let revision = makers.map(|(_, r)| r);
        if self.credits.revision != revision {
            self.credits.revision = revision;
            self.credits.libraries = makers.map_or_else(Libraries::default, |(l, _)| l.clone());
        }
    }

    /// Opens the window with the notices; `false` for a file that names nobody, which has no window.
    pub fn show_notices(&mut self, ctx: &egui::Context) -> bool {
        let named = !self.credits.sentence.is_empty();
        if named && self.credits.about.is_none() {
            self.credits.about = Some(ctx.memory(|m| m.focused()));
        }
        named
    }
}

fn refresh<D: Document>(doc: &mut D) {
    let made = (doc.stamp(), doc.editor().credits.revision);
    if doc.editor().credits.made == Some(made) {
        return;
    }
    let mut marks = doc.maker_marks();
    // until the libraries are read, nothing is known of a device whose label names no maker: nothing is said of it yet
    if made.1.is_none() {
        marks.retain(|m| m.maker.is_some());
    }
    let credits = &mut doc.editor_mut().credits;
    credits.sentence = makers::sentence(&makers::list(&marks, &credits.libraries));
    credits.marks = marks;
    credits.made = Some(made);
    #[cfg(test)]
    {
        credits.builds += 1;
    }
}

/// Gives the keyboard back to what had it before the window, when the window is gone long enough.
fn give_back(credits: &mut Credits, ctx: &egui::Context) {
    let Some((wait, id)) = credits.restore.take() else { return };
    if wait == 0 {
        ctx.memory_mut(|m| m.request_focus(id));
    } else {
        credits.restore = Some((wait - 1, id));
    }
    ctx.request_repaint();
}

/// The strip at the bottom of `ui`, at most a third of its height; a longer text scrolls. An address that was clicked is returned.
pub fn strip<D: Document>(doc: &mut D, ui: &mut Ui) -> Option<String> {
    refresh(doc);
    give_back(&mut doc.editor_mut().credits, ui.ctx());
    if doc.editor().credits.sentence.is_empty() {
        doc.editor_mut().credits.about = None;
        return None;
    }
    let most = ui.available_height() / 3.0;
    let id = ui.scope_id().with("shape-makers");
    let ed = doc.editor_mut();
    let mut open = None;
    let mut about = false;
    let shown = egui::Panel::bottom(id).resizable(false).size_range(0.0..=most).show(ui, |ui| {
        // the panel is as high as this was in the frame before, so without a least height it could never grow
        egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for piece in &ed.credits.sentence {
                    match piece {
                        Piece::Text(text) => {
                            ui.label(text);
                        }
                        Piece::Address { shown, url, after } => open = address(ui, &mut ed.ui_rects, "maker", (shown, url.as_deref()), after).or(open.take()),
                    }
                }
                ui.add_space(12.0);
                let button = reach(ui, |ui| ui.link(tr("shapes-about")), "");
                ed.ui_rects.push("makers-about", button.rect);
                about = button.clicked();
            });
        });
    });
    ed.ui_rects.push("makers", shown.response.rect);
    if about {
        ed.show_notices(ui.ctx());
    }
    open
}

/// "(address)" with the punctuation after it, in one row: a row without room for all of it ends before the bracket. An
/// address that was clicked is returned.
fn address(ui: &mut Ui, rects: &mut UiRects, key: &str, (shown, url): (&str, Option<&str>), after: &str) -> Option<String> {
    let whole = egui::WidgetText::from(format!("({shown}{after}")).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let width = whole.size().x + 2.0;
    if width > ui.available_size_before_wrap().x && width <= ui.max_rect().width() {
        ui.end_row();
    }
    let mut open = None;
    rects.push(format!("{key}-open"), ui.label("(").rect);
    let part = match url {
        Some(url) => {
            let link = reach(ui, |ui| ui.link(shown), url);
            if link.clicked() {
                open = Some(url.to_string());
            }
            link
        }
        None => ui.label(shown),
    };
    rects.push(format!("{key}-link"), part.rect);
    rects.push(format!("{key}-close"), ui.label(after).rect);
    open
}

/// A link that the keyboard reaches: it is brought into view when it gets the focus, and the pointer and a hint tell what it is.
fn reach(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> egui::Response, hint: &str) -> egui::Response {
    let response = crate::clickable::pointer(add(ui));
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    if hint.is_empty() {
        response
    } else {
        response.on_hover_text(hint)
    }
}

/// The window with the notice, the source and the address of every library the drawing uses; an address that was clicked is returned.
pub fn notices<D: Document>(doc: &mut D, ui: &mut Ui) -> Option<String> {
    let back = doc.editor().credits.about?;
    refresh(doc);
    let mut open = None;
    let ed = doc.editor_mut();
    let shown = crate::dialog::Dialog::new("shape-makers", tr("shapes-about")).width(480.0).show(ui.ctx(), |ui| {
        let (installed, missing) = makers::noticed(&ed.credits.marks, &ed.credits.libraries);
        for (name, library) in installed {
            ui.strong(name);
            if let Some(notice) = library.notice_in(&crate::i18n::language_tag()) {
                ui.label(notice);
            }
            ui.label(tr_args("shapes-source", &[("source", &library.source)]));
            if let Some(url) = &library.url {
                let link = reach(ui, |ui| ui.link(url), "");
                ed.ui_rects.push("notice-link", link.rect);
                if link.clicked() {
                    open = Some(url.clone());
                }
            }
            ui.add_space(8.0);
        }
        for entry in missing {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let heading = ui.strong(entry.who.name());
                ed.ui_rects.push("notice-missing", heading.rect);
                if let Some(a) = &entry.address {
                    ui.label(" ");
                    open = address(ui, &mut ed.ui_rects, "notice", (&a.shown, a.link.as_deref()), ")").or(open.take());
                }
            });
            if ed.credits.revision.is_some() {
                ui.label(tr("credits-not-installed"));
            }
            ui.add_space(8.0);
        }
    });
    if shown.should_close() {
        ed.credits.about = None;
        ed.credits.restore = back.map(|id| (1, id));
        ui.ctx().request_repaint();
    }
    open
}
