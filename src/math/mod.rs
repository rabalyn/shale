//! Math typesetting in pure Rust (EDIT-046 to EDIT-049, PDF-012): the TeX subset is parsed
//! (`parse`), laid out with the font's MATH table (`layout`, `font`) and drawn on the screen as a
//! sharp mask in the text colour (`raster`, `paint`) or in the PDF as glyphs and rules.

pub mod font;
pub mod layout;
pub mod paint;
pub mod parse;
pub mod raster;
pub mod svg;

#[cfg(test)]
mod svg_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A formula's text with its line ends as spaces: a blank line would end a paragraph in TeX, and a
/// line break would end a Markdown paragraph before pandoc reads its math (TEX-029, DOCX-019).
pub fn one_line(tex: &str) -> String {
    tex.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A formula's TeX as the LaTeX export writes it (EDIT-177): on one line (`one_line`), and what Shale's math draws
/// as `aligned` or leaves out is written so that it works inside `\(…\)` and `\[…\]`: the environments `align`,
/// `gather`, `equation`, `split` … are `aligned`, `\nonumber` and `\notag` are gone and `\tag{x}` is a space
/// and `(x)` (`\tag*{x}`: `x`), as the formula is drawn.
pub fn latex_of(tex: &str) -> String {
    let one = one_line(tex);
    if !["\\begin{", "\\end{", "\\tag", "\\nonumber", "\\notag", "\\bm", "\\pmb", "\\mathscr"].iter().any(|w| one.contains(w)) {
        return one;
    }
    let mut out = String::with_capacity(one.len());
    let mut rest = one.as_str();
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let word: String = rest[1..].chars().take_while(char::is_ascii_alphabetic).collect();
        let after = &rest[1 + word.len()..];
        let keep = &rest[..1 + word.len()];
        match word.as_str() {
            "begin" | "end" => match after.strip_prefix('{').and_then(|a| a.split_once('}')) {
                Some((name, tail)) if parse::stacked_environment(name) => {
                    out.push_str(&format!("\\{word}{{aligned}}"));
                    rest = tail;
                }
                _ => {
                    out.push_str(keep);
                    rest = after;
                }
            },
            "nonumber" | "notag" => rest = after,
            // `\bm` and `\mathscr` need packages the document may not load; they are drawn as these (#779, EDIT-197)
            "bm" | "pmb" | "mathscr" => {
                out.push_str(if word == "mathscr" { "\\mathcal" } else { "\\boldsymbol" });
                rest = after;
            }
            "tag" => {
                let (starred, a) = after.strip_prefix('*').map_or((false, after), |a| (true, a));
                match a.strip_prefix('{').and_then(|a| a.split_once('}')) {
                    Some((label, tail)) => {
                        out.push_str(&if starred { format!("\\qquad\\text{{{label}}}") } else { format!("\\qquad\\text{{({label})}}") });
                        rest = tail;
                    }
                    None => {
                        out.push_str(keep);
                        rest = after;
                    }
                }
            }
            // a backslash with no letter (`\\`, `\,`, `\{`) takes the character after it
            "" => {
                let n = rest[1..].chars().next().map_or(1, |c| 1 + c.len_utf8());
                out.push_str(&rest[..n]);
                rest = &rest[n..];
            }
            _ => {
                out.push_str(keep);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    // a dropped `\nonumber` leaves no blank at the end: `$x \notag$` must stay a formula for Markdown
    out.trim().to_string()
}

/// The size of a display formula in parts of the text around it.
pub const DISPLAY_SCALE: f32 = 1.15;

/// A formula that was typeset, or the reason it could not be (EDIT-049).
pub type Typeset = Result<Arc<Formula>, String>;

/// A typeset formula with a number that tells it from every other one (the screen's pictures of
/// it are kept under that number).
#[derive(Debug)]
pub struct Formula {
    pub id: u64,
    pub layout: layout::Layout,
}

/// What a layout is cached by (EDIT-048): the TeX, the size and the style.
type Key = (String, u32, bool);

/// The most layouts kept; past it the cache starts again (a note rarely has more formulas).
const CACHE_LIMIT: usize = 4096;

/// Typeset `tex` with an em of `size` points, in display style or in text style. The layouts are
/// cached by TeX, size and style, so a note is not laid out again on every frame (EDIT-048).
pub fn typeset(tex: &str, size: f32, display: bool) -> Typeset {
    static CACHE: Mutex<Option<HashMap<Key, Typeset>>> = Mutex::new(None);
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let key = (tex.trim().to_string(), size.to_bits(), display);
    if let Some(hit) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(&key).cloned())) {
        return hit;
    }
    let made: Typeset = parse::parse(&key.0).map_err(|e| e.to_string()).and_then(|node| layout::layout(&node, size, display)).map(|layout| Arc::new(Formula { id: NEXT.fetch_add(1, Ordering::Relaxed), layout }));
    if let Ok(mut c) = CACHE.lock() {
        let map = c.get_or_insert_with(HashMap::new);
        if map.len() >= CACHE_LIMIT {
            map.clear();
        }
        map.insert(key, made.clone());
    }
    made
}
