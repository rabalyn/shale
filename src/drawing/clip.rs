//! The text of the clipboard for drawing elements, as Excalidraw writes and reads it (DRAW-043, DRAW-045): no window, no vault.
//! What is read is hostile: the limits are checked before anything is built, every known field is checked for its kind, and what
//! is left out is counted. (A child module of `drawing`.)

use super::*;
use crate::i18n::{tr, tr_args, tr_count};
use crate::limits::{MAX_PASTE_BYTES, MAX_PASTE_ELEMENTS, MAX_PASTE_PICTURES, MAX_PASTE_POINTS, MAX_PASTE_STRING_BYTES};
use std::collections::{HashMap, HashSet};

pub(super) const SVG: &str = "image/svg+xml";
const RASTER: [&str; 5] = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp"];
const TYPES: [&str; 11] = ["rectangle", "diamond", "ellipse", "arrow", "line", "freedraw", "text", "image", "frame", "magicframe", "embeddable"];
/// Names that are no data in the program that reads them next.
const NEVER: [&str; 3] = ["__proto__", "constructor", "prototype"];

/// Why a text is not pasted at all.
#[derive(Debug, PartialEq)]
pub(super) enum Refusal {
    /// no drawing text
    Other,
    TooLarge,
    Unreadable,
    /// the short form of Excalidraw's programming interface
    Shorthand,
}

impl Refusal {
    pub(super) fn sentence(&self) -> String {
        match self {
            Refusal::Other => tr("draw-paste-nothing"),
            Refusal::TooLarge => tr("draw-clip-too-large"),
            Refusal::Unreadable => tr("draw-paste-unreadable"),
            Refusal::Shorthand => tr("draw-paste-shorthand"),
        }
    }
}

/// What a paste leaves out, counted by kind.
#[derive(Default, Debug, PartialEq)]
pub(super) struct LeftOut {
    pub(super) unknown: usize,
    pub(super) iframes: usize,
    pub(super) unusable: usize,
    pub(super) svg: usize,
    pub(super) pictures: usize,
    pub(super) links: usize,
    /// ends of a line whose connection cannot be read
    pub(super) bindings: usize,
}

impl LeftOut {
    /// One sentence that names everything left out; none when nothing was.
    pub(super) fn message(&self) -> Option<String> {
        let parts = [
            (self.unknown, tr_count("draw-left-unknown", self.unknown)),
            (self.iframes, tr_count("draw-left-iframes", self.iframes)),
            (self.unusable, tr_count("draw-left-unusable", self.unusable)),
            (self.svg, tr_count("draw-left-svg", self.svg)),
            (self.pictures, tr_count("draw-left-pictures", self.pictures)),
            (self.links, tr_count("draw-left-links", self.links)),
            (self.bindings, tr_count("draw-left-bindings", self.bindings)),
        ];
        let list: Vec<String> = parts.into_iter().filter(|(n, _)| *n > 0).map(|(_, words)| words).collect();
        (!list.is_empty()).then(|| tr_args("draw-left-out", &[("list", &list.join(", "))]))
    }
}

pub(super) struct Pasted {
    /// checked, with the ids of the text
    pub(super) elements: Vec<Element>,
    /// the `files` entries of the pictures among them, by id
    pub(super) files: Vec<(String, Value)>,
    pub(super) left_out: LeftOut,
}

/// `details` and `object` of a device say what stands in the vault: they neither leave nor enter a drawing by the clipboard.
pub(super) fn strip_private(e: &mut Element) {
    let Some(ours) = e.extra.get_mut("customData").and_then(|c| c.get_mut("shale")).and_then(Value::as_object_mut) else { return };
    ours.remove("details");
    ours.remove("object");
}

/// The text for `elements` and the `files` entries of their pictures; refused when this Shale would not take it back.
pub(super) fn write(elements: &[Element], files: Map<String, Value>) -> Result<String, Refusal> {
    let value = json!({"type": "excalidraw/clipboard", "elements": elements, "files": files});
    if over_a_limit(&value) {
        return Err(Refusal::TooLarge);
    }
    let text = value.to_string();
    if text.len() > MAX_PASTE_BYTES {
        return Err(Refusal::TooLarge);
    }
    Ok(text)
}

