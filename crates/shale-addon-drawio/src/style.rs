//! Style strings (DIO-040 to DIO-044). A draw.io style is `key=value;key=value;…`, possibly with bare names (`ellipse;`, `text;`) that stand for
//! a set of keys of the stylesheet.
//!
//! - **Order decides.** The tokens are applied from left to right: a bare name puts the keys of its stylesheet entry in, a pair sets its key,
//!   and a later token wins over an earlier one. A bare name that the table below does not know is kept in [`Style::names`] and sets nothing.
//! - **`key=` is not a missing key.** [`Style::get`] answers `Some("")` for `key=` and `None` for a key that is not there. A token `=x` with no
//!   key is ignored; whitespace around a key or a bare name is dropped, a value is kept as written.
//! - **Values are not decoded.** draw.io's own reader splits at `;` and decodes nothing, so a value keeps a `%3B` as it is. The one thing that
//!   `;` as separator breaks is a data URI in `image=`: draw.io leaves out its `;base64`, so `image=data:image/png,iVBOR…`; and a style that
//!   does carry `;base64,` is put back together here (the piece that starts with `base64,` after a value that starts with `data:` belongs to it).
//!   [`data_uri`] reads such a value.
//! - **Defaults** of the draw.io default stylesheet are a table ([`VERTEX_DEFAULTS`], [`EDGE_DEFAULTS`]) that [`Style::with_defaults`] fills in for
//!   keys that the style leaves out. The tables and the entries of the named styles are written from the stylesheet of draw.io and mxGraph as
//!   remembered, not copied from a file: they are the values to check first when a drawing looks different from draw.io.

use crate::model::CellKind;
use std::collections::BTreeMap;

/// The defaults of a vertex (the `defaultVertex` entry of draw.io's stylesheet). `default` as a colour means the colour of the theme.
pub const VERTEX_DEFAULTS: &[(&str, &str)] = &[
    ("shape", "rectangle"),
    ("fillColor", "default"),
    ("strokeColor", "default"),
    ("fontColor", "default"),
    ("fontFamily", "Helvetica"),
    ("fontSize", "12"),
    ("fontStyle", "0"),
    ("strokeWidth", "1"),
    ("opacity", "100"),
    ("align", "center"),
    ("verticalAlign", "middle"),
    ("rounded", "0"),
    ("dashed", "0"),
    ("shadow", "0"),
    ("html", "0"),
    ("whiteSpace", "nowrap"),
];

/// The defaults of an edge (the `defaultEdge` entry).
pub const EDGE_DEFAULTS: &[(&str, &str)] = &[
    ("shape", "connector"),
    ("strokeColor", "default"),
    ("fontColor", "default"),
    ("labelBackgroundColor", "default"),
    ("fontFamily", "Helvetica"),
    ("fontSize", "11"),
    ("fontStyle", "0"),
    ("strokeWidth", "1"),
    ("opacity", "100"),
    ("endArrow", "classic"),
    ("startArrow", "none"),
    ("endFill", "1"),
    ("startFill", "1"),
    ("align", "center"),
    ("verticalAlign", "middle"),
    ("rounded", "0"),
    ("dashed", "0"),
    ("shadow", "0"),
    ("html", "0"),
];

/// How many bare names a style keeps before one the stylesheet table does not know is no longer kept.
pub const MAX_UNKNOWN_NAMES: usize = 64;

/// The keys of a named style of the stylesheet; none for a name this table does not know.
fn stylesheet(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "defaultVertex" => VERTEX_DEFAULTS,
        "defaultEdge" => EDGE_DEFAULTS,
        "ellipse" => &[("shape", "ellipse"), ("perimeter", "ellipsePerimeter")],
        "rhombus" => &[("shape", "rhombus"), ("perimeter", "rhombusPerimeter")],
        "triangle" => &[("shape", "triangle"), ("perimeter", "trianglePerimeter")],
        "hexagon" => &[("shape", "hexagon"), ("perimeter", "hexagonPerimeter2")],
        "line" => &[("shape", "line"), ("strokeWidth", "4"), ("labelBackgroundColor", "default"), ("verticalLabelPosition", "top"), ("verticalAlign", "bottom")],
        "image" => &[("shape", "image"), ("verticalLabelPosition", "bottom"), ("labelBackgroundColor", "default"), ("verticalAlign", "top"), ("aspect", "fixed")],
        "label" => &[("shape", "label"), ("align", "left")],
        "text" => &[("fillColor", "none"), ("strokeColor", "none"), ("align", "center"), ("verticalAlign", "middle")],
        "swimlane" => &[("shape", "swimlane"), ("fontStyle", "1"), ("align", "center"), ("verticalAlign", "top"), ("startSize", "23")],
        "group" => &[("verticalAlign", "top"), ("fillColor", "none"), ("strokeColor", "none"), ("gradientColor", "none"), ("pointerEvents", "0")],
        "edgeLabel" => &[("labelBackgroundColor", "default"), ("fontSize", "11")],
        _ => &[],
    }
}

