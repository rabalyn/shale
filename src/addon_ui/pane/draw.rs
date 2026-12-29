//! Draws the reading pane of EXT-123: the title, the header, the thread, the person's part. The bodies are drawn by the reading view
//! (`reader::show`), the one Markdown renderer, so a remote image, a link, an embed or a script obeys the rules and the settings it obeys
//! when the note is opened there. The pane is read-only: of what the reading view asks for, [`allowed`] lets through only what opens
//! something, never what changes the text of a note (a task checkbox, an edit of the properties card, a fold mark, a match of a contact).
//!
//! A ticket can have several hundred articles. The thread is not laid out as a whole: the height of every part is remembered once the
//! part was drawn (a first guess from its lines before), and a part far from the visible part is a space of that height.

use super::thread::{Part, Thread};
use super::PaneUi;
use crate::addon_ui::tree::draw::paint_mark;
use crate::addon_ui::tree::item::StateType;
use crate::app::muted;
use crate::properties_ui::links;
use crate::reader::{self, ReaderAction};
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, vec2, Rect, RichText, Sense, Ui};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How far beyond the visible part a part is still laid out, so that a scroll does not show a gap before the next frame.
const MARGIN: f32 = 400.0;

/// What the heights are valid for: the width and the text size.
type HeightsKey = (u32, u32);

/// The height of each part of the thread once it was laid out.
#[derive(Default)]
pub struct Heights {
    key: Option<HeightsKey>,
    of: Vec<Option<f32>>,
}

impl Heights {
    /// The heights stay for the same width and size, also when a sync changed the note: the part at the same place is about as high, so the
    /// scroll position keeps its meaning. A part that is drawn again is measured again.
    fn reset_for(&mut self, key: HeightsKey, parts: usize) {
        if self.key != Some(key) {
            self.key = Some(key);
            self.of.clear();
        }
        self.of.resize(parts, None);
    }
}

/// What the pane is for.
pub struct Place<'a> {
    /// The key of the view (names the state and the widgets).
    pub key: &'a str,
    /// The name of the item family, for the label of the button ("ticket").
    pub family: &'a str,
    /// The name of the add-on as the page shows it, for the button "Open in <add-on>" (EXT-125).
    pub addon: &'a str,
    pub rel: &'a Path,
    pub thread: &'a Arc<Thread>,
    /// The view is too narrow for the tree beside the pane: there is a Back button.
    pub narrow: bool,
}

/// Whether the pane passes on what the reading view asked for. Everything that opens something does; everything that would write to the
/// note (`ToggleTask`, `SetProperty`, `RemoveProperty`, `AddProperty`, `DeclareType`, `ToggleCallout`), or into the vault for it
/// (`CopyOutside`, `MatchContact`), does not.
pub fn allowed(action: &ReaderAction) -> bool {
    matches!(action, ReaderAction::OpenLink { .. } | ReaderAction::OpenFile(_) | ReaderAction::OpenInProgram(_) | ReaderAction::OpenUrl(_) | ReaderAction::OpenChip(_) | ReaderAction::OpenDay(_))
}

/// What the drawing of a part needs.
struct Env<'a, 'c> {
    vault: &'a Vault,
    rel: &'a Path,
    caches: &'c mut reader::Caches<'a>,
    look: (f32, bool),
    acts: Vec<ReaderAction>,
}

impl Env<'_, '_> {
    /// `text` as the reading view draws it.
    fn markdown(&mut self, ui: &mut Ui, text: &str) {
        if let Some(a) = reader::show(ui, text, self.vault, self.rel, self.caches, self.look, &reader::Extras { body_only: true, ..Default::default() }) {
            self.acts.push(a);
        }
    }
}

/// The first guess at the height of a part: its lines at the line height of the text.
fn guess(lines: usize, base: f32) -> f32 {
    28.0 + lines as f32 * base * 1.5
}

fn header(ui: &mut Ui, env: &mut Env, thread: &Thread, key: &str) {
    if thread.header.is_empty() {
        return;
    }
    egui::Grid::new(("addon-pane-header", key)).num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
        for field in &thread.header {
            crate::text_select::label(ui, egui::Label::new(muted(field.label.clone())));
            ui.horizontal_wrapped(|ui| {
                if let Some(ty) = field.state {
                    // the mark of the tree: the type is not told by colour alone
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    let colour = if matches!(ty, StateType::Open | StateType::Unknown) { theme::palette().text } else { theme::palette().muted };
                    paint_mark(ui, rect.center(), ty, colour);
                    ui.spacing_mut().item_spacing.x = 4.0;
                }
                if let Some(click) = links::show(ui, &field.segments, theme::palette().text, env.vault, env.rel) {
                    env.acts.push(click.into());
                }
            });
            ui.end_row();
        }
    });
}