/// Whether the parsed text has more elements, points or pictures, or a longer text, than a paste takes.
fn over_a_limit(value: &Value) -> bool {
    fn long(v: &Value) -> bool {
        match v {
            Value::String(s) => s.len() > MAX_PASTE_STRING_BYTES,
            Value::Array(a) => a.iter().any(long),
            Value::Object(o) => o.iter().any(|(k, v)| k.len() > MAX_PASTE_STRING_BYTES || long(v)),
            _ => false,
        }
    }
    let Some(elements) = value.get("elements").and_then(Value::as_array) else { return false };
    let points: usize = elements.iter().filter_map(|e| e.get("points")?.as_array().map(Vec::len)).sum();
    let pictures = value.get("files").and_then(Value::as_object).map_or(0, Map::len);
    elements.len() > MAX_PASTE_ELEMENTS || points > MAX_PASTE_POINTS || pictures > MAX_PASTE_PICTURES || elements.iter().any(long)
}

/// What `text` says. `kept` is what this Shale remembered beside exactly this text: pictures the text does not carry.
pub(super) fn read(text: &str, kept: &[(String, String)]) -> Result<Pasted, Refusal> {
    if !text.trim_start().starts_with('{') {
        return Err(Refusal::Other);
    }
    if text.len() > MAX_PASTE_BYTES {
        return Err(Refusal::TooLarge);
    }
    let claims = || if text.contains("excalidraw") { Refusal::Unreadable } else { Refusal::Other };
    let mut value: Value = serde_json::from_str(text).map_err(|_| claims())?;
    match value.get("type").and_then(Value::as_str) {
        Some("excalidraw" | "excalidraw/clipboard") => {}
        Some("excalidraw-api/clipboard") => return Err(Refusal::Shorthand),
        _ => return Err(Refusal::Other),
    }
    if over_a_limit(&value) {
        return Err(Refusal::TooLarge);
    }
    let Some(Value::Array(list)) = value.get_mut("elements").map(Value::take) else { return Err(Refusal::Unreadable) };
    let mut left_out = LeftOut::default();
    let mut elements: Vec<Element> = list.into_iter().filter_map(|v| element(v, &mut left_out)).collect();
    let files = take_pictures(&value["files"], kept, &mut elements, &mut left_out);
    free_lost_labels(&mut elements);
    Ok(Pasted { elements, files, left_out })
}

/// One element of the text, checked; counts what is left out. A deleted one is not there for the person, so it is not counted.
fn element(mut v: Value, left_out: &mut LeftOut) -> Option<Element> {
    drop_names(&mut v);
    let Value::Object(mut fields) = v else {
        left_out.unknown += 1;
        return None;
    };
    if fields.get("isDeleted") == Some(&Value::Bool(true)) {
        return None;
    }
    let kind = match fields.get("type").and_then(Value::as_str) {
        Some("iframe") => {
            left_out.iframes += 1;
            return None;
        }
        Some(t) if TYPES.contains(&t) => t.to_string(),
        _ => {
            left_out.unknown += 1;
            return None;
        }
    };
    if fields.get("link").and_then(Value::as_str).is_some_and(|l| !l.is_empty() && !link_stays(l)) {
        left_out.links += 1;
    }
    let bindings = ["startBinding", "endBinding"].iter().filter(|k| fields.get(**k).is_some_and(|v| !binding(v))).count();
    fields.retain(|key, held| fits(key, held));
    segments_within_points(&mut fields);
    fields.entry("id").or_insert_with(|| json!(""));
    // only a line has points; what another element brings under that name is not read
    if !matches!(kind.as_str(), "line" | "arrow" | "freedraw") {
        fields.remove("points");
    }
    if !placed(&kind, &fields) {
        left_out.unusable += 1;
        return None;
    }
    let Ok(mut e) = serde_json::from_value::<Element>(Value::Object(fields)) else {
        left_out.unusable += 1;
        return None;
    };
    left_out.bindings += bindings;
    strip_private(&mut e);
    Some(e)
}