/// A colour a style can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// `none` (and `transparent`): nothing is painted.
    None,
    /// `default`: the colour of the theme for this use.
    Default,
    /// A colour of red, green and blue.
    Rgb(u8, u8, u8),
}

/// The CSS colour names this reader knows (the sixteen of CSS 1 and `orange`, `grey`); the notes of the research name none, so this is the
/// smallest set that a style or a label is likely to use. Any other name is not a colour here.
const NAMED: &[(&str, (u8, u8, u8))] = &[
    ("black", (0, 0, 0)),
    ("silver", (192, 192, 192)),
    ("gray", (128, 128, 128)),
    ("grey", (128, 128, 128)),
    ("white", (255, 255, 255)),
    ("maroon", (128, 0, 0)),
    ("red", (255, 0, 0)),
    ("purple", (128, 0, 128)),
    ("fuchsia", (255, 0, 255)),
    ("green", (0, 128, 0)),
    ("lime", (0, 255, 0)),
    ("olive", (128, 128, 0)),
    ("yellow", (255, 255, 0)),
    ("navy", (0, 0, 128)),
    ("blue", (0, 0, 255)),
    ("teal", (0, 128, 128)),
    ("aqua", (0, 255, 255)),
    ("orange", (255, 165, 0)),
];

/// The first argument of `light-dark(a, b)`, or the text itself when it is not that function. Nested calls are unwrapped up to four levels.
fn light_part(text: &str) -> &str {
    let mut t = text.trim();
    for _ in 0..4 {
        let is_call = t.get(..11).is_some_and(|p| p.eq_ignore_ascii_case("light-dark(")) && t.ends_with(')');
        if !is_call {
            break;
        }
        let inner = &t[11..t.len() - 1];
        let mut depth = 0usize;
        let mut end = inner.len();
        for (i, c) in inner.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        t = inner[..end].trim();
    }
    t
}

/// `#rgb` or `#rrggbb` (the digits after the `#`).
fn hex_colour(digits: &str) -> Option<Colour> {
    if !digits.is_ascii() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let pair = |s: &str| u8::from_str_radix(s, 16).ok();
    match digits.len() {
        3 => {
            let one = |i: usize| pair(&digits[i..i + 1]).map(|v| v * 17);
            Some(Colour::Rgb(one(0)?, one(1)?, one(2)?))
        }
        6 => Some(Colour::Rgb(pair(&digits[0..2])?, pair(&digits[2..4])?, pair(&digits[4..6])?)),
        _ => None,
    }
}

/// `rgb(r, g, b)` with whole numbers from 0 to 255.
fn rgb_function(text: &str) -> Option<Colour> {
    let inner = text.strip_prefix("rgb(")?.strip_suffix(')')?;
    let mut parts = inner.split(',').map(|p| p.trim().parse::<u8>().ok());
    let colour = Colour::Rgb(parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(colour)
}

/// Reads a colour: `#rgb`, `#rrggbb`, `none`, `default`, `light-dark(light, dark)` (the light one counts), `rgb(r, g, b)` and the names of
/// [`NAMED`]. Anything else is `None` (no colour), which a caller reads as "use the default".
pub fn parse_colour(text: &str) -> Option<Colour> {
    let t = light_part(text);
    if let Some(digits) = t.strip_prefix('#') {
        return hex_colour(digits);
    }
    let lower = t.to_ascii_lowercase();
    match lower.as_str() {
        "none" | "transparent" => return Some(Colour::None),
        "default" => return Some(Colour::Default),
        _ => {}
    }
    if let Some(colour) = rgb_function(&lower) {
        return Some(colour);
    }
    NAMED.iter().find(|(name, _)| *name == lower).map(|(_, (r, g, b))| Colour::Rgb(*r, *g, *b))
}

/// The bits of `fontStyle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// A parsed style string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    names: Vec<String>,
    values: BTreeMap<String, String>,
}