/// One part of the thread.
fn part(ui: &mut Ui, env: &mut Env, thread: &Thread, i: usize) {
    match thread.parts.get(i) {
        Some(Part::Article { heading, body }) => {
            ui.separator();
            crate::text_select::label(ui, egui::Label::new(RichText::new(heading).strong().color(theme::palette().text_strong)).wrap());
            if !body.is_empty() {
                env.markdown(ui, body);
            }
        }
        Some(Part::Text(text)) => env.markdown(ui, text),
        Some(Part::Plain { text, why }) => {
            ui.separator();
            crate::text_select::label(ui, egui::Label::new(RichText::new(why).color(theme::palette().muted).size(12.0)).wrap());
            // plain text: no Markdown, so nothing in it is a link, an embed or a picture
            crate::text_select::label(ui, egui::Label::new(RichText::new(text)).wrap());
        }
        None => {
            if let Some(mine) = &thread.mine {
                ui.separator();
                crate::text_select::label(ui, egui::Label::new(RichText::new(&mine.heading).strong().color(theme::palette().text_strong)).wrap());
                env.markdown(ui, &mine.text);
            }
        }
    }
}

/// The title, the header and the parts that are near the visible part; the number of parts that were laid out.
fn thread_body(ui: &mut Ui, viewport: Rect, env: &mut Env, thread: &Arc<Thread>, key: &str, heights: &mut Heights) -> usize {
    let top = ui.cursor().min.y;
    crate::text_select::label(ui, egui::Label::new(RichText::new(&thread.title).size(env.look.0 * 1.3).strong().color(theme::palette().text_strong)).wrap());
    if let Some(why) = &thread.unreadable {
        crate::text_select::label(ui, egui::Label::new(RichText::new(format!("This note could not be read ({why}). Shale will not change the file.")).color(theme::palette().muted).size(12.0)).wrap());
        return 0;
    }
    header(ui, env, thread, key);
    let total = thread.parts.len() + usize::from(thread.mine.is_some());
    let width = ui.available_width();
    heights.reset_for((width.to_bits(), env.look.0.to_bits()), total);
    let mut drawn = 0;
    for (i, slot) in heights.of.iter_mut().enumerate() {
        let y = ui.cursor().min.y - top;
        let lines = thread.parts.get(i).map_or_else(|| thread.mine.as_ref().map_or(1, |m| m.text.lines().count() + 1), Part::lines);
        let h = (*slot).unwrap_or_else(|| guess(lines, env.look.0));
        // (while Select all holds, or a selection is made in the item, every part is drawn, so that a copy lacks nothing, TXT-005)
        if (y + h < viewport.min.y - MARGIN || y > viewport.max.y + MARGIN) && !crate::text_select::keeps_all(ui) {
            ui.allocate_space(vec2(width, h));
            continue;
        }
        drawn += 1;
        let laid = ui.push_id(("addon-pane-part", i), |ui| part(ui, env, thread, i));
        *slot = Some(laid.response.rect.height());
    }
    drawn
}

/// What the pane is drawn from and with (EXT-123): the vault's index (read-only), the reading view's caches, the editor's fonts and whether
/// the canvas is dark. The view hands it over; the pane takes nothing else of the window (DEV-126).
pub struct PaneEnv<'a> {
    pub vault: &'a Vault,
    pub scenes: &'a mut reader::SceneCache,
    pub media: &'a crate::media::MediaPlayer,
    pub fonts: &'a crate::fonts::EditorFonts,
    pub dark: bool,
}

/// What the pane asks the window to do; the view carries it out. Nothing in it changes a note.
pub enum PaneAction {
    /// Open the note of the pane in a tab (the button "Open ticket as note").
    AsNote(PathBuf),
    /// Open a web address (the button "Open in <add-on>").
    OpenUrl(String),
    /// What the reading view asked for and `allowed` lets through: it opens something.
    Reader(ReaderAction),
}

/// Draws the pane of `place` in `ui`: the buttons, then the thread in a scroll area of its own. What the person did is returned; nothing is
/// written.
pub fn pane(ui: &mut Ui, env: &mut PaneEnv, state: &mut PaneUi, place: &Place) -> Vec<PaneAction> {
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| pane_inside(ui, env, state, place)).inner
}