/// A fixed segment of an elbow arrow names one of the segments between its points.
fn segments_within_points(fields: &mut Map<String, Value>) {
    let points = fields.get("points").and_then(Value::as_array).map_or(0, Vec::len) as u64;
    let inside = |s: &Value| s["index"].as_u64().is_some_and(|i| i < points);
    if fields.get("fixedSegments").and_then(Value::as_array).is_some_and(|a| !a.iter().all(inside)) {
        fields.remove("fixedSegments");
    }
}

fn drop_names(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.retain(|k, _| !NEVER.contains(&k.as_str()));
            o.values_mut().for_each(drop_names);
        }
        Value::Array(a) => a.iter_mut().for_each(drop_names),
        _ => {}
    }
}

fn link_stays(link: &str) -> bool {
    let l = link.trim();
    let lower = l.to_ascii_lowercase();
    let web = ["http://", "https://", "mailto:"].iter().any(|s| lower.starts_with(s));
    !l.chars().any(char::is_control) && (web || (l.len() > 4 && l.starts_with("[[") && l.ends_with("]]")))
}

fn number(v: &Value) -> bool {
    v.as_f64().is_some_and(within_reach)
}

fn pair(v: &Value) -> bool {
    v.as_array().is_some_and(|a| a.len() == 2 && a.iter().all(number))
}

fn binding(v: &Value) -> bool {
    let Some(b) = v.as_object() else { return v.is_null() };
    // (Excalidraw writes `null` for the gap of an end that was not moved; it stays `null`)
    let distance = |k: &str| b.get(k).is_none_or(|v| v.is_null() || number(v));
    b.get("elementId").is_some_and(Value::is_string) && distance("focus") && distance("gap") && b.get("fixedPoint").is_none_or(|p| p.is_null() || pair(p))
}

/// Whether a field has the kind Shale and Excalidraw read; one that does not is dropped and has the value of a new element. A
/// field neither reads is kept. Where an element lies is checked by [`placed`].
fn fits(key: &str, v: &Value) -> bool {
    let word = |list: &[&str]| v.as_str().is_some_and(|s| list.contains(&s));
    let size = || v.as_f64().is_some_and(|n| n >= 0.0 && within_reach(n));
    let text_or_null = || v.is_null() || v.is_string();
    match key {
        "id" | "strokeColor" | "backgroundColor" | "text" | "originalText" | "rawText" | "font" | "fileId" | "status" => v.is_string(),
        "strokeSharpness" => word(&["round", "sharp"]),
        "fillStyle" => word(&["hachure", "cross-hatch", "solid", "zigzag"]),
        "strokeStyle" => word(&["solid", "dashed", "dotted"]),
        "textAlign" => word(&["left", "center", "right"]),
        "verticalAlign" => word(&["top", "middle", "bottom"]),
        "strokeWidth" | "roughness" | "fontSize" => size(),
        "opacity" => size() && v.as_f64().is_some_and(|n| n <= 100.0),
        "angle" | "lineHeight" => number(v),
        "seed" | "version" | "versionNonce" | "updated" | "fontFamily" => v.as_u64().is_some(),
        "isDeleted" | "locked" | "autoResize" | "elbowed" | "simulatePressure" => v.is_boolean(),
        "containerId" | "frameId" | "name" | "startArrowhead" | "endArrowhead" => text_or_null(),
        "link" => v.is_null() || v.as_str().is_some_and(link_stays),
        "groupIds" => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        "startBinding" | "endBinding" => binding(v),
        "roundness" => v.is_null() || v.get("type").is_some_and(number),
        "scale" => pair(v),
        "crop" => v.is_null() || v.as_object().is_some_and(|o| o.values().all(number)),
        "pressures" => v.as_array().is_some_and(|a| a.iter().all(number)),
        "lastCommittedPoint" => v.is_null() || pair(v),
        "customData" => v.is_object(),
        "startIsSpecial" | "endIsSpecial" => v.is_null() || v.is_boolean(),
        "fixedSegments" => v.is_null() || v.as_array().is_some_and(|a| a.iter().all(|s| s["index"].is_u64() && pair(&s["start"]) && pair(&s["end"]))),
        // references, in today's and in the old form: they are built anew from the copies
        "boundElements" | "boundElementIds" => false,
        _ => true,
    }
}