impl Style {
    /// Reads a style string (DIO-040). Never fails: what makes no sense is left out.
    pub fn parse(text: &str) -> Style {
        let mut style = Style::default();
        let mut last_key: Option<String> = None;
        for token in text.split(';') {
            // a `;base64,…` that belongs to a data URI (its own `=` padding must not make it a pair)
            let continues_data = token.starts_with("base64,") && last_key.as_ref().and_then(|k| style.values.get(k)).is_some_and(|v| v.starts_with("data:"));
            if continues_data {
                if let Some(value) = last_key.as_ref().and_then(|k| style.values.get_mut(k)) {
                    value.push(';');
                    value.push_str(token);
                }
                continue;
            }
            if let Some((key, value)) = token.split_once('=') {
                let key = key.trim();
                if !key.is_empty() {
                    style.values.insert(key.to_string(), value.to_string());
                    last_key = Some(key.to_string());
                }
                continue;
            }
            let name = token.trim();
            if name.is_empty() {
                continue;
            }
            let sheet = stylesheet(name);
            // a name is kept once, and of the names the table does not know only the first [`MAX_UNKNOWN_NAMES`]
            if !style.has_name(name) && (!sheet.is_empty() || style.names.len() < MAX_UNKNOWN_NAMES) {
                style.names.push(name.to_string());
            }
            for (key, value) in sheet {
                style.values.insert((*key).to_string(), (*value).to_string());
            }
        }
        style
    }

    /// The style with the defaults of the stylesheet for a cell of this kind in the keys it leaves out (DIO-042). An edge gets the edge
    /// table, a vertex and a plain cell the vertex table.
    pub fn with_defaults(mut self, kind: CellKind) -> Style {
        let table = if kind == CellKind::Edge { EDGE_DEFAULTS } else { VERTEX_DEFAULTS };
        for (key, value) in table {
            self.values.entry((*key).to_string()).or_insert_with(|| (*value).to_string());
        }
        self
    }

    /// Sets a key (the value `inherit` of a colour is replaced by the value of the parent, DIO-071).
    pub fn set(&mut self, key: &str, value: &str) {
        self.values.insert(key.to_string(), value.to_string());
    }

    /// The bare names of the style, in order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Whether the style has this bare name.
    pub fn has_name(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// The value of a key: `None` when the key is not there, `Some("")` for `key=`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// All keys and values, in the order of the keys.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// A number: `None` when the key is missing or its value is no finite number, else the value held between `min` and `max` (DIO-043).
    pub fn number(&self, key: &str, min: f64, max: f64) -> Option<f64> {
        let value: f64 = self.get(key)?.trim().parse().ok()?;
        value.is_finite().then(|| value.max(min).min(max))
    }

    /// A flag: `1` or `true` is `Some(true)`, `0` or `false` is `Some(false)`, anything else (and a missing key) is `None`.
    pub fn boolean(&self, key: &str) -> Option<bool> {
        match self.get(key)?.trim() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        }
    }

    /// A colour (DIO-044): see [`parse_colour`]; `None` when the key is missing or the value is no colour.
    pub fn colour(&self, key: &str) -> Option<Colour> {
        parse_colour(self.get(key)?)
    }

    /// The bits of `fontStyle`: 1 bold, 2 italic, 4 underline, 8 strike-through.
    pub fn font_style(&self) -> FontStyle {
        let bits = self.number("fontStyle", 0.0, 15.0).unwrap_or(0.0) as u32;
        FontStyle { bold: bits & 1 != 0, italic: bits & 2 != 0, underline: bits & 4 != 0, strike: bits & 8 != 0 }
    }
}

/// A `data:` URI of an `image=` value (DIO-041).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataUri<'a> {
    /// The media type, for instance `image/png`.
    pub mime: &'a str,
    /// Whether the payload is base64: `;base64` is named, or (the draw.io style, which leaves it out because of the `;`) the payload has no
    /// `%` and no `<`, so it is not URL-encoded text.
    pub base64: bool,
    /// The payload as written.
    pub payload: &'a str,
}

/// Reads `data:<media type>[;base64],<payload>`; `None` for any other value or a media type of more than 100 bytes.
pub fn data_uri(value: &str) -> Option<DataUri<'_>> {
    let rest = value.strip_prefix("data:")?;
    let (header, payload) = rest.split_once(',')?;
    let mut parts = header.split(';');
    let mime = parts.next()?.trim();
    if mime.len() > 100 {
        return None;
    }
    let named = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
    let base64 = named || !(payload.contains('%') || payload.contains('<'));
    Some(DataUri { mime, base64, payload })
}
