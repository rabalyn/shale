//! A pack of pictures that are named, never sent (EXT-572 to EXT-575): one JSON file from outside,
//! checked once when it is read, and drawn as lines in one colour. A name without a picture here
//! gives one neutral sign. It knows no add-on and no list.

use crate::path_data::{self, Fault, Limits, PathData};
use eframe::egui::{Color32, Painter, Rect};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// The most bytes of a whole pack file.
pub const MAX_BYTES: usize = 512 * 1024;
const MAX_NAMES: usize = 1000;
const MAX_NAME: usize = 64;
/// What one picture may weigh, over all its paths.
const LIMITS: Limits = Limits { bytes: 4096, commands: 200 };
/// The widths of the line a pack may ask for, on the grid.
const WIDTHS: std::ops::RangeInclusive<f32> = 1.0..=3.0;
/// The width of the neutral sign where there is no pack.
const PLAIN_WIDTH: f32 = 1.5;

/// The neutral sign: a small ring, so that names stay in line.
static NEUTRAL: LazyLock<Option<PathData>> = LazyLock::new(|| PathData::parse("M12 8 C14.21 8 16 9.79 16 12 C16 14.21 14.21 16 12 16 C9.79 16 8 14.21 8 12 C8 9.79 9.79 8 12 8 Z", LIMITS).ok());

/// The pictures of one pack, by name.
#[derive(Debug)]
pub struct Pack {
    width: f32,
    pictures: BTreeMap<String, Picture>,
}

#[derive(Debug)]
pub struct Picture {
    pub path: PathData,
}

/// A picture that broke a rule, for the log.
#[derive(Debug)]
pub struct LeftOut {
    pub name: String,
    pub why: String,
}

#[derive(Deserialize)]
struct File {
    grid: f64,
    line: f32,
    pictures: BTreeMap<String, serde_json::Value>,
}

/// One name of the file. Whatever else it holds is not read; the mark `stand_in` (EXT-572) is for the chooser of pictures, which is not there yet.
#[derive(Deserialize)]
struct Drawing {
    paths: Vec<String>,
}

impl Pack {
    /// Reads a pack from outside. `Err`: the whole file is refused. A picture that breaks a rule
    /// is left out and named.
    pub fn read(bytes: &[u8]) -> Result<(Pack, Vec<LeftOut>), String> {
        if bytes.len() > MAX_BYTES {
            return Err(format!("the icon pack has more than {MAX_BYTES} bytes"));
        }
        let file: File = serde_json::from_slice(bytes).map_err(|e| format!("not an icon pack: {e}"))?;
        if file.grid != f64::from(path_data::GRID) {
            return Err("the grid of an icon pack is 24".to_string());
        }
        if !WIDTHS.contains(&file.line) {
            return Err("the line of an icon pack is 1 to 3 wide".to_string());
        }
        if file.pictures.len() > MAX_NAMES {
            return Err(format!("an icon pack has at most {MAX_NAMES} names"));
        }
        let mut pictures = BTreeMap::new();
        let mut left_out = Vec::new();
        for (name, value) in file.pictures {
            let read = if good_name(&name) { picture(value) } else { Err("not a name of a picture".to_string()) };
            match read {
                Ok(Some(found)) => {
                    pictures.insert(name, found);
                }
                Ok(None) => {}
                // the name goes to the log: short, and with nothing that could forge a line of it
                Err(why) => left_out.push(LeftOut { name: name.escape_default().take(MAX_NAME).collect(), why }),
            }
        }
        Ok((Pack { width: file.line, pictures }, left_out))
    }

    /// The picture of `name`; none for a name the pack does not know or has no picture for.
    pub fn picture(&self, name: &str) -> Option<&Picture> {
        self.pictures.get(name)
    }

    /// The width of the line on the grid.
    pub fn width(&self) -> f32 {
        self.width
    }
}

fn good_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The picture of one name; `Ok(None)` for a name that has none.
fn picture(value: serde_json::Value) -> Result<Option<Picture>, String> {
    let drawing: Drawing = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if drawing.paths.is_empty() {
        return Ok(None);
    }
    // each path starts a line of its own, so that they can be read as one
    if !drawing.paths.iter().all(|p| p.starts_with('M')) {
        return Err(Fault::NoStart.to_string());
    }
    let path = PathData::parse(&drawing.paths.concat(), LIMITS).map_err(|f| f.to_string())?;
    Ok(Some(Picture { path }))
}

/// Draws the picture of `name` of `pack` inside `rect` in `colour`, the colour of the text beside
/// it; the neutral sign for no pack, no name or a name without a picture. Screen readers are told
/// nothing of it.
pub fn paint(pack: Option<&Pack>, name: Option<&str>, painter: &Painter, rect: Rect, colour: Color32) {
    let side = rect.width().min(rect.height());
    if side < 2.0 {
        return;
    }
    let width = pack.map_or(PLAIN_WIDTH, Pack::width);
    // the stroke overhangs the grid by half of it: the grid is made that much smaller than `rect`
    let stroke = (side * width / (path_data::GRID + width)).max(1.0);
    let found = pack.zip(name).and_then(|(pack, name)| pack.picture(name)).map(|p| &p.path);
    if let Some(path) = found.or(NEUTRAL.as_ref()) {
        path_data::paint(path, painter, rect.shrink(stroke / 2.0), width, colour);
    }
}

#[cfg(test)]
mod tests;
