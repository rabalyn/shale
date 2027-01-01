//! What the panel of a device sends to a drawing (SHAPE-083, SHAPE-091): where its details are, and the name on the shape. (A child
//! module of `drawing`; tests only until the panel, its first caller.) All requests of a step are planned before the first change; they are
//! carried out after the updates and are part of the step's one undo step.

use super::board::read_label;
use super::*;
use crate::shapes::board::{seen, Board, Handle, Link};
use crate::shapes::board_file::{Ask, BoardFile, Edit, Measure, Refused};
use crate::shapes::label::{Label, TextLabel};
use std::collections::HashSet;

/// One change of one element, told by its id: the updates of the step may move the places in the list.
pub(super) enum Change {
    /// the body gets this link
    Link { body: String, link: Link },
    /// the name text gets these words
    Name { text: String, words: String },
}

/// Where the device `handle` is in the devices of the drawing.
fn index_of(board: &Board, handle: &Handle) -> Result<usize, Refused> {
    let devices = board.pages.first().map_or(&[][..], |p| &p.devices);
    devices.iter().position(|d| d.handle == *handle).ok_or(Refused::Gone)
}

/// Whether the label of the body says `link` and nothing else.
fn says(body: &Element, link: &Link) -> bool {
    let Some(Label::Device(label)) = read_label(body) else { return false };
    let (details, object) = Link::keys(Some(link));
    let ours = body.extra.get("customData").and_then(|c| c.get("shale"));
    let held = |key| ours.and_then(|o| o.get(key)).is_some();
    (label.details, label.object) == (details, object.clone()) && held("details") == details.is_some() && held("object") == object.is_some()
}

/// Writes the key of `link` and takes the other one away; every other key stays.
fn write_link(body: &mut Element, link: &Link) {
    let Some(ours) = body.extra.get_mut("customData").and_then(|c| c.get_mut("shale")).and_then(Value::as_object_mut) else { return };
    let (details, object) = Link::keys(Some(link));
    ours.remove("details");
    ours.remove("object");
    if let Some(id) = details {
        ours.insert("details".into(), json!(id.as_hex()));
    }
    if let Some(url) = object {
        ours.insert("object".into(), json!(url.as_str()));
    }
}

/// New words in a name text. Its box gets their width and stays centred when the text is.
fn write_name(e: &mut Element, words: &str, measure: &Measure) {
    let size = e.font_size.unwrap_or(f64::from(crate::shapes::NAME_SIZE)) as f32;
    let width = f64::from(measure(words, size).ceil());
    if e.extra.get("textAlign").and_then(Value::as_str) == Some("center") {
        e.x += (e.width - width) / 2.0;
    }
    e.width = width;
    e.text = Some(words.to_string());
    e.extra.insert("originalText".into(), json!(words));
}

impl DrawingDoc {
    /// The changes the requests of a step make, or why one of them cannot be done. A request for what is there already makes none.
    pub(super) fn plan_sets(&self, edits: &[Edit]) -> Result<Vec<Change>, Refused> {
        if !edits.iter().any(|e| matches!(e, Edit::SetDetails { .. } | Edit::SetName { .. })) {
            return Ok(Vec::new());
        }
        if let Some(why) = self.refuses(Ask::Details) {
            return Err(why);
        }
        let reading = self.reading();
        let element = |id: &str| self.scene.live().find(|e| e.id == id).ok_or(Refused::Gone);
        let mut planned = Vec::new();
        // a second request of one kind for one device would be planned on what the first one has not done yet
        let mut asked = HashSet::new();
        for edit in edits {
            match edit {
                Edit::SetDetails { device, link } => {
                    index_of(&reading.board, device)?;
                    if !asked.insert((device.raw(), false)) {
                        return Err(Refused::Changed);
                    }
                    if !says(element(device.raw())?, link) {
                        planned.push(Change::Link { body: device.raw().to_string(), link: link.clone() });
                    }
                }
                Edit::SetName { device, name } => {
                    let at = index_of(&reading.board, device)?;
                    if !asked.insert((device.raw(), true)) {
                        return Err(Refused::Changed);
                    }
                    let words = seen(name).ok_or(Refused::NotStored(Ask::Details))?;
                    let texts = || reading.parts[at].texts.iter().filter(|t| t.0 == TextLabel::Name).filter_map(|t| element(&t.1).ok());
                    // the text that stands for the name: the first one with something to see, as the board reads it
                    let text = texts().find(|e| e.text.as_deref().and_then(seen).is_some()).or_else(|| texts().next()).ok_or(Refused::Gone)?;
                    if text.text.as_deref() != Some(words.as_str()) {
                        planned.push(Change::Name { text: text.id.clone(), words });
                    }
                }
                Edit::Place { .. } | Edit::Update { .. } => {}
            }
        }
        Ok(planned)
    }

    /// Carries the changes out; the caller has taken the undo snapshot.
    pub(super) fn apply_sets(&mut self, changes: Vec<Change>, measure: &Measure) {
        for change in changes {
            let id = match &change {
                Change::Link { body, .. } => body,
                Change::Name { text, .. } => text,
            };
            let Some(e) = self.scene.elements.iter_mut().find(|e| !e.is_deleted && e.id == *id) else { continue };
            match &change {
                Change::Link { link, .. } => write_link(e, link),
                Change::Name { words, .. } => write_name(e, words, measure),
            }
            e.touch(&mut self.rng);
        }
    }
}
