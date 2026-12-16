//! Formula SVGs (EDIT-145, EDIT-146, ADR-0042): a formula written as a vector picture that holds its
//! own TeX. [`write`] lays the formula out with the engine at 16 px and writes the glyph outlines of
//! the math font as `<path>` and the rules as `<rect>`, so the file needs no font; the TeX is in a
//! `<shale:math>` element of the `<metadata>`, which [`read`] finds again. Shale never draws the
//! picture: it typesets the stored TeX itself (the reading view, the editor's preview, table cells,
//! the outline, the PDF), through [`cached`], which reads a file once per modification time, and
//! [`Scope`], which hands the formula SVGs of a note to the code that lays out a line.

use super::font::font;
use super::layout::Item;
use crate::markdown::LinkSpan;
use skrifa::outline::OutlinePen;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// The size of the em in the picture, in px (ADR-0042 §3).
pub const SIZE: f32 = 16.0;

/// Room around the formula in px, for ink that reaches past its box.
const PAD: f32 = super::raster::PAD as f32;

/// The namespace of `<shale:math>`; its version is the last number.
pub const NAMESPACE: &str = "urn:shale:formula:1";

/// The ink in a dark colour scheme.
const DARK_INK: &str = "#e6e6e6";

/// The most bytes of a formula SVG that are written or read.
const MAX_BYTES: usize = 16 * 1024 * 1024;

/// What a formula SVG holds (EDIT-145).
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaSvg {
    pub tex: String,
    /// the formula was made as display math (the flag of the copy and of the builder)
    pub display: bool,
    /// the depth below the baseline, in em, the picture's bottom edge included
    pub descent: f32,
    /// the height of the picture in em (its `height` in px over [`SIZE`]); 0 when the file does not say
    pub height: f32,
    /// the vault path of the note it was made in (information only)
    pub source: String,
}

/// A number for an SVG: two decimals, no trailing zeros, no `-0`.
fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// A decimal with four digits, for the descent in em.
fn decimal(v: f32) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// `text` for XML text, or for an attribute: the characters XML says must be escaped; a line break or
/// tab in an attribute is a character reference, which a reader does not turn into a blank.
fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' if attribute => out.push_str("&#13;"),
            '\t' if attribute => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
    out
}

/// Whether XML 1.0 can hold `c` at all.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// The path data of a glyph outline, moved to `(x, y)` in the picture and scaled by `scale`
/// (font units to px; the font's y is up, the picture's down).
struct PathPen {
    d: String,
    scale: f32,
    x: f32,
    y: f32,
}

impl PathPen {
    fn at(&self, x: f32, y: f32) -> String {
        format!("{} {}", num(self.x + x * self.scale), num(self.y - y * self.scale))
    }
}

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.at(x, y);
        self.d.push_str(&format!("M{p}"));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.at(x, y);
        self.d.push_str(&format!("L{p}"));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b) = (self.at(x1, y1), self.at(x, y));
        self.d.push_str(&format!("Q{a} {b}"));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.d.push_str(&format!("C{a} {b} {c}"));
    }
    fn close(&mut self) {
        self.d.push('Z');
    }
}

/// The formula `tex` as the bytes of a formula SVG (EDIT-145): typeset at [`SIZE`] px in display or
/// text style, its glyphs as paths and its rules as rectangles, the TeX in the metadata and the
/// title. `source` is the vault path of the note it is made in. The same arguments give the same
/// bytes. An error says why the formula is not written: TeX that does not typeset (EDIT-049, a
/// placeholder of EDIT-148 left in it) or characters that XML cannot hold.
pub fn write(tex: &str, display: bool, source: &str) -> Result<Vec<u8>, String> {
    let tex = tex.trim();
    if tex.is_empty() {
        return Err("the formula is empty".to_string());
    }
    if let Some(c) = tex.chars().chain(source.chars()).find(|c| !xml_char(*c)) {
        return Err(format!("the character U+{:04X} cannot be in an SVG", c as u32));
    }
    let formula = super::typeset(tex, SIZE, display)?;
    let l = &formula.layout;
    let (width, height) = (l.width + 2.0 * PAD, l.ascent + l.descent + 2.0 * PAD);
    let baseline = PAD + l.ascent;
    let font = font();
    let mut body = String::new();
    for item in &l.items {
        match item {
            Item::Glyph { gid, x, y, size } => {
                let mut pen = PathPen { d: String::new(), scale: size / font.upem(), x: PAD + x, y: baseline - y };
                font.draw(*gid, &mut pen);
                if !pen.d.is_empty() {
                    body.push_str(&format!("<path d=\"{}\"/>\n", pen.d));
                }
            }
            Item::Rule { x, y, w, h } => {
                body.push_str(&format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>\n", num(PAD + x), num(baseline - y - h), num(*w), num(*h)));
            }
        }
    }
    let descent = (l.descent + PAD) / SIZE;
    let cdata = tex.replace("]]>", "]]]]><![CDATA[>");
    let out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" role=\"img\">\n<title>{title}</title>\n<metadata><shale:math xmlns:shale=\"{ns}\" version=\"1\" display=\"{display}\" descent=\"{descent}\" source=\"{source}\"><![CDATA[{cdata}]]></shale:math></metadata>\n<style>.f{{fill:#000000}}@media (prefers-color-scheme: dark){{.f{{fill:{dark}}}}}</style>\n<g class=\"f\" fill=\"#000000\">\n{body}</g>\n</svg>\n",
        w = num(width),
        h = num(height),
        title = escape(tex, false),
        ns = NAMESPACE,
        descent = decimal(descent),
        source = escape(source, true),
        dark = DARK_INK,
    );
    if out.len() > MAX_BYTES {
        return Err("the formula is too big for an SVG".to_string());
    }
    Ok(out.into_bytes())
}

