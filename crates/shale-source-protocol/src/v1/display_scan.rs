//! The count of a display list before serde builds it (#1438, EXT-348, EXT-360): [`DisplayPage::parse`](super::DisplayPage::parse) used to check the limits only after
//! serde had made the whole page, so 64 MiB of tiny path commands (`"Z",` is 4 bytes on the wire and 56 in memory) could grow to about a gigabyte before the first limit
//! was looked at. The scan reads the bytes once, keeps a small stack and a few counters, allocates nothing for the document, and refuses a list **before** any value is made
//! when it holds more items, path commands, parts of an item or parts of the page than the limits allow, or a paint that is not a colour or a gradient (a [`super::Paint`] is
//! read by serde from a buffer of the whole value, which a hostile array would make large).
//!
//! The scan follows only the places that make a vector or a buffer: `items`, `layers`, a path's `cmds`, `stroke.dash`, an item's `paths`, `texts`, `ports` and `edge.waypoints`,
//! a text's `runs`, and the paints. What it does not know it counts no further (unknown fields are skipped by serde without a value). The limits are the ones of the checks
//! of [`DisplayPage::validate_with`](super::DisplayPage::validate_with) and the messages say the same; one more limit is new, [`MAX_DISPLAY_PARTS`]. A list that is not JSON is
//! left to serde, which refuses it with its own message. Valid pages pass unchanged.

use super::display_list::{DisplayLimits, MAX_DASH, MAX_DISPLAY_LAYERS, MAX_ITEM_PARTS};
use crate::validate::{fail, ValidationError};

/// The most paths, texts, runs, ports and waypoints all items of one page may have together: with 1,000 per item and 20,000 items they would be 100 million, a page of
/// about 100 million small structures. A page of this size is not a diagram anyone draws; it is refused by [`scan`] (EXT-360).
pub const MAX_DISPLAY_PARTS: usize = 1_000_000;

/// How deep the scan follows the brackets; serde_json refuses a list deeper than 128 itself, and a display list is about 8 deep.
const MAX_NESTING: usize = 100;
/// The most keys of a gradient paint (`color`, `to`, `direction` and a few unknown ones).
const MAX_PAINT_KEYS: usize = 16;

/// What a bracket of the list is, by its place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ctx {
    Other,
    Root,
    Layers,
    Items,
    Item,
    Paths,
    Path,
    Cmds,
    Texts,
    Text,
    Runs,
    Run,
    Ports,
    Edge,
    /// A layer, a port, a picture, an end of an edge: small structs, which are objects as well.
    Small,
    Waypoints,
    Stroke,
    Dash,
    /// The value of a paint field: a string or an object of strings.
    Paint,
}

impl Ctx {
    /// The kind of the value under `key` of an object of this kind.
    fn under(self, key: &str) -> Ctx {
        match (self, key) {
            (Ctx::Root, "items") => Ctx::Items,
            (Ctx::Root, "layers") => Ctx::Layers,
            (Ctx::Root, "background") | (Ctx::Path, "fill") | (Ctx::Stroke, "paint") | (Ctx::Text, "background") | (Ctx::Run, "paint") => Ctx::Paint,
            (Ctx::Item, "paths") => Ctx::Paths,
            (Ctx::Item, "texts") => Ctx::Texts,
            (Ctx::Item, "ports") => Ctx::Ports,
            (Ctx::Item, "edge") => Ctx::Edge,
            (Ctx::Item, "picture") | (Ctx::Edge, "from") | (Ctx::Edge, "to") => Ctx::Small,
            (Ctx::Edge, "waypoints") => Ctx::Waypoints,
            (Ctx::Path, "cmds") => Ctx::Cmds,
            (Ctx::Path, "stroke") => Ctx::Stroke,
            (Ctx::Stroke, "dash") => Ctx::Dash,
            (Ctx::Text, "runs") => Ctx::Runs,
            _ => Ctx::Other,
        }
    }

    /// The kind of an element of an array of this kind.
    fn element(self) -> Ctx {
        match self {
            Ctx::Items => Ctx::Item,
            Ctx::Paths => Ctx::Path,
            Ctx::Texts => Ctx::Text,
            Ctx::Runs => Ctx::Run,
            Ctx::Layers | Ctx::Ports => Ctx::Small,
            _ => Ctx::Other,
        }
    }

    /// Whether the value of this kind is a struct of the list. serde reads a struct from a JSON array of its fields as well, in order, and the fields hold the vectors the scan counts:
    /// a struct written as an array is refused wherever an object is expected, so no count is bypassed.
    fn is_struct(self) -> bool {
        matches!(self, Ctx::Root | Ctx::Item | Ctx::Path | Ctx::Text | Ctx::Run | Ctx::Edge | Ctx::Stroke | Ctx::Small)
    }

    /// Whether the elements of an array of this kind are parts that count towards [`MAX_DISPLAY_PARTS`] and [`MAX_ITEM_PARTS`].
    fn is_part(self) -> bool {
        matches!(self, Ctx::Paths | Ctx::Texts | Ctx::Runs | Ctx::Ports | Ctx::Waypoints)
    }
}

struct Frame {
    ctx: Ctx,
    array: bool,
    /// The elements seen so far of an array, the keys of an object.
    count: usize,
    /// An object: the next string is a key.
    expect_key: bool,
    /// An object: the kind of the value under the key just read.
    next: Ctx,
}

/// The totals of the page so far.
struct Tally<'a> {
    limits: &'a DisplayLimits,
    items: usize,
    commands: usize,
    parts: usize,
}

fn not_a_list(why: &str) -> ValidationError {
    fail("display_list", format!("is not a display list: {why}"))
}