/// Whether an element says where it lies and how large it is, all within reach (DRAW-047); a text needs its words.
fn placed(kind: &str, fields: &Map<String, Value>) -> bool {
    let at = |key: &str| fields.get(key).filter(|v| number(v)).and_then(Value::as_f64);
    let (Some(x), Some(y)) = (at("x"), at("y")) else { return false };
    let inside = |dx: f64, dy: f64| within_reach(x + dx) && within_reach(y + dy);
    if matches!(kind, "line" | "arrow" | "freedraw") {
        let least = if kind == "freedraw" { 1 } else { 2 };
        let sizes = ["width", "height"].iter().all(|k| fields.get(*k).is_none_or(number));
        let points = fields.get("points").and_then(Value::as_array);
        return sizes && points.is_some_and(|p| p.len() >= least && p.iter().all(|p| pair(p) && inside(p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0))));
    }
    let (Some(w), Some(h)) = (at("width"), at("height")) else { return false };
    let usable = match kind {
        "text" => fields.contains_key("text"),
        _ => w != 0.0 || h != 0.0,
    };
    usable && inside(w, h)
}

/// The `files` entry of a picture that may be pasted; `Err(true)` for an SVG, `Err(false)` for one that cannot be taken.
fn picture(id: &str, files: &Value, kept: &[(String, String)]) -> Result<Value, bool> {
    let entry = |mime: &str, url: &str, created: u64| json!({"mimeType": mime, "id": id, "dataURL": url, "created": created});
    if let Some((_, url)) = kept.iter().find(|(k, _)| k == id) {
        return Ok(entry(SVG, url, now_ms()));
    }
    let held = &files[id];
    let url = held["dataURL"].as_str().ok_or(false)?;
    let mime = url.strip_prefix("data:").and_then(|u| u.split([';', ',']).next()).ok_or(false)?;
    if mime.to_ascii_lowercase().contains("svg") {
        return Err(true);
    }
    let shown = RASTER.contains(&mime) && pictures::decode_data_url(url).and_then(|b| crate::limits::decode_image(&b)).is_some();
    if !shown {
        return Err(false);
    }
    Ok(entry(mime, url, held["created"].as_u64().unwrap_or_else(now_ms)))
}

/// The entries of the pictures the elements show; an image element whose picture cannot be taken is left out.
fn take_pictures(files: &Value, kept: &[(String, String)], elements: &mut Vec<Element>, left_out: &mut LeftOut) -> Vec<(String, Value)> {
    let mut seen: HashMap<String, Result<(), bool>> = HashMap::new();
    let mut out = Vec::new();
    elements.retain(|e| {
        if e.kind != "image" {
            return true;
        }
        let Some(id) = e.extra.get("fileId").and_then(Value::as_str) else {
            left_out.unusable += 1;
            return false;
        };
        let taken = *seen.entry(id.to_string()).or_insert_with(|| picture(id, files, kept).map(|entry| out.push((id.to_string(), entry))));
        match taken {
            Ok(()) => true,
            Err(true) => {
                left_out.svg += 1;
                false
            }
            Err(false) => {
                left_out.pictures += 1;
                false
            }
        }
    });
    out
}

/// A label whose shape is not pasted, or takes none, stays as a text of its own.
fn free_lost_labels(elements: &mut [Element]) {
    let takes: HashSet<String> = elements.iter().filter(|e| is_labelable(e)).map(|e| e.id.clone()).collect();
    for e in elements.iter_mut() {
        if container_of(e).is_some_and(|c| !takes.contains(&c)) {
            e.extra.insert("containerId".into(), Value::Null);
        }
    }
}