/// The formula of an SVG file's bytes (EDIT-145): the TeX and attributes of its `<shale:math>`. An
/// SVG without that element, or of another version than 1, is no formula SVG: `None`. A missing
/// `display` is false, a missing `descent` 0 and a missing `source` empty.
pub fn read(bytes: &[u8]) -> Option<FormulaSvg> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let doc = crate::xml_limits::parse(text).ok()?;
    if doc.root_element().tag_name().name() != "svg" {
        return None;
    }
    let node = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "math" && n.tag_name().namespace() == Some(NAMESPACE))?;
    if node.attribute("version") != Some("1") {
        return None;
    }
    let tex: String = node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
    let descent = node.attribute("descent").and_then(|d| d.trim().parse::<f32>().ok()).filter(|d| d.is_finite()).unwrap_or(0.0);
    let height = doc.root_element().attribute("height").and_then(|h| h.trim().trim_end_matches("px").trim().parse::<f32>().ok()).filter(|h| h.is_finite() && *h > 0.0).map_or(0.0, |h| h / SIZE);
    Some(FormulaSvg { tex: tex.trim().to_string(), display: node.attribute("display") == Some("true"), descent, height, source: node.attribute("source").unwrap_or("").to_string() })
}

/// The bytes of a formula SVG with its `source` attribute set to `source` (VAULT-049); everything
/// else stays as it is, byte for byte. `None` when the bytes are no formula SVG (EDIT-145) or the
/// `<shale:math>` element has no `source` attribute written the way [`write`] writes it.
pub fn with_source(bytes: &[u8], source: &str) -> Option<Vec<u8>> {
    read(bytes)?;
    let text = std::str::from_utf8(bytes).ok()?;
    let at = text.find("<shale:math ")?;
    // an attribute value never holds `>` (it is escaped), so the first one ends the start tag
    let tag_end = at + text[at..].find('>')?;
    let key = text[at..tag_end].find(" source=\"")? + at + " source=\"".len();
    let value_end = key + text[key..tag_end].find('"')?;
    let out = format!("{}{}{}", &text[..key], escape(source, true), &text[value_end..]);
    // what was written is a formula SVG of the same TeX with the new source, or nothing is
    let (old, new) = (read(bytes)?, read(out.as_bytes())?);
    (new.source == source && new.tex == old.tex && new.display == old.display).then(|| out.into_bytes())
}

/// The formula SVG in the file at `abs`, read once; `None` when the file is no formula SVG or cannot be
/// read. The vault scan indexes the TeX of the vault's SVGs with it (NAV-075): a file that is too
/// big, or does not hold the namespace of `<shale:math>`, is left unparsed, so a big picture that is
/// no formula costs a read and no XML parse.
pub fn read_file(abs: &Path) -> Option<FormulaSvg> {
    if std::fs::metadata(abs).ok()?.len() > MAX_BYTES as u64 {
        return None;
    }
    let bytes = crate::fsutil::read(abs).ok()?;
    let needle = NAMESPACE.as_bytes();
    bytes.windows(needle.len()).any(|w| w == needle).then(|| read(&bytes)).flatten()
}