impl Tally<'_> {
    /// One more element in the array `frame`; the error when a limit is passed.
    fn element(&mut self, frame: &mut Frame) -> Result<(), ValidationError> {
        frame.count += 1;
        match frame.ctx {
            Ctx::Items => {
                self.items += 1;
                if self.items > self.limits.items {
                    return Err(fail("display.items", format!("has more than {} entries", self.limits.items)));
                }
            }
            Ctx::Layers if frame.count > MAX_DISPLAY_LAYERS => return Err(fail("display.layers", format!("has more than {MAX_DISPLAY_LAYERS} entries"))),
            Ctx::Dash if frame.count > MAX_DASH => return Err(fail("display_list", format!("has a dash of more than {MAX_DASH} numbers"))),
            Ctx::Cmds => {
                self.commands += 1;
                if self.commands > self.limits.commands {
                    return Err(fail("display_list", format!("takes the page over {} path commands", self.limits.commands)));
                }
            }
            ctx if ctx.is_part() => {
                self.parts += 1;
                if frame.count > MAX_ITEM_PARTS {
                    return Err(fail("display_list", format!("has more than {MAX_ITEM_PARTS} paths, texts, runs, ports or waypoints in one item")));
                }
                if self.parts > MAX_DISPLAY_PARTS {
                    return Err(fail("display_list", format!("has more than {MAX_DISPLAY_PARTS} paths, texts, runs, ports and waypoints on the page")));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// The first byte after the string that starts at `bytes[at]` (a quote), or the end when it is not closed.
fn skip_string(bytes: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// The text of the key whose string is `bytes[at..end]`, quotes included; an escape is decoded as serde would.
fn key_text(bytes: &[u8], at: usize, end: usize) -> String {
    let raw = &bytes[at..end];
    if raw.contains(&b'\\') {
        serde_json::from_slice::<String>(raw).unwrap_or_default()
    } else {
        String::from_utf8_lossy(raw.get(1..raw.len().saturating_sub(1)).unwrap_or_default()).into_owned()
    }
}

/// What a value that starts here is in the frame on top: an element of an array, the value of a key, or the root.
fn kind_of_value(stack: &[Frame]) -> Ctx {
    match stack.last() {
        None => Ctx::Root,
        Some(top) if top.array => top.ctx.element(),
        Some(top) => top.next,
    }
}

/// A bracket opens: it counts as an element of its array, and a paint may hold nothing but strings.
fn open(stack: &mut Vec<Frame>, tally: &mut Tally<'_>, array: bool) -> Result<(), ValidationError> {
    let ctx = kind_of_value(stack);
    if let Some(top) = stack.last_mut() {
        if top.array {
            tally.element(top)?;
        }
        if top.ctx == Ctx::Paint {
            return Err(fail("display_list", "has a paint that is not a colour or a gradient of colours"));
        }
    }
    if ctx == Ctx::Paint && array {
        return Err(fail("display_list", "has a paint that is not a colour or a gradient of colours"));
    }
    if array && ctx.is_struct() {
        return Err(fail("display_list", "has a part written as an array where an object is expected"));
    }
    if stack.len() >= MAX_NESTING {
        return Err(not_a_list("the brackets are nested too deep"));
    }
    stack.push(Frame { ctx, array, count: 0, expect_key: !array, next: Ctx::Other });
    Ok(())
}

/// A string or a scalar starts as a value: an element of an array counts, a key of a paint object may hold none that is a bracket.
fn scalar(stack: &mut [Frame], tally: &mut Tally<'_>) -> Result<(), ValidationError> {
    match stack.last_mut() {
        Some(top) if top.array => tally.element(top),
        _ => Ok(()),
    }
}

/// The key `name` was read in the object on top of the stack: the kind of its value is known now, and a paint holds few keys.
fn key(stack: &mut [Frame], name: &str) -> Result<(), ValidationError> {
    let Some(top) = stack.last_mut() else { return Ok(()) };
    top.expect_key = false;
    top.count += 1;
    if top.ctx == Ctx::Paint && top.count > MAX_PAINT_KEYS {
        return Err(fail("display_list", "has a paint with more keys than a gradient has"));
    }
    top.next = top.ctx.under(name);
    Ok(())
}

/// Reads the list once and refuses it when a count passes a limit, before serde makes any value of it. `Ok` says only that the counts are within the limits; the
/// bytes may still be no list, and serde and the checks of [`DisplayPage::validate_with`](super::DisplayPage::validate_with) say so.
pub(super) fn scan(bytes: &[u8], limits: &DisplayLimits) -> Result<(), ValidationError> {
    let mut stack: Vec<Frame> = Vec::new();
    let mut tally = Tally { limits, items: 0, commands: 0, parts: 0 };
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let end = skip_string(bytes, i);
                if stack.last().is_some_and(|top| !top.array && top.expect_key) {
                    key(&mut stack, &key_text(bytes, i, end))?;
                } else {
                    scalar(&mut stack, &mut tally)?;
                }
                i = end;
                continue;
            }
            b'{' => open(&mut stack, &mut tally, false)?,
            b'[' => open(&mut stack, &mut tally, true)?,
            b'}' | b']' => {
                stack.pop();
            }
            b',' => {
                if let Some(top) = stack.last_mut().filter(|t| !t.array) {
                    top.expect_key = true;
                }
            }
            b' ' | b'\t' | b'\r' | b'\n' | b':' => {}
            _ => {
                scalar(&mut stack, &mut tally)?;
                // the rest of the number or word
                while i < bytes.len() && !matches!(bytes[i], b',' | b']' | b'}' | b' ' | b'\t' | b'\r' | b'\n') {
                    i += 1;
                }
                continue;
            }
        }
        i += 1;
    }
    Ok(())
}

#[cfg(test)]
#[path = "display_scan_tests.rs"]
mod tests;