/// The buttons above the thread: Back (a narrow view), Open as note and Open in <add-on>. Which of them were pressed.
fn buttons(ui: &mut Ui, place: &Place) -> (bool, bool, bool) {
    let (mut back, mut as_note, mut in_source) = (false, false, false);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if place.narrow && crate::clickable::pointer(ui.button("Back")).clicked() {
            back = true;
        }
        if crate::clickable::pointer(ui.button(format!("Open {} as note", place.family))).clicked() {
            as_note = true;
        }
        if let Some(url) = &place.thread.source_url {
            let r = crate::clickable::pointer(ui.button(format!("Open in {}", place.addon))).on_hover_ui(|ui| {
                ui.label(RichText::new(url).color(theme::palette().link));
                ui.label(RichText::new("Opens in your browser").small().color(theme::palette().muted));
            });
            in_source = r.clicked();
        }
    });
    (back, as_note, in_source)
}

fn pane_inside(ui: &mut Ui, env: &mut PaneEnv, state: &mut PaneUi, place: &Place) -> Vec<PaneAction> {
    let look = (env.fonts.rendered.size, env.dark);
    let (back, as_note, in_source) = buttons(ui, place);
    ui.add_space(4.0);
    let mut caches = reader::Caches { scenes: &mut *env.scenes, media: env.media };
    let mut drawing = Env { vault: env.vault, rel: place.rel, caches: &mut caches, look, acts: Vec::new() };
    // a new item starts at the top; the same note drawn again after a sync keeps where it was
    let fresh = state.shown.as_deref() != Some(place.rel);
    state.shown = Some(place.rel.to_path_buf());
    let mut area = egui::ScrollArea::vertical().id_salt(("addon-pane", place.key)).auto_shrink([false, false]);
    if fresh {
        area = area.vertical_scroll_offset(0.0);
        state.heights = Heights::default();
    }
    let heights = &mut state.heights;
    let drawn = area
        .show_viewport(ui, |ui, viewport| {
            crate::fonts::with_area(ui, &env.fonts.rendered, |ui| {
                // the open item is one thing that Select all and the right-click menu are about (TXT-003)
                let region = egui::Id::unique(("item-text", place.rel));
                crate::text_select::region(ui, region, |ui| thread_body(ui, viewport, &mut drawing, place.thread, place.key, heights))
            })
        })
        .inner;
    #[cfg(test)]
    {
        state.drawn = drawn;
        state.total = place.thread.parts.len() + usize::from(place.thread.mine.is_some());
    }
    #[cfg(not(test))]
    let _ = drawn;
    let acts = std::mem::take(&mut drawing.acts);
    if back {
        state.tree_shown = true;
    }
    let mut out = Vec::new();
    if as_note {
        out.push(PaneAction::AsNote(place.rel.to_path_buf()));
    }
    if let (true, Some(url)) = (in_source, &place.thread.source_url) {
        out.push(PaneAction::OpenUrl(url.clone()));
    }
    out.extend(acts.into_iter().filter(allowed).map(PaneAction::Reader));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::properties::{PropType, Value};

    // spec: EXT-123
    #[test]
    fn ext_123_only_what_opens_something_passes_and_nothing_that_writes() {
        let opens = [
            ReaderAction::OpenLink { target: "A".into(), heading: None, new_tab: false, at: None },
            ReaderAction::OpenFile("a.png".into()),
            ReaderAction::OpenInProgram("a.pdf".into()),
            ReaderAction::OpenUrl("https://example.org".into()),
            ReaderAction::OpenChip("https://example.org".into()),
            ReaderAction::OpenDay(1),
        ];
        assert!(opens.iter().all(allowed));
        let writes = [
            ReaderAction::ToggleTask(3),
            ReaderAction::SetProperty { key: "state".into(), value: Value::Text("x".into()) },
            ReaderAction::RemoveProperty("state".into()),
            ReaderAction::AddProperty { key: "k".into(), ty: PropType::Text },
            ReaderAction::DeclareType { key: "k".into(), ty: PropType::Text },
            ReaderAction::ToggleCallout { offset: 0, to: crate::callout::Fold::Open },
            ReaderAction::AddAttendee { offset: 0 },
            ReaderAction::CopyOutside("x".into()),
            ReaderAction::MatchContact(crate::contacts::matching::Decision::Reject),
        ];
        assert!(writes.iter().all(|a| !allowed(a)));
    }

    #[test]
    fn the_first_guess_grows_with_the_lines() {
        assert!(guess(1, 15.0) < guess(10, 15.0));
        assert!(guess(0, 15.0) > 0.0);
    }
}