/// The formula SVG in the file at `abs` **with the bytes it was parsed from** (#1433): the checks of [`cached`] (a size limit, it is a formula SVG, its TeX typesets), made
/// on one read, so that a writer that rewrites the file can replace it only if it still holds exactly these bytes. Not cached: the formula dialog reads once when it opens.
pub fn open(abs: &Path) -> Option<(Arc<FormulaSvg>, Arc<Vec<u8>>)> {
    std::fs::metadata(abs).ok().filter(|m| m.is_file() && m.len() <= MAX_BYTES as u64)?;
    let bytes = crate::fsutil::read(abs).ok()?;
    let svg = read(&bytes).filter(|f| super::typeset(&f.tex, SIZE, false).is_ok())?;
    Some((Arc::new(svg), Arc::new(bytes)))
}

/// Whether a link target names an SVG file (by its extension, any case).
pub fn is_svg_target(target: &str) -> bool {
    let t = target.trim();
    t.len() > 4 && t.is_char_boundary(t.len() - 4) && t[t.len() - 4..].eq_ignore_ascii_case(".svg")
}

/// One file as the cache knows it.
struct Entry {
    modified: Option<SystemTime>,
    len: u64,
    /// `None`: the file is no formula SVG, or its TeX does not typeset
    svg: Option<Arc<FormulaSvg>>,
    /// how many times the file was read (tests)
    #[cfg(test)]
    reads: u32,
}

/// The most files kept; past it the cache starts again.
const CACHE_LIMIT: usize = 1024;

static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);

/// The formula of the SVG file at `abs` (EDIT-146), or `None` when it is no formula SVG, its TeX
/// does not typeset, or it is not there. The file is read when its modification time or length
/// changed since it was last read, never otherwise: a frame costs a `stat` and no read.
pub fn cached(abs: &Path) -> Option<Arc<FormulaSvg>> {
    let meta = std::fs::metadata(abs).ok().filter(|m| m.is_file());
    let Some(meta) = meta else {
        if let Ok(mut c) = CACHE.lock() {
            if let Some(m) = c.as_mut() {
                m.remove(abs);
            }
        }
        return None;
    };
    let (modified, len) = (meta.modified().ok(), meta.len());
    let mut guard = CACHE.lock().ok()?;
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(e) = map.get(abs).filter(|e| e.modified == modified && e.len == len) {
        return e.svg.clone();
    }
    #[cfg(test)]
    let reads = map.get(abs).map_or(0, |e| e.reads) + 1;
    let svg = (len <= MAX_BYTES as u64).then(|| crate::fsutil::read(abs).ok()).flatten().and_then(|b| read(&b)).filter(|f| super::typeset(&f.tex, SIZE, false).is_ok()).map(Arc::new);
    if map.len() >= CACHE_LIMIT {
        map.clear();
    }
    map.insert(
        abs.to_path_buf(),
        Entry {
            modified,
            len,
            svg: svg.clone(),
            #[cfg(test)]
            reads,
        },
    );
    svg
}

/// How many times [`cached`] read `abs` (tests).
#[cfg(test)]
pub fn reads_of(abs: &Path) -> u32 {
    CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(abs).map(|e| e.reads))).unwrap_or(0)
}

/// The formula SVGs of a note by the target of the embed as written.
pub type Embeds = HashMap<String, Arc<FormulaSvg>>;

thread_local! {
    /// The formula SVGs of the note being laid out (EDIT-146).
    static SCOPE: RefCell<Embeds> = RefCell::new(Embeds::new());
}

/// The formula SVGs of a note by the target of their embed, in force while this value lives: the
/// layout of a line ([`crate::reader`]) typesets an embed named here as the math of its TeX
/// (EDIT-146, PDF-042) and shows every other as its link text. The ones before come back when it is
/// dropped.
pub struct Scope(Embeds);

impl Scope {
    pub fn set(embeds: Embeds) -> Scope {
        Scope(SCOPE.with(|s| std::mem::replace(&mut *s.borrow_mut(), embeds)))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        SCOPE.with(|s| *s.borrow_mut() = std::mem::take(&mut self.0));
    }
}

/// The formula SVG that the embed of `target` stands for, if the scope names one.
pub fn embedded(target: &str) -> Option<Arc<FormulaSvg>> {
    SCOPE.with(|s| s.borrow().get(target).cloned())
}

/// The formula SVGs among the embeds of `links`, by target: `resolve` gives the file of a target
/// (the absolute path), and [`cached`] reads it.
pub fn embeds_of(links: &[(LinkSpan, bool)], resolve: impl Fn(&str) -> Option<PathBuf>) -> Embeds {
    let mut out = Embeds::new();
    for (l, _) in links.iter().filter(|(l, ok)| l.embed && *ok && is_svg_target(&l.target)) {
        if out.contains_key(&l.target) {
            continue;
        }
        if let Some(svg) = resolve(&l.target).and_then(|abs| cached(&abs)) {
            out.insert(l.target.clone(), svg);
        }
    }
    out
}
