//! Copies of elements (DRAW-043): the one step that Duplicate and paste use, what a copy of the selection puts on the clipboard,
//! and what a paste does to the drawing. (A child module of `drawing`.)

use super::*;
use crate::diagram_canvas::groups;
use crate::draw_editor::Copied;
use crate::i18n::{tr, tr_count};
use crate::limits::{read_capped, MAX_DRAWING_ELEMENTS, MAX_DRAWING_FILE_BYTES, MAX_PASTE_BYTES};
use crate::shapes::board_file::{Ask, BoardFile, Refused};
use crate::vault::Vault;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// How far a paste steps aside when the same thing lies exactly there, and how often at most.
const ASIDE: f32 = 10.0;
const MAX_ASIDE: usize = 100;

#[cfg(test)]
thread_local! {
    pub(super) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts an element looked at, for the test that the work of a copy grows with its size and no faster.
fn step() {
    #[cfg(test)]
    STEPS.set(STEPS.get() + 1);
}

/// Whether a drawing with this many elements, deleted ones too, and a file of this size is one that opens again.
pub(super) fn room(elements: usize, bytes: impl FnOnce() -> Result<usize, String>) -> Result<(), String> {
    if elements > MAX_DRAWING_ELEMENTS || bytes()? > MAX_DRAWING_FILE_BYTES {
        return Err(tr("draw-too-large-to-add"));
    }
    Ok(())
}

/// Copies of `originals`, moved by `by`: ids, groups and seeds of their own. What points from one of them to another (label, arrow
/// end, frame, group) points to the copy; what points elsewhere is emptied.
fn copies(originals: &[Element], by: Vec2, rng: &mut Rng) -> Vec<Element> {
    let ids: Vec<String> = originals.iter().map(|_| new_id(rng)).collect();
    let mut of: HashMap<&str, &str> = HashMap::new();
    for (e, new) in originals.iter().zip(&ids) {
        of.entry(e.id.as_str()).or_insert(new.as_str());
    }
    let mut renames = HashMap::new();
    let mut out = originals.to_vec();
    for (e, new) in out.iter_mut().zip(&ids) {
        e.id = new.clone();
        e.seed = rng.next() % 2_000_000_000;
        e.touch(rng);
        e.x += f64::from(by.x);
        e.y += f64::from(by.y);
        relink(&mut e.extra, &of);
        if let Some(Value::Array(old)) = e.extra.get("groupIds") {
            let old: Vec<String> = old.iter().filter_map(|g| g.as_str().map(str::to_string)).collect();
            let renamed = groups::renamed(&old, &mut renames, || new_id(rng));
            e.extra.insert("groupIds".into(), json!(renamed));
        }
    }
    bind_again(&mut out);
    out
}

/// Point the references of one copy to the copies (`of`: old id to new id).
fn relink(extra: &mut Map<String, Value>, of: &HashMap<&str, &str>) {
    let mapped = |v: &Value| v.as_str().and_then(|old| of.get(old)).map(|new| json!(new));
    for key in ["containerId", "frameId"] {
        if let Some(held) = extra.get_mut(key) {
            *held = mapped(held).unwrap_or(Value::Null);
        }
    }
    for key in ["startBinding", "endBinding"] {
        let Some(binding) = extra.get_mut(key) else { continue };
        match binding.get("elementId").and_then(mapped) {
            Some(new) => binding["elementId"] = new,
            None => *binding = Value::Null,
        }
    }
    if let Some(bound) = extra.get_mut("boundElements") {
        *bound = Value::Null;
    }
    // the place in the order of the drawing it came from
    extra.remove("index");
}

/// The `boundElements` of the copies, from the arrow ends and labels among them: collected by shape, each list written once.
fn bind_again(copies: &mut [Element]) {
    let mut bound: HashMap<String, Vec<Value>> = HashMap::new();
    for e in copies.iter() {
        step();
        let ends = ["startBinding", "endBinding"].iter().filter_map(|key| binding_of(e, key)).map(|(shape, _)| (shape, "arrow"));
        for (shape, kind) in ends.chain(container_of(e).map(|c| (c, "text"))) {
            let list = bound.entry(shape).or_default();
            // an arrow with both ends on one shape is named once
            if list.last().is_none_or(|last| last["id"] != e.id.as_str()) {
                list.push(json!({"id": e.id, "type": kind}));
            }
        }
    }
    for e in copies.iter_mut() {
        step();
        if let Some(list) = bound.remove(&e.id) {
            e.extra.insert("boundElements".into(), Value::Array(list));
        }
    }
}

fn around(elements: &[Element]) -> Rect {
    elements.iter().map(Element::bounds).reduce(Rect::union).unwrap_or(Rect::ZERO)
}

impl DrawingDoc {
    /// The live elements `ids` and their labels, in the order of the file. A label alone is not taken: it goes with its container.
    fn with_labels(&self, ids: &[String]) -> Vec<Element> {
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let wanted = |e: &&Element| {
            step();
            ids.contains(e.id.as_str()) && container_of(e).is_none()
        };
        let picked: HashSet<&str> = self.scene.live().filter(wanted).map(|e| e.id.as_str()).collect();
        self.scene.live().filter(|e| picked.contains(e.id.as_str()) || container_of(e).is_some_and(|c| picked.contains(c.as_str()))).cloned().collect()
    }

    /// Copies of `originals`, moved by `by` as far as the canvas reaches.
    fn copies_of(&mut self, originals: &[Element], by: Vec2) -> Vec<Element> {
        copies(originals, keep_move(around(originals), by), &mut self.rng)
    }

    /// Put `new` on top and select it. The caller has taken the undo step.
    fn put_copies(&mut self, new: Vec<Element>) {
        self.ed.selection = new.iter().filter(|e| container_of(e).is_none()).map(|e| e.id.clone()).collect();
        self.scene.elements.extend(new);
        self.changed();
    }

    /// Refuses when the drawing with `new` elements and `files` entries would not open again.
    fn room_for(&self, new: &[Element], files: &[(String, Value)]) -> Result<(), String> {
        room(self.scene.elements.len() + new.len(), || {
            let mut scene = self.scene_as_closed().into_owned();
            scene.elements.extend_from_slice(new);
            scene.files.extend(files.iter().cloned());
            self.written(&self.without_unused_pastes(Cow::Owned(scene))).map(|text| text.len())
        })
    }

    pub(super) fn duplicate_selection(&mut self) {
        let free = self.free_or_say(&self.ed.selection.clone());
        let originals = self.with_labels(&free);
        if originals.is_empty() {
            return;
        }
        let new = self.copies_of(&originals, Vec2::splat(20.0));
        if let Err(why) = self.room_for(&new, &[]) {
            self.ed.said = Some(why);
            return;
        }
        self.snapshot();
        self.put_copies(new);
    }

    /// The selection as the clipboard takes it; nothing of the drawing changes. The error is a sentence.
    pub(super) fn copy_selection(&self, vault: &Vault) -> Result<Copied, String> {
        let (free, fixed) = self.split_fixed(&self.ed.selection);
        let mut elements = self.with_labels(&free);
        if elements.is_empty() {
            return Err(if fixed.is_empty() { tr("draw-copy-nothing") } else { tr("draw-part-fixed") });
        }
        let ids: HashSet<String> = elements.iter().map(|e| e.id.clone()).collect();
        let taken = elements.iter().filter(|e| container_of(e).is_none()).map(|e| e.id.clone()).collect();
        for e in &mut elements {
            clip::strip_private(e);
            if let Some(frame) = e.extra.get_mut("frameId") {
                if !frame.as_str().is_some_and(|f| ids.contains(f)) {
                    *frame = Value::Null;
                }
            }
        }
        let (files, kept, missing) = self.copied_pictures(vault, &mut elements);
        let text = clip::write(&elements, files).map_err(|r| r.sentence())?;
        // a cut deletes only what a paste of this text brings back
        let back = clip::read(&text, &kept).map_err(|r| r.sentence())?;
        let missing = (missing > 0).then(|| tr_count("draw-copy-pictures-missing", missing));
        let lost = back.left_out.message();
        let here = (!kept.is_empty()).then(|| tr_count("draw-copy-kept-here", kept.len()));
        let cut_stops = missing.clone().or_else(|| lost.clone()).map(|why| format!("{} {why}", tr("draw-cut-not")));
        let parts = (!fixed.is_empty()).then(|| tr("draw-part-fixed"));
        let note = [parts, missing, lost, here].into_iter().flatten().collect::<Vec<_>>().join(" ");
        Ok(Copied { ids: taken, text, kept, cut_stops, note: (!note.is_empty()).then_some(note) })
    }

    /// The `files` of the clipboard text for the pictures among `elements`, the pictures the text does not carry (SVG), and how
    /// many could not be read; an element whose picture is missing is taken out.
    fn copied_pictures(&self, vault: &Vault, elements: &mut Vec<Element>) -> (Map<String, Value>, Vec<(String, String)>, usize) {
        let found: HashMap<String, pictures::Source> = pictures::sources(&self.scene, vault, |t| vault.resolve_media(t, Some(&self.rel))).into_iter().collect();
        let (mut files, mut kept, mut missing) = (Map::new(), Vec::new(), 0);
        elements.retain(|e| {
            if e.kind != "image" {
                return true;
            }
            let Some(id) = e.extra.get("fileId").and_then(Value::as_str) else { return true };
            if files.contains_key(id) || kept.iter().any(|(k, _)| k == id) {
                return true;
            }
            match found.get(id).and_then(address_of) {
                Some((mime, url)) if mime == clip::SVG => kept.push((id.to_string(), url)),
                Some((mime, url)) => {
                    let created = self.scene.files.get(id).and_then(|f| f.get("created")).and_then(Value::as_u64).unwrap_or_else(now_ms);
                    files.insert(id.to_string(), json!({"mimeType": mime, "id": id, "dataURL": url, "created": created}));
                }
                None => {
                    missing += 1;
                    return false;
                }
            }
            true
        });
        (files, kept, missing)
    }

    /// Put what `text` says into the drawing with its middle at `at`, as one step, and select it. `kept` is what this running Shale
    /// remembered beside exactly this text. What was left out is returned as a sentence; the error is a sentence too, and then
    /// nothing changed.
    pub(super) fn paste_text(&mut self, text: &str, kept: &[(String, String)], at: Pos2) -> Result<Option<String>, String> {
        if let Some(why) = self.refuses(Ask::Devices) {
            return Err(if why == Refused::Unreadable { tr("shapes-refused-unreadable") } else { tr("draw-paste-shown-only") });
        }
        let pasted = clip::read(text, kept).map_err(|r| r.sentence())?;
        let left_out = pasted.left_out.message();
        if pasted.elements.is_empty() {
            return Ok(left_out.or_else(|| Some(tr("draw-paste-nothing"))));
        }
        // a plugin drawing keeps pictures as files of the vault, which a paste does not write yet
        if self.plugin_file.is_some() && !pasted.files.is_empty() {
            return Err(tr("draw-paste-no-pictures-here"));
        }
        let mut elements = pasted.elements;
        let files = self.name_pictures(pasted.files, &mut elements);
        let mut by = at - around(&elements).center();
        let first = &elements[0];
        let lies_there = |by: Vec2| {
            let (x, y) = (first.x + f64::from(by.x), first.y + f64::from(by.y));
            self.scene.shown().any(|e| e.kind == first.kind && (e.x - x).abs() < 0.5 && (e.y - y).abs() < 0.5)
        };
        for _ in 0..MAX_ASIDE {
            if !lies_there(by) {
                break;
            }
            by += Vec2::splat(ASIDE);
        }
        let new = self.copies_of(&elements, by);
        self.room_for(&new, &files)?;
        self.snapshot();
        for (id, entry) in files {
            self.pasted_pictures.insert(id.clone());
            self.scene.files.insert(id, entry);
        }
        self.entered = None;
        self.put_copies(new);
        Ok(left_out)
    }

    /// The picture entries a paste has to add; the drawing is not changed. One it has with the same content is used again; one
    /// whose id is taken by other content gets a new id, so a paste never swaps a picture that is there.
    fn name_pictures(&mut self, files: Vec<(String, Value)>, elements: &mut [Element]) -> Vec<(String, Value)> {
        let mut add = Vec::new();
        for (id, mut entry) in files {
            if self.scene.files.get(&id).is_some_and(|there| there.get("dataURL") == entry.get("dataURL")) {
                continue;
            }
            let taken = self.scene.files.contains_key(&id) || self.scene.embedded.iter().any(|(k, _)| *k == id);
            let new = if taken { new_id(&mut self.rng) } else { id.clone() };
            if new != id {
                entry["id"] = json!(new);
                for e in elements.iter_mut().filter(|e| e.extra.get("fileId").and_then(Value::as_str) == Some(id.as_str())) {
                    e.extra.insert("fileId".into(), json!(new));
                }
            }
            add.push((new, entry));
        }
        add
    }

    /// `scene` without the picture entries that a paste added and that no element names: what an undone paste leaves.
    pub(super) fn without_unused_pastes<'a>(&self, scene: Cow<'a, Scene>) -> Cow<'a, Scene> {
        let used: HashSet<&str> = scene.elements.iter().filter_map(|e| e.extra.get("fileId").and_then(Value::as_str)).collect();
        let unused: Vec<String> = self.pasted_pictures.iter().filter(|id| !used.contains(id.as_str()) && scene.files.contains_key(id.as_str())).cloned().collect();
        if unused.is_empty() {
            return scene;
        }
        let mut scene = scene.into_owned();
        scene.files.retain(|id, _| !unused.contains(id));
        Cow::Owned(scene)
    }
}

/// The kind and `data:` address of one picture of the drawing; none when it cannot be read.
fn address_of(source: &pictures::Source) -> Option<(String, String)> {
    match source {
        pictures::Source::Data(url) => Some((url.strip_prefix("data:")?.split([';', ',']).next()?.to_string(), url.clone())),
        pictures::Source::File(abs) => {
            let bytes = read_capped(abs, MAX_PASTE_BYTES as u64).ok()?;
            let svg = abs.extension().is_some_and(|x| x.eq_ignore_ascii_case("svg"));
            let mime = if svg { clip::SVG } else { image::guess_format(&bytes).ok()?.to_mime_type() };
            Some((mime.to_string(), format!("data:{mime};base64,{}", crate::encoding::base64_encode(&bytes))))
        }
    }
}
